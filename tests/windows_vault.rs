#![cfg(windows)]

use anyhow::{Result, ensure};
use snepit::{Vault, model::Snippet};
use std::{env, path::PathBuf, process::Command};
use zeroize::Zeroizing;

#[path = "support/windows_acl.rs"]
mod windows_acl;
use windows_acl::fixture_acl;

#[test]
fn shared_vault_session_and_publication() -> Result<()> {
    let temp = tempfile::tempdir()?;
    fixture_acl(temp.path(), "(OI)(CI)F", true)?;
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
    let export = temp.path().join("plain");
    let error = vault.export_plaintext(&export).unwrap_err();
    assert!(format!("{error:#}").contains("private export parent"));
    assert!(!export.exists());
    drop(vault);
    assert_eq!(
        std::fs::read_dir(temp.path())?.count(),
        1,
        "staging directory leaked"
    );
    Ok(())
}

#[test]
fn permits_junction_in_ancestor_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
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
    let path = temp.path().join("link/child/vault.git");
    let key = || Zeroizing::new("only a test passphrase".into());
    drop(Vault::init(&path, key())?);
    let _vault = Vault::open(&temp.path().join("real/child/vault.git"), key())?;
    Ok(())
}
