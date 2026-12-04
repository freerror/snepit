#![cfg(windows)]

use anyhow::{Result, ensure};
use snepit::{Vault, model::Snippet};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};
use zeroize::Zeroizing;

// CI temp directories can inherit service-account-specific ACLs. Set an
// explicit ACL on a fresh fixture only (never on a user's vault or profile).
fn fixture_acl(dir: &Path, user_rights: &str, public: bool) -> Result<()> {
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
    let identity = Command::new(system.join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    ensure!(identity.status.success(), "could not identify fixture user");
    let row = String::from_utf8_lossy(&identity.stdout);
    let sid = row
        .trim()
        .rsplit(',')
        .next()
        .unwrap_or_default()
        .trim_matches('"');
    ensure!(sid.starts_with("S-1-"), "missing user SID");
    let mut cmd = Command::new(system.join("icacls.exe"));
    cmd.arg(dir).args([
        "/inheritance:r",
        "/grant:r",
        &format!("*{sid}:{user_rights}"),
    ]);
    if public {
        cmd.arg("*S-1-1-0:(OI)(CI)R");
    }
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "fixture ACL: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
fn windows_vault_session_and_publication() -> Result<()> {
    let temp = tempfile::tempdir()?;
    fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    let path = temp.path().join("pilot vault.git");
    let key = || Zeroizing::new("only a test passphrase".to_owned());
    let mut vault = Vault::init(&path, key())?;
    assert!(
        Vault::open(&path, key()).is_err(),
        "session must be exclusive"
    );
    let mut id = 0;
    vault.update(|c| {
        id = c.add_snippet(Snippet {
            title: "Windows fixture".into(),
            body: "one\r\n\ttwo".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    drop(vault);
    assert!(
        Vault::init(&path, key()).is_err(),
        "must not replace an existing directory"
    );
    assert!(Vault::open(&path, Zeroizing::new("wrong passphrase".into())).is_err());
    let vault = Vault::open(&path, key())?;
    assert_eq!(vault.collection().snippets[&id].body, "one\r\n\ttwo");
    assert_eq!(vault.history(id)?.len(), 1);
    drop(vault);
    assert_eq!(
        std::fs::read_dir(temp.path())?.count(),
        1,
        "staging directory leaked"
    );
    Ok(())
}

#[test]
fn refuses_non_inheritable_permissions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    fixture_acl(temp.path(), "F", false)?;
    let path = temp.path().join("should-not-exist");
    let error = Vault::init(&path, Zeroizing::new("only a test passphrase".into()))
        .err()
        .unwrap();
    assert!(format!("{error:#}").contains("must propagate"));
    assert!(!path.exists());
    Ok(())
}

#[test]
fn refuses_junction_in_ancestor_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
    fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    std::fs::create_dir_all(temp.path().join("real/child"))?;
    let cmd = PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
    let junction = Command::new(cmd)
        .current_dir(temp.path())
        .args(["/d", "/c", "mklink", "/J", "link", "real"])
        .output()?;
    ensure!(
        junction.status.success(),
        "could not create test junction in {}: {} {}",
        temp.path().display(),
        String::from_utf8_lossy(&junction.stdout),
        String::from_utf8_lossy(&junction.stderr)
    );
    let path = temp.path().join("link/child/should-not-exist");
    let error = Vault::init(&path, Zeroizing::new("only a test passphrase".into()))
        .err()
        .unwrap();
    assert!(format!("{error:#}").contains("Reparse points"));
    assert!(!path.exists());
    Ok(())
}

#[test]
fn refuses_shared_parent_before_initialization() -> Result<()> {
    let temp = tempfile::tempdir()?;
    fixture_acl(temp.path(), "(OI)(CI)F", true)?;
    let path = temp.path().join("should-not-exist");
    let error = Vault::init(&path, Zeroizing::new("only a test passphrase".into()))
        .err()
        .unwrap();
    assert!(format!("{error:#}").contains("Directory grants another principal access"));
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 0);
    Ok(())
}
