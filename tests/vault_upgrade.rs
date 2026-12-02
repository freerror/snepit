#![cfg(target_os = "linux")]

use anyhow::Result;
use git2::{Oid, Repository};
use snepit::Vault;
use std::{fs, io::Write, os::unix::fs::PermissionsExt, path::Path};
use zeroize::Zeroizing;

// Public fixture values, never live credentials or snippets.
const KEY: &str = "not-a-secret-compatibility-fixture";
const CHANGED: &str = "new writer payload marker";

fn install_old_objects(path: &Path) -> Result<()> {
    fs::create_dir(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    let repo = Repository::init_bare(path)?;
    let odb = repo.odb()?;
    let mut pack = odb.packwriter()?;
    // Created by `snepit init` and two TUI saves using 94e1c74 built --locked.
    // `git pack-objects --stdout --all` preserved the original encrypted blobs;
    // do not regenerate them with the reader whose compatibility we are testing.
    pack.write_all(include_bytes!("fixtures/94e1c74.pack"))?;
    pack.commit()?;
    let tip = Oid::from_str("7976e12494e4ecacce50307766f205ebbedcc619")?;
    repo.reference("refs/heads/vault", tip, false, "Install old test fixture")?;
    repo.set_head("refs/heads/vault")?;
    Ok(())
}

#[test]
fn old_history_survives_new_writer() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    install_old_objects(&path)?;
    let open = || Vault::open(&path, Zeroizing::new(KEY.into()));
    let mut vault = open()?;
    let (&id, snippet) = vault.collection().snippets.first_key_value().unwrap();
    assert_eq!(snippet.body, "second fixture body");
    let history = vault.history(id)?;
    assert_eq!(history.len(), 2);
    assert_eq!(vault.version(&history[1])?.body, "first fixture body");
    vault.update(|collection| {
        collection.snippets.get_mut(&id).unwrap().body = CHANGED.into();
        Ok(())
    })?;
    drop(vault);
    let vault = open()?;
    assert_eq!(vault.collection().snippets[&id].body, CHANGED);
    let after = vault.history(id)?;
    assert_eq!(after.len(), 3);
    assert_eq!(after[1].hash(), history[0].hash());
    assert_eq!(vault.version(&after[2])?.body, "first fixture body");
    Ok(())
}

#[test]
#[ignore = "requires strace with ptrace permission"]
fn inspect_staging_writes() -> Result<()> {
    // Keep the trace in the test process's memory, not a second file on disk.
    let trace = std::process::Command::new("strace")
        .args([
            "-f",
            "-qq",
            "-yy",
            "-xx",
            "-s",
            "1048576",
            "-e",
            "trace=write,pwrite64,writev,pwritev,pwritev2",
        ])
        .arg(std::env::current_exe()?)
        .args(["--exact", "old_history_survives_new_writer"])
        .output()?;
    assert!(trace.status.success(), "traced compatibility test failed");
    let writes = String::from_utf8(trace.stderr)?;
    let hex = |s: &str| s.bytes().map(|b| format!("\\x{b:02x}")).collect::<String>();
    // Fail closed if no real snapshot page write was observed or data was abbreviated.
    let name = hex("/snapshot");
    assert!(
        writes.lines().any(|line| line.contains("pwrite64(")
            && line.contains(&name)
            && line.len() > 4096 * 4)
    );
    assert!(!writes.contains("\"..."), "truncated write buffer");
    for marker in [
        KEY,
        CHANGED,
        "first fixture body",
        "second fixture body",
        "SQLite format 3\0",
    ] {
        assert!(
            !writes.contains(&hex(marker)),
            "clear fixture data in write trace"
        );
    }
    Ok(())
}
