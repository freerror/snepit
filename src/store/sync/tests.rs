use super::*;
use crate::{
    model::{Id, Snippet},
    store::tests::offline_captures,
    sync_wire::{Packet, encode},
};

#[test]
fn retry_delays_grow_with_jitter_then_keep_retrying_at_the_capped_base() {
    let mut delays = retry_backoff().with_jitter_seed(17).build();
    for seconds in [2, 4, 8, 16, 32, 60, 60, 60] {
        let base = Duration::from_secs(seconds);
        let delay = delays.next().expect("retry budget is unlimited");
        assert!(delay > base && delay < base * 2, "{delay:?} for {base:?}");
    }
}

#[tokio::test]
async fn stopping_worker_interrupts_pending_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    Repository::init_bare(dir.path())?; // No vault revision: the first cycle fails without I/O to the mirror.
    let mirror = Mirror::new("http://127.0.0.1", &"x".repeat(32))?;
    let (tx, mut rx) = watch::channel(State::Idle);
    let (stop, stopped) = oneshot::channel();
    let worker = run_until_stopped(dir.path(), "unused", &mirror, &tx, stopped);
    tokio::pin!(worker);
    tokio::select! {
        () = &mut worker => panic!("worker exited before retry"),
        result = rx.changed() => result?,
    }
    assert!(matches!(&*rx.borrow(), State::Error(e) if e.contains("Vault has no revisions")));
    drop(stop); // SyncSession::drop closes this channel before joining the worker.
    tokio::time::timeout(Duration::from_secs(1), worker).await?;
    Ok(())
}

struct Copies {
    _dir: tempfile::TempDir,
    base_id: Id,
    a: Vault,
    b: Vault,
}
impl Copies {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.git");
        let other = dir.path().join("b.git");
        let secret = Zeroizing::new("test only mirror passphrase".to_string());
        let mut a = Vault::init(&path, secret.clone())?;
        let base_id = a.update(|c| {
            Ok(c.add_snippet(Snippet {
                title: "initial".into(),
                ..Default::default()
            }))
        })?;
        git2::build::RepoBuilder::new()
            .bare(true)
            .branch("vault")
            .clone(path.to_str().unwrap(), &other)?;
        let b = Vault::open(&other, secret)?;
        Ok(Self {
            _dir: dir,
            a,
            b,
            base_id,
        })
    }
}
fn change(v: &mut Vault, base_id: Id, body: &str, title: Option<&str>) -> Result<Oid> {
    v.update(|c| {
        let item = c.snippets.get_mut(&base_id).unwrap();
        item.body = body.into();
        if let Some(title) = title {
            item.title = title.into();
        }
        Ok(())
    })?;
    Ok(v.head.unwrap())
}

#[test]
fn switching_endpoints_preserves_each_mirrors_authenticated_history() -> Result<()> {
    let copies = Copies::new()?;
    let vault = &copies.a;
    let repo = &vault.repo;
    let token = "x".repeat(32);
    let a = Mirror::new("https://a.example.com", &token)?;
    let b = Mirror::new("https://b.example.com", &token)?;
    let tip = vault.head.unwrap();
    repo.reference("refs/snepit/mirror", tip, true, "unassigned legacy tip")?;
    verify_continuity(repo, tracking(repo, &b.track)?, None)?;
    assert!(
        vault.sync_review(&b.track).is_err(),
        "must not review A's head on B"
    );
    repo.reference(&b.track, tip, true, "first publication to B")?;
    let review = vault.sync_review(&b.track)?;
    let worker = git2::Repository::open_bare(repo.path())?;
    let guard = review.lock_source(repo)?;
    assert!(worker.transaction()?.lock_ref(&b.track).is_err());
    drop(guard);
    worker.transaction()?.lock_ref(&b.track)?;
    assert!(vault.sync_review(&a.track).is_err());
    repo.reference(&a.track, tip, true, "authenticated A")?;
    assert!(vault.sync_review(&a.track).is_ok());
    assert!(verify_continuity(repo, tracking(repo, &a.track)?, None).is_err());
    Ok(())
}

