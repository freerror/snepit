use super::{branch_tip, read_snapshot};
use crate::sync_wire::{Advance, MAX_PACKET, Packet, encode, full_oid};
use anyhow::{Context, Result, ensure};
use git2::{Oid, Repository};
use reqwest::{Client, StatusCode, Url, header};
use std::{collections::HashSet, time::Duration};

pub(super) struct Mirror {
    base: Url,
    pub(super) track: String,
    http: Client,
}
impl Mirror {
    pub fn new(url: &str, token: &str) -> Result<Self> {
        let mut base = Url::parse(url)?;
        let loopback = matches!(base.host_str(), Some("127.0.0.1" | "[::1]"));
        ensure!(
            base.scheme() == "https" || (base.scheme() == "http" && loopback),
            "Sync requires HTTPS (except loopback)"
        );
        ensure!(
            base.username().is_empty()
                && base.password().is_none()
                && base.query().is_none()
                && base.fragment().is_none(),
            "Use a sync URL without credentials, query or fragment"
        );
        if !base.path().ends_with('/') {
            base.path_segments_mut()
                .map_err(|_| anyhow::anyhow!("Invalid sync URL"))?
                .push("");
        }
        ensure!(
            token.len() >= 32,
            "Sync token must be at least 32 characters"
        );
        let mut auth = header::HeaderValue::from_str(&format!("Bearer {token}"))?;
        auth.set_sensitive(true);
        let mut headers = header::HeaderMap::new();
        headers.insert(header::AUTHORIZATION, auth);
        let http = Client::builder()
            .tls_backend_native()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;
        let id = Oid::hash_object(git2::ObjectType::Blob, base.as_str().as_bytes())?;
        Ok(Self {
            base,
            http,
            track: format!("refs/snepit/mirrors/{id}"),
        })
    }

    pub async fn head(&self) -> Result<Option<Oid>> {
        let response = self
            .http
            .get(self.base.join("head")?)
            .send()
            .await?
            .error_for_status()?;
        let bytes = limited(response, 128).await?;
        serde_json::from_slice::<Option<String>>(&bytes)?
            .as_deref()
            .map(full_oid)
            .transpose()
    }
    pub async fn advance(&self, expected: Option<Oid>, next: Oid) -> Result<()> {
        let res = self
            .http
            .put(self.base.join("head")?)
            .json(&Advance {
                expected: expected.map(|id| id.to_string()),
                next: next.to_string(),
            })
            .send()
            .await?;
        ensure!(
            res.status() != StatusCode::CONFLICT,
            "Mirror advanced concurrently; retrying with the new revision"
        );
        ensure!(
            res.status().is_success(),
            "Mirror update failed: {}",
            res.status()
        );
        Ok(())
    }
    fn object(&self, id: Oid) -> Result<Url> {
        Ok(self.base.join(&format!("revisions/{id}"))?)
    }

    pub async fn upload(&self, repo: &Repository, tip: Oid, known: Option<Oid>) -> Result<()> {
        let mut seen = HashSet::new();
        let mut stack = vec![(tip, false)];
        while let Some((id, ready)) = stack.pop() {
            if ready {
                let res = self
                    .http
                    .put(self.object(id)?)
                    .body(encode(repo, id)?)
                    .send()
                    .await?;
                ensure!(
                    res.status().is_success(),
                    "Revision upload failed: {}",
                    res.status()
                );
            } else if Some(id) != known && seen.insert(id) {
                match self.http.head(self.object(id)?).send().await?.status() {
                    StatusCode::OK => continue,
                    StatusCode::NOT_FOUND => {}
                    status => anyhow::bail!("Cannot check mirror revision: {status}"),
                }
                stack.push((id, true));
                stack.extend(repo.find_commit(id)?.parent_ids().map(|p| (p, false)));
            }
        }
        Ok(())
    }
    pub async fn download(
        &self,
        repo: &Repository,
        secret: &str,
        tip: Oid,
        tracked: Option<Oid>,
    ) -> Result<()> {
        let local = branch_tip(repo)?.context("Empty local vault")?;
        if tracked == Some(tip) || tip == local {
            return Ok(());
        }
        let mut walk = repo.revwalk()?;
        walk.push(local)?;
        if let Some(id) = tracked {
            walk.push(id)?;
        }
        let mut known = walk.collect::<Result<HashSet<_>, _>>()?;
        let mut stack = vec![tip];
        while let Some(id) = stack.pop() {
            if !known.insert(id) {
                continue;
            }
            let res = self
                .http
                .get(self.object(id)?)
                .send()
                .await?
                .error_for_status()?;
            let bytes = limited(res, MAX_PACKET).await?;
            let packet = Packet::parse(&bytes, id)?;
            ensure!(
                !packet.parents.is_empty(),
                "Mirror belongs to a different vault; start with copies of the same local vault"
            );
            packet.store(repo)?;
            let snapshot = read_snapshot(repo, secret, &repo.find_commit(id)?)?;
            snapshot.collection.validate()?;
            stack.extend(packet.parents);
        }
        Ok(())
    }
}

async fn limited(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            chunk.len() <= limit - body.len(),
            "Mirror response exceeds size limit"
        );
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(super) fn tracking(repo: &Repository, name: &str) -> Result<Option<Oid>> {
    match repo.refname_to_id(name) {
        Ok(id) => Ok(Some(id)),
        Err(e) if e.code() == git2::ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
