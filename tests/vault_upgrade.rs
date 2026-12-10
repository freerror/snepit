#![cfg(any(windows, target_os = "linux"))]

use anyhow::Result;
use git2::{Oid, Repository};
use snepit::Vault;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
use std::{fs, io::Write, path::Path};
use zeroize::Zeroizing;

// Public fixture values, never live credentials or snippets.
const KEY: &str = "not-a-secret-compatibility-fixture";
const CHANGED: &str = "new writer payload marker";

fn install_old_objects(path: &Path) -> Result<()> {
    fs::create_dir(path)?;
    #[cfg(target_os = "linux")]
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
fn numeric_vault_is_not_rewritten_by_the_uuid_app() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    install_old_objects(&path)?;
    let repo = Repository::open_bare(&path)?;
    let tip = repo.head()?.peel_to_commit()?.id();
    assert!(Vault::open(&path, Zeroizing::new(KEY.into())).is_err());
    assert_eq!(repo.head()?.peel_to_commit()?.id(), tip);
    Ok(())
}

#[test]
fn uuid_snapshot_round_trip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut vault = Vault::init(&path, Zeroizing::new(KEY.into()))?;
    let id = vault.update(|c| {
        Ok(c.add_snippet(snepit::model::Snippet {
            title: "Round-trip fixture".into(),
            body: CHANGED.into(),
            ..Default::default()
        }))
    })?;
    drop(vault);
    let vault = Vault::open(&path, Zeroizing::new(KEY.into()))?;
    assert_eq!(vault.collection().snippets[&id].body, CHANGED);
    Ok(())
}

// Keep traces in the parent process's memory, not a second file on disk.
#[cfg(target_os = "linux")]
const TRACE: &[&str] = &[
    "-f",
    "-qq",
    "-yy",
    "-xx",
    "-z", // Only successful calls; SQLite probes for journals that don't exist.
    "-s",
    "1048576",
    "-e",
    "trace=open,creat,openat,openat2,write,pwrite64,writev,pwritev,pwritev2",
];

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires strace with ptrace permission"]
fn inspect_staging_writes() -> Result<()> {
    let run = std::process::Command::new("strace")
        .args(TRACE)
        .arg(std::env::current_exe()?)
        .args(["--exact", "uuid_snapshot_round_trip"])
        .output()?;
    assert!(run.status.success(), "traced compatibility test failed");
    inspect_trace(&String::from_utf8(run.stderr)?);
    Ok(())
}

#[test]
#[cfg(all(target_os = "linux", feature = "tui"))]
#[ignore = "requires python3, a PTY and strace with ptrace permission"]
fn inspect_cli_init_writes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let run = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/prompt_fixture.py"
        ))
        .args([KEY, "strace"])
        .args(TRACE)
        .args([env!("CARGO_BIN_EXE_snepit"), "--vault"])
        .arg(&path)
        .arg("init")
        .output()?;
    assert!(run.status.success(), "CLI init or prompt driver failed");
    inspect_trace(&String::from_utf8(run.stderr)?);
    Vault::open(&path, Zeroizing::new(KEY.into()))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("\\x{b:02x}")).collect()
}

#[cfg(target_os = "linux")]
fn inspect_trace(trace: &str) {
    // Fail closed if no real snapshot page write was observed or data was abbreviated.
    let name = hex("/snapshot");
    assert!(
        trace.lines().any(|line| line.contains("pwrite64(")
            && line.contains(&name)
            && line.len() > 4096 * 4)
    );
    assert!(
        trace
            .lines()
            .any(|line| line.contains("O_CREAT") && line.contains(&name)),
        "did not observe staging database creation"
    );
    for sidecar in ["snapshot-journal", "snapshot-wal", "snapshot-shm"] {
        assert!(
            !trace.contains(&hex(sidecar)),
            "unexpected staging file: {sidecar}"
        );
    }
    assert!(!trace.contains("\"..."), "truncated write buffer");
    for marker in [
        KEY,
        CHANGED,
        "first fixture body",
        "second fixture body",
        "SQLite format 3\0",
    ] {
        assert!(
            !trace.contains(&hex(marker)),
            "clear fixture data in write trace"
        );
    }
}