#[test]
fn revision_transfer_rejects_tampering_and_exposes_no_snippet_text() -> Result<()> {
    let Copies {
        mut a,
        b,
        _dir,
        base_id,
    } = Copies::new()?;
    let marker = "private specimen content";
    let id = change(&mut a, base_id, marker, None)?;
    let mut bytes = encode(&a.repo, id)?;
    assert!(!bytes.windows(marker.len()).any(|w| w == marker.as_bytes()));
    let packet = Packet::parse(&bytes, id)?;
    assert_eq!(packet.parents, [b.head.unwrap()]);
    packet.store(&b.repo)?;
    assert_eq!(
        read_snapshot(&b.repo, &b.secret, &b.repo.find_commit(id)?)?.collection,
        *a.collection()
    );
    *bytes.last_mut().unwrap() ^= 1;
    assert!(Packet::parse(&bytes, id).is_err());
    assert!(Packet::parse(&bytes[..5], id).is_err());
    Ok(())
}

#[test]
fn conflict_keeps_both_versions_and_advances_independent_changes() -> Result<()> {
    let Copies {
        mut a,
        mut b,
        _dir,
        base_id,
    } = Copies::new()?;
    let local = change(&mut a, base_id, "my version", Some("my title"))?;
    b.update(|c| {
        c.scratch = "their scratch".into();
        Ok(())
    })?;
    let remote = change(&mut b, base_id, "their version", None)?;
    // The normal file-merge path authenticates and imports the incoming graph, without applying it.
    a.prepare_merge(b.repo.path())?;
    let plan = reconcile(&a.repo, &a.secret, local, Some(remote))?;
    assert!(plan.conflict);
    let remote_view =
        read_snapshot(&a.repo, &a.secret, &a.repo.find_commit(plan.mirror)?)?.collection;
    assert_eq!(remote_view.snippets[&base_id].title, "my title");
    assert_eq!(remote_view.snippets[&base_id].body, "their version");
    a.fast_forward(local, plan.local)?;
    assert_eq!(a.collection().snippets[&base_id].body, "my version");
    assert_eq!(a.collection().scratch, "their scratch");
    assert_eq!(
        plan,
        reconcile(&a.repo, &a.secret, plan.local, Some(plan.mirror))?
    );
    // Reverting a previously agreed field must reach the mirror, not be
    // silently undone by comparing again with the pre-conflict base.
    a.update(|c| {
        c.scratch.clear();
        Ok(())
    })?;
    let before = a.head.unwrap();
    let plan = reconcile(&a.repo, &a.secret, before, Some(plan.mirror))?;
    assert!(plan.conflict);
    let snapshot = read_snapshot(&a.repo, &a.secret, &a.repo.find_commit(plan.mirror)?)?;
    assert!(snapshot.collection.scratch.is_empty());
    a.fast_forward(before, plan.local)?;
    let track = "refs/snepit/mirrors/test";
    a.repo.reference(track, plan.mirror, true, "test")?;
    let mut review = a.sync_review(track)?;
    assert_eq!(review.remaining(), 1);
    review.choose(false);
    a.apply_merge(&review)?;
    assert!(a.repo.graph_descendant_of(a.head.unwrap(), plan.mirror)?);
    assert_eq!(a.collection().snippets[&base_id].body, "my version");
    Ok(())
}

#[test]
fn unrelated_conflict_keeps_original_capture_and_edit_after_partial_sync() -> Result<()> {
    check_partial_sync_history(false)
}

#[test]
fn old_partial_sync_anchors_are_not_second_captures() -> Result<()> {
    check_partial_sync_history(true)
}

