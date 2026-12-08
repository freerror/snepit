//! One immutable revision: a length-prefixed raw Git commit followed by its SQLCipher blob.
//! The single-entry Git tree is deterministic. No repository configuration or plaintext travels.
use anyhow::{Context, Result, ensure};
use git2::{ObjectType, Oid, Repository};
use serde::{Deserialize, Serialize};

pub const MAX_PACKET: usize = 64 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
pub struct Advance {
    pub expected: Option<String>,
    pub next: String,
}

pub fn encode(repo: &Repository, id: Oid) -> Result<Vec<u8>> {
    let odb = repo.odb()?;
    let commit = odb.read(id)?;
    let tree = repo.find_commit(id)?.tree()?;
    let blob = odb.read(tree.get_name("vault.db").context("Missing snapshot")?.id())?;
    ensure!(
        4 + commit.len() + blob.len() <= MAX_PACKET,
        "Revision exceeds the sync size limit"
    );
    let mut bytes = Vec::with_capacity(4 + commit.len() + blob.len());
    bytes.extend_from_slice(&u32::try_from(commit.len())?.to_be_bytes());
    bytes.extend_from_slice(commit.data());
    bytes.extend_from_slice(blob.data());
    Ok(bytes)
}

pub struct Packet<'a> {
    commit: &'a [u8],
    tree: Vec<u8>,
    blob: &'a [u8],
    pub parents: Vec<Oid>,
}

impl<'a> Packet<'a> {
    pub fn parse(bytes: &'a [u8], id: Oid) -> Result<Self> {
        ensure!(
            (5..=MAX_PACKET).contains(&bytes.len()),
            "Invalid revision size"
        );
        let n = u32::from_be_bytes(bytes[..4].try_into()?) as usize;
        let (commit, blob) = bytes[4..].split_at_checked(n).context("Truncated commit")?;
        ensure!(
            Oid::hash_object(ObjectType::Commit, commit)? == id,
            "Commit hash mismatch"
        );
        let mut tree = b"100644 vault.db\0".to_vec();
        tree.extend_from_slice(Oid::hash_object(ObjectType::Blob, blob)?.as_bytes());
        let tree_id = Oid::hash_object(ObjectType::Tree, &tree)?;
        let mut headers = std::str::from_utf8(commit)?
            .split_once("\n\n")
            .context("Invalid commit")?
            .0
            .lines();
        ensure!(
            headers.next() == Some(&format!("tree {tree_id}")),
            "Snapshot tree mismatch"
        );
        let mut parents = Vec::new();
        for line in headers {
            if let Some(s) = line.strip_prefix("parent ") {
                ensure!(parents.len() < 2, "Too many parents");
                parents.push(full_oid(s)?);
            }
        }
        Ok(Self {
            commit,
            tree,
            blob,
            parents,
        })
    }

    pub fn store(&self, repo: &Repository) -> Result<()> {
        let odb = repo.odb()?;
        odb.write(ObjectType::Blob, self.blob)?;
        odb.write(ObjectType::Tree, &self.tree)?;
        odb.write(ObjectType::Commit, self.commit)?;
        Ok(())
    }
}

pub fn full_oid(s: &str) -> Result<Oid> {
    ensure!(
        s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid revision ID"
    );
    Ok(Oid::from_str(s)?)
}
