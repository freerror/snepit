use anyhow::{Result, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

// CI temp directories can inherit service-account-specific ACLs. Set an
// explicit ACL on a fresh fixture only (never on a user's vault or profile).
pub fn fixture_acl(dir: &Path, user_rights: &str, public: bool) -> Result<()> {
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