fn check_partial_sync_history(legacy: bool) -> Result<()> {
    let Copies {
        mut a,
        mut b,
        _dir,
        base_id,
    } = Copies::new()?;
    let local = change(&mut a, base_id, "local conflict", None)?;
    change(&mut b, base_id, "remote conflict", None)?;
    let kept = b.update(|c| {
        Ok(c.add_snippet(Snippet {
            title: "independent".into(),
            ..Default::default()
        }))
    })?;
    let capture = b.head.unwrap();
    b.update(|c| {
        c.snippets.get_mut(&kept).unwrap().body = "edited".into();
        Ok(())
    })?;
    let edit = b.head.unwrap();
    let retired = b.update(|c| {
        Ok(c.add_snippet(Snippet {
            title: "retired".into(),
            body: "recover me".into(),
            ..Default::default()
        }))
    })?;
    b.delete_snippets(&[retired])?;
    let deletion = b.head.unwrap();
    a.prepare_merge(b.repo.path())?;
    let mut plan = reconcile(&a.repo, &a.secret, local, Some(deletion))?;
    assert!(plan.conflict);
    let mut anchor = a.repo.find_commit(plan.local)?.parent_id(1)?;
    // Deserialize the new anchor with the old clients' closed activity enum.
    #[derive(serde::Deserialize)]
    enum OldActivity {
        Added,
        Updated,
        Archived,
        Unarchived,
        Deleted,
        Restored,
    }
    let old: crate::store::Snapshot<
        crate::model::Collection,
        std::collections::BTreeMap<Id, OldActivity>,
    > = crate::store::read_snapshot_in(
        &a.repo,
        &a.secret,
        &a.repo.find_commit(anchor)?,
        a.repo.path(),
    )?;
    assert!(matches!(old.activity[&kept], OldActivity::Added));
    if legacy {
        // Reproduce the old authenticated snapshots, including their Git parent links.
        let rewrite = |id, side: Option<Oid>| -> Result<Oid> {
            use crate::store::{sql, write_commit};
            let commit = a.repo.find_commit(id)?;
            let mut snap = read_snapshot(&a.repo, &a.secret, &commit)?;
            snap.captured_additions = None;
            snap.merged_parent = side.map(|p| p.to_string());
            let bytes = sql::seal(a.repo.path(), &a.secret, &snap)?;
            write_commit(
                &a.repo,
                std::iter::once(commit.parent_id(0)?).chain(side),
                &bytes,
                &commit.author(),
            )
        };
        anchor = rewrite(anchor, None)?;
        plan.local = rewrite(plan.local, Some(anchor))?;
        plan.mirror = rewrite(plan.mirror, Some(anchor))?;
    }
    a.fast_forward(local, plan.local)?;
    assert_eq!(a.collection().snippets[&kept].body, "edited");
    if legacy {
        // File-merge the original, before it has accepted the mirror merge.
        for tip in [capture, edit] {
            let clone = |v: &Vault, suffix: &str| -> Result<Repository> {
                Ok(git2::build::RepoBuilder::new()
                    .bare(true)
                    .branch("vault")
                    .clone(
                        v.repo.path().to_str().unwrap(),
                        &_dir.path().join(format!("{tip}-{suffix}")),
                    )?)
            };
            let original = clone(&b, "original")?;
            original.reference(crate::store::BRANCH, tip, true, "fixture")?;
            let copy = clone(&a, "copy")?;
            let mut v = Vault::open(copy.path(), a.secret.clone())?;
            let mut review = v.prepare_merge(original.path())?;
            while review.remaining() > 0 {
                review.choose(false);
            }
            v.apply_merge(&review)?;
            let history = v.history(kept)?;
            for (id, action) in [(capture, "Captured"), (anchor, "Added")] {
                assert!(history.iter().any(|r| r.commit == id && r.action == action));
            }
        }
    }
    let track = "refs/snepit/mirrors/test";
    a.repo.reference(track, plan.mirror, true, "test")?;
    let mut review = a.sync_review(track)?;
    assert_eq!(review.remaining(), 1);
    review.choose(false);
    a.apply_merge(&review)?;
    let review = b.prepare_merge(a.repo.path())?;
    b.apply_merge(&review)?;
    for v in [&mut a, &mut b] {
        assert_eq!(v.history(retired)?[0].commit, deletion);
        v.recover_snippet(retired)?;
        assert_eq!(v.collection().snippets[&retired].body, "recover me");
        let history = v.history(kept)?;
        assert_eq!(history.last().unwrap().commit, capture);
        assert_eq!(history.iter().filter(|r| r.action == "Captured").count(), 1);
        for copy in [anchor, plan.local] {
            assert!(
                history.iter().any(
                    |r| r.commit == copy && r.action == if legacy { "Added" } else { "Synced" }
                )
            );
        }
        assert!(history.iter().any(|r| r.commit == edit));
    }
    Ok(())
}

