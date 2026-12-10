use anyhow::Result;
use git2::{Oid, Repository};
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
use std::{fs, io::Write, path::Path};

pub const KEY: &str = "not-a-secret-compatibility-fixture";

pub fn install_old_objects(path: &Path) -> Result<()> {
    fs::create_dir(path)?;
    #[cfg(target_os = "linux")]
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    let repo = Repository::init_bare(path)?;
    let odb = repo.odb()?;
    let mut pack = odb.packwriter()?;
    // Created by `snepit init` and two TUI saves using 94e1c74 built --locked.
    // `git pack-objects --stdout --all` preserved the original encrypted blobs;
    // do not regenerate them with the reader whose compatibility we are testing.
    pack.write_all(include_bytes!("../fixtures/94e1c74.pack"))?;
    pack.commit()?;
    let tip = Oid::from_str("7976e12494e4ecacce50307766f205ebbedcc619")?;
    repo.reference("refs/heads/vault", tip, false, "Install old test fixture")?;
    repo.set_head("refs/heads/vault")?;
    Ok(())
}
