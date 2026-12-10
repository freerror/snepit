//! Run `cargo run --locked --example convert-current -- OLD.git NEW.git`.
//! Requires Node.js 22+. The new vault uses the source passphrase.
use anyhow::{Context, Result, ensure};
use snepit::{Vault, model::Collection};
use std::{
    env,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use zeroize::Zeroizing;

/// Resolve parent aliases once. Use this exact path for staging and publication.
fn checked_destination(source: &Path, destination: &Path) -> Result<PathBuf> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    // Bind mounts need not share the canonical spelling of the source.
    let source_dir = same_file::Handle::from_path(source)?;
    for ancestor in parent.ancestors() {
        ensure!(
            same_file::Handle::from_path(ancestor)? != source_dir,
            "Destination must be outside the source vault"
        );
    }
    #[cfg(target_os = "linux")]
    {
        // A bind mount of a *subdirectory* can hide the source from ancestors().
        // Refuse alternate mounts of the same filesystem rather than guessing.
        use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
        let mount = |p: &Path| statx(CWD, p, AtFlags::empty(), StatxFlags::MNT_ID);
        let (a, b) = (mount(source)?, mount(&parent)?);
        ensure!(
            (a.stx_dev_major, a.stx_dev_minor) != (b.stx_dev_major, b.stx_dev_minor)
                || (a.stx_mask & b.stx_mask & StatxFlags::MNT_ID.bits() != 0
                    && a.stx_mnt_id == b.stx_mnt_id),
            "Cannot exclude a bind-mounted source subtree; choose a destination on the same mount as the source or on another filesystem"
        );
    }
    let destination = parent.join(
        destination
            .file_name()
            .context("Expected a new vault name")?,
    );
    ensure!(!destination.try_exists()?, "Destination already exists");
    Ok(destination)
}

fn convert(source: &Path, destination: &Path, secret: Zeroizing<String>) -> Result<()> {
    let source = source.canonicalize()?;
    let destination = checked_destination(&source, destination)?;
    let staging = tempfile::tempdir_in(destination.parent().unwrap())?;
    let collection = Vault::read_tip_collection(&source, &secret, staging.path())?;
    Vault::init_from(&destination, secret, remap(collection)?)?;
    Ok(())
}

fn remap(collection: serde_json::Value) -> Result<Collection> {
    let mut script = Command::new("node")
        .args([
            "--input-type=module",
            "--eval",
            include_str!("../scripts/convert-current.mjs"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Start Node.js 22+")?;
    let sent = (|| -> Result<()> {
        let mut pipe = BufWriter::new(script.stdin.take().unwrap());
        serde_json::to_writer(&mut pipe, &collection)?;
        Ok(pipe.flush()?)
    })();
    drop(collection);
    let output = script.wait_with_output()?;
    ensure!(output.status.success(), "Snapshot was not converted");
    sent?;
    Ok(serde_json::from_slice(&Zeroizing::new(output.stdout))?)
}

fn main() -> Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(Into::into).collect();
    let [source, destination] = args.as_slice() else {
        anyhow::bail!("Usage: convert-current OLD.git NEW.git");
    };
    let secret = Zeroizing::new(rpassword::prompt_password(
        "Vault passphrase (also used for the new vault): ",
    )?);
    convert(source, destination, secret)
}

#[cfg(test)]
#[path = "../tests/support/convert_current.rs"]
mod tests;