#[test]
fn partial_sync_never_advertises_unreachable_project_recovery() -> Result<()> {
    use crate::model::Project;
    let Copies {
        mut a,
        mut b,
        base_id,
        _dir,
    } = Copies::new()?;
    let add = |v: &mut Vault| {
        v.update(|c| {
            Ok(c.add_project(Project {
                title: "Offline".into(),
                ..Default::default()
            }))
        })
    };
    let unrelated = add(&mut a)?;
    let deleted = add(&mut b)?;
    b.delete_project(deleted)?;
    let local = change(&mut a, base_id, "ours", None)?;
    let remote = change(&mut b, base_id, "theirs", None)?;
    a.prepare_merge(b.repo.path())?;
    let plan = reconcile(&a.repo, &a.secret, local, Some(remote))?;
    assert!(plan.conflict);
    a.fast_forward(local, plan.local)?;
    // Download only the mirror tip and its new anchor, not A's private history.
    let anchor = a.repo.find_commit(plan.mirror)?.parent_id(1)?;
    for oid in [anchor, plan.mirror] {
        let bytes = encode(&a.repo, oid)?;
        Packet::parse(&bytes, oid)?.store(&b.repo)?;
    }
    b.fast_forward(remote, plan.mirror)?;
    assert!(a.deleted_projects().next().is_none());
    assert!(b.collection().projects.contains_key(&unrelated));
    assert_eq!(a.collection().snippets[&base_id].body, "ours");
    assert_eq!(b.collection().snippets[&base_id].body, "theirs");
    b.recover_project(deleted)?;
    assert!(b.collection().projects.contains_key(&deleted));
    Ok(())
}

#[test]
fn sync_unions_identical_offline_captures_without_duplicating_shared_items() -> Result<()> {
    let Copies {
        mut a,
        mut b,
        _dir,
        base_id,
    } = Copies::new()?;
    let left = offline_captures(&mut a)?;
    let right = offline_captures(&mut b)?;
    a.prepare_merge(b.repo.path())?;
    let local = a.head.unwrap();
    let plan = reconcile(&a.repo, &a.secret, local, b.head)?;
    assert!(!plan.conflict);
    assert_eq!(plan.local, plan.mirror);
    a.fast_forward(local, plan.local)?;
    let review = b.prepare_merge(a.repo.path())?;
    b.apply_merge(&review)?;
    assert_synced_captures(&a, &b, base_id, [left, right]);
    Ok(())
}

fn assert_synced_captures(a: &Vault, b: &Vault, base_id: Id, captures: [(Id, [Id; 3]); 2]) {
    assert_eq!(a.collection(), b.collection());
    let c = b.collection();
    assert_eq!(c.snippets.len(), 7);
    assert_eq!(c.snippets[&base_id].title, "initial");
    assert_eq!(c.projects.len(), 2);
    for (project, ids) in captures {
        for id in ids {
            assert_eq!(c.snippets[&id].body, "Same text");
            assert_eq!(c.snippets[&id].project, Some(project));
        }
    }
}

#[test]
fn rejects_nonlocal_cleartext_and_embedded_credentials() {
    let token = "X".repeat(32);
    for bad in [
        "http://example.org",
        "https://user@[::1]",
        "https://example.org?token=credential",
    ] {
        assert!(Mirror::new(bad, &token).is_err());
    }
}

// scripts/test-sync-transport.mjs supplies an ephemeral, untrusted TLS issuer and two listeners.
#[tokio::test(flavor = "current_thread")]
#[ignore = "run with node scripts/test-sync-transport.mjs"]
async fn native_tls_and_redirect_policy() -> Result<()> {
    let https = env::var("SNEPIT_TEST_HTTPS_URL")?;
    let http = env::var("SNEPIT_TEST_REDIRECT_URL")?;
    let cert = std::fs::read(env::var_os("SNEPIT_TEST_CERT").context("Missing test CA")?)?;
    let token = "x".repeat(32);

    // Positive control: the same server and hostname work when we trust its certificate.
    let trusted = reqwest::Client::builder()
        .tls_backend_native()
        .tls_certs_merge([reqwest::Certificate::from_pem(&cert)?])
        .build()?;
    assert_eq!(
        trusted
            .get(format!("{https}/head"))
            .send()
            .await?
            .text()
            .await?,
        "null"
    );
    let error = Mirror::new(&https, &token)?.head().await.unwrap_err();
    assert!(
        error
            .downcast_ref::<reqwest::Error>()
            .is_some_and(reqwest::Error::is_connect),
        "{error:#}"
    );

    // The redirect target returns a valid head if followed; the fixture also counts visits.
    assert!(Mirror::new(&http, &token)?.head().await.is_err());
    Ok(())
}

