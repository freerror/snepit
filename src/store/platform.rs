//! OS-specific session locking, directory staging and no-replace publication.
use anyhow::Result;
use std::{fs::File, path::Path};
use tempfile::TempDir;

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use anyhow::Context;
    use rustix::fs::{CWD, FlockOperation, Mode, OFlags, RenameFlags, flock, open, renameat_with};
    use std::{fs, os::unix::fs::PermissionsExt};

    pub(in crate::store) fn stage(destination: &Path) -> Result<TempDir> {
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        tempfile::Builder::new()
            .prefix(".snepit-init-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(parent)
            .context("Could not create staging directory beside its destination")
    }

    pub(in crate::store) fn publish(staging: TempDir, destination: &Path) -> Result<()> {
        renameat_with(
            CWD,
            staging.path(),
            CWD,
            destination,
            RenameFlags::NOREPLACE,
        )
        .context("Could not publish vault; the destination must not exist")?;
        // The now-published directory belongs to the user, not the TempDir guard.
        let _ = staging.keep();
        Ok(())
    }

    pub(in crate::store) fn lock(path: &Path) -> Result<File> {
        // Lock the directory inode for the session. No lockfile to delete or go stale.
        let directory = File::from(
            open(path, OFlags::DIRECTORY | OFlags::CLOEXEC, Mode::empty())
                .context("Could not open vault directory")?,
        );
        match flock(&directory, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(directory),
            Err(rustix::io::Errno::WOULDBLOCK) => {
                anyhow::bail!("Vault is already open; close the other Snepit session first")
            }
            Err(error) => Err(error).context("Could not exclusively lock the vault directory"),
        }
    }
}

#[cfg(windows)]
#[path = "windows.rs"]
mod imp;

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::*;
    use anyhow::bail;

    pub(in crate::store) fn stage(_: &Path) -> Result<TempDir> {
        bail!("Vault creation requires Windows or Linux (including WSL)")
    }

    pub(in crate::store) fn publish(_: TempDir, _: &Path) -> Result<()> {
        bail!("Vault publication requires Windows or Linux (including WSL)")
    }

    pub(in crate::store) fn lock(_: &Path) -> Result<File> {
        bail!("Vault locking requires Windows or Linux (including WSL)")
    }
}

pub(super) use imp::{lock, publish, stage};
