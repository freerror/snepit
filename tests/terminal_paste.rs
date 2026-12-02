#![cfg(all(target_os = "linux", feature = "tui"))]

use anyhow::{Result, ensure};
use snepit::Vault;
use std::process::Command;
use zeroize::Zeroizing;

#[test]
fn bracketed_paste_reaches_content_and_notes_and_survives_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("vault.git");
    let key = Zeroizing::new(String::from("PTY fixture only"));
    drop(Vault::init(&path, key.clone())?);

    let body = "  fn example() {\r\n\tλ();  \r\r}\n";
    let notes = "\n\t東京\n\n  end  \r\n";
    let output = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pty_paste.py"))
        .arg(env!("CARGO_BIN_EXE_snepit"))
        .arg(&path)
        .args([body, notes])
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let vault = Vault::open(&path, key)?;
    let snippets = &vault.collection().snippets;
    assert_eq!(snippets.len(), 1);
    let item = snippets.values().next().unwrap();
    assert_eq!(item.title, "Example");
    assert_eq!(item.body, "  fn example() {\n\tλ();  \n\n}\n");
    assert_eq!(item.notes, "\n\t東京\n\n  end  \n");
    Ok(())
}
