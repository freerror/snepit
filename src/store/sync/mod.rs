//! The local Git branch is the durable outbox. Network failures never roll back a save.
//! Only the foreground vault owner moves the local branch, and only at a safe UI boundary.
mod reconcile;
#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests;
mod transport;
use super::{MergeReview, Vault, branch_tip, read_snapshot};
use anyhow::{Context, Result, ensure};
use backon::{BackoffBuilder, ExponentialBuilder};
use git2::{Oid, Repository};
use reconcile::{Plan, reconcile};
use std::{env, path::Path, thread, time::Duration};
use tokio::sync::{oneshot, watch};
use transport::{Mirror, tracking};
use zeroize::Zeroizing;

pub(super) const TRACK: &str = "refs/snepit/mirror";
#[derive(Clone, PartialEq, Eq)]
enum State {
    Idle,
    Ready(Oid, Plan),
    Error(String),
}

pub enum SyncUpdate {
    Synced,
    Review(MergeReview),
}
pub struct SyncSession {
    rx: watch::Receiver<State>,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for SyncSession {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Vault {
    pub fn start_sync(&self) -> Result<Option<SyncSession>> {
        let Some(path) = env::var_os("SNEPIT_SYNC_VAULT") else {
            return Ok(None);
        };
        if Path::new(&path).canonicalize()? != self.repo.path().canonicalize()? {
            return Ok(None);
        }
        let token = Zeroizing::new(env::var("SNEPIT_SYNC_TOKEN").context("Set SNEPIT_SYNC_TOKEN")?);
        let mirror = Mirror::new(
            &env::var("SNEPIT_SYNC_URL").context("Set SNEPIT_SYNC_URL")?,
            &token,
        )?;
        let (path, secret) = (self.repo.path().to_owned(), self.secret.clone());
        let (tx, rx) = watch::channel(State::Idle);
        let (stop, stopped) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let worker = thread::Builder::new()
            .name("vault-mirror".into())
            .spawn(move || {
                runtime.block_on(run_until_stopped(&path, &secret, &mirror, &tx, stopped))
            })?;
        Ok(Some(SyncSession {
            rx,
            stop: Some(stop),
            worker: Some(worker),
        }))
    }
}
impl SyncSession {
    pub fn poll(&mut self, vault: &mut Vault) -> Result<Option<SyncUpdate>> {
        let state = self.rx.borrow_and_update();
        if !state.has_changed() {
            return Ok(None);
        }
        match state.clone() {
            State::Error(e) => anyhow::bail!("Sync paused: {e}"),
            State::Ready(before, plan) if vault.head == Some(before) => {
                if plan.local != before {
                    vault.fast_forward(before, plan.local)?;
                }
                if plan.conflict {
                    let review = vault.sync_review()?;
                    return Ok(Some(SyncUpdate::Review(review)));
                }
                Ok(Some(SyncUpdate::Synced))
            }
            _ => Ok(None),
        }
    }
}
async fn run_until_stopped(
    path: &Path,
    secret: &str,
    mirror: &Mirror,
    tx: &watch::Sender<State>,
    stopped: oneshot::Receiver<()>,
) {
    tokio::select! {
        _ = stopped => (),
        result = run(path, secret, mirror, tx) => if let Err(e) = result { tx.send_replace(State::Error(e.to_string())); },
    }
}

fn retry_backoff() -> ExponentialBuilder {
    ExponentialBuilder::default()
        .with_jitter()
        .with_min_delay(Duration::from_secs(2))
        .with_max_delay(Duration::from_secs(60))
        .without_max_times()
}

async fn run(path: &Path, secret: &str, mirror: &Mirror, tx: &watch::Sender<State>) -> Result<()> {
    let repo = Repository::open_bare(path)?;
    let backoff = retry_backoff();
    let mut delays = backoff.build();
    let mut last = None;
    loop {
        let result = cycle(&repo, secret, mirror, &mut last).await;
        let (state, delay) = match result {
            Ok(state) => {
                delays = backoff.build();
                (state, Duration::from_secs(2))
            }
            Err(e) => {
                last = None;
                (Some(State::Error(format!("{e:#}"))), delays.next().unwrap())
            }
        };
        if let Some(next) = state {
            tx.send_if_modified(|old| {
                if *old == next {
                    false
                } else {
                    *old = next;
                    true
                }
            });
        }
        tokio::time::sleep(delay).await;
    }
}
async fn cycle(
    repo: &Repository,
    secret: &str,
    mirror: &Mirror,
    last: &mut Option<(Oid, Plan)>,
) -> Result<Option<State>> {
    let local = branch_tip(repo)?.context("Vault has no revisions")?;
    let remote = mirror.head().await?;
    if let Some((before, plan)) = *last
        && remote == Some(plan.mirror)
        && (local == before || local == plan.local)
    {
        return Ok(None);
    }
    let tracked = tracking(repo)?;
    if let Some(id) = remote {
        mirror.download(repo, secret, id, tracked).await?;
    }
    if let Some(old) = tracked {
        let new = remote.context("Mirror was reset; refusing to replace its history")?;
        ensure!(
            old == new || repo.graph_descendant_of(new, old)?,
            "Mirror history was replaced; refusing to sync"
        );
    }
    let plan = reconcile(repo, secret, local, remote)?;
    // An unresolved tip is still mirrored as immutable encrypted history; do not
    // advertise it as the shared head until its conflicts have been reviewed.
    if plan.conflict {
        mirror.upload(repo, local, remote).await?;
    }
    if remote != Some(plan.mirror) {
        mirror.upload(repo, plan.mirror, remote).await?;
        mirror.advance(remote, plan.mirror).await?;
    }
    if tracked != Some(plan.mirror) {
        repo.reference(TRACK, plan.mirror, true, "Authenticated sync mirror")?;
    }
    *last = Some((local, plan));
    Ok(Some(State::Ready(local, plan)))
}