// Run against a disposable, empty snepit-sync-server backed by PostgreSQL.
#[tokio::test(flavor = "current_thread")]
#[ignore = "requires SNEPIT_TEST_SYNC_URL and SNEPIT_TEST_SYNC_TOKEN for an empty test mirror"]
async fn live_mirror_race_offline_replay_and_review() -> Result<()> {
    let url = env::var("SNEPIT_TEST_SYNC_URL")?;
    let token = env::var("SNEPIT_TEST_SYNC_TOKEN")?;
    let mirror = Mirror::new(&url, &token)?;
    assert!(Mirror::new(&url, &"!".repeat(32))?.head().await.is_err());
    ensure!(mirror.head().await?.is_none(), "Use an empty test mirror");
    let Copies {
        mut a,
        mut b,
        _dir,
        base_id,
    } = Copies::new()?;
    let base = a.head.unwrap();
    cycle(&a.repo, &a.secret, &mirror, &mut None).await?;
    // Both clients capture identical content offline, under independent snippet and project UUIDs.
    let captures = [offline_captures(&mut a)?, offline_captures(&mut b)?];
    let a_head = change(&mut a, base_id, "from A", None)?;
    b.update(|c| {
        c.scratch = "from B".into();
        Ok(())
    })?;
    let b_head = b.head.unwrap();
    mirror.upload(&a.repo, a_head, Some(base)).await?;
    mirror.upload(&b.repo, b_head, Some(base)).await?;
    let (first, second) = tokio::join!(
        mirror.advance(Some(base), a_head),
        mirror.advance(Some(base), b_head)
    );
    assert_ne!(
        first.is_ok(),
        second.is_ok(),
        "exactly one stale-base publisher wins"
    );
    let (winner, loser) = if first.is_ok() {
        (&mut a, &mut b)
    } else {
        (&mut b, &mut a)
    };
    assert!(
        mirror.advance(winner.head, base).await.is_err(),
        "no rollback even with current CAS token"
    );
    assert!(sync_once(loser, &mirror).await?.is_none());
    assert!(sync_once(winner, &mirror).await?.is_none());
    assert_eq!(winner.head, loser.head);
    assert_synced_captures(winner, loser, base_id, captures);
    assert_eq!(winner.collection().snippets[&base_id].body, "from A");
    assert_eq!(winner.collection().scratch, "from B");
    change(winner, base_id, "overlapping A", Some("new title"))?;
    change(loser, base_id, "overlapping B", None)?;
    sync_once(winner, &mirror).await?;
    let mut review = sync_once(loser, &mirror)
        .await?
        .context("Expected explicit conflict review")?;
    assert_eq!(loser.collection().snippets[&base_id].title, "new title");
    assert_eq!(loser.collection().snippets[&base_id].body, "overlapping B");
    review.choose(false);
    loser.apply_merge(&review)?;
    sync_once(loser, &mirror).await?;
    sync_once(winner, &mirror).await?;
    assert_eq!(winner.head, loser.head);
    assert_eq!(winner.collection().snippets[&base_id].body, "overlapping B");
    Ok(())
}
async fn sync_once(vault: &mut Vault, mirror: &Mirror) -> Result<Option<MergeReview>> {
    let state = cycle(&vault.repo, &vault.secret, mirror, &mut None)
        .await?
        .unwrap();
    let (tx, rx) = watch::channel(State::Idle);
    tx.send_replace(state);
    let mut session = SyncSession {
        track: mirror.track.clone(),
        rx,
        stop: None,
        worker: None,
    };
    match session.poll(vault)? {
        Some(SyncUpdate::Review(review)) => Ok(Some(review)),
        _ => Ok(None),
    }
}
