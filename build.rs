use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/snepit.rc");
    println!("cargo:rerun-if-changed=assets/icons/snepit.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var_os("CARGO_FEATURE_DESKTOP").is_none()
    {
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = "assets/icons/snepit.rc";
    let (mut compiler, resource) = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let resource = out.join("snepit-icon.res");
        let mut cmd = Command::new("rc.exe");
        cmd.args(["/nologo", "/fo"]).arg(&resource).arg(rc);
        (cmd, resource)
    } else {
        println!("cargo:rerun-if-env-changed=WINDRES");
        let resource = out.join("snepit-icon.o");
        let mut cmd = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        cmd.args(["-i", rc, "-O", "coff", "-o"]).arg(&resource);
        (cmd, resource)
    };
    let status = compiler
        .status()
        .unwrap_or_else(|e| panic!("Cannot run {compiler:?}: {e}"));
    assert!(
        status.success(),
        "Compiling the desktop icon failed: {status}"
    );
    println!(
        "cargo:rustc-link-arg-bin=snepit-desktop={}",
        resource.display()
    );
}
