//! OS-specific vault permissions and publication. Unsupported platforms fail closed.
use anyhow::Result;
use std::path::Path;
use tempfile::TempDir;

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use anyhow::{Context, ensure};
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use std::{fs, os::unix::fs::PermissionsExt};

    pub(in crate::store) fn stage(destination: &Path) -> Result<TempDir> {
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let staging = tempfile::Builder::new()
            .prefix(".snepit-init-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(parent)
            .context("Could not stage vault initialization beside its destination")?;
        check_private(staging.path())?;
        Ok(staging)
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

    pub(in crate::store) fn check_private(path: &Path) -> Result<()> {
        let metadata =
            fs::symlink_metadata(path).context("Vault not found (run snepit init first)")?;
        ensure!(
            metadata.is_dir() && metadata.permissions().mode() & 0o077 == 0,
            "Use a private vault directory (chmod 700)"
        );
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;
    use anyhow::bail;

    pub(in crate::store) fn stage(_: &Path) -> Result<TempDir> {
        bail!("Private vault directories are currently supported only on Linux and WSL")
    }

    pub(in crate::store) fn publish(_: TempDir, _: &Path) -> Result<()> {
        bail!("Private vault publication is currently supported only on Linux and WSL")
    }

    pub(in crate::store) fn check_private(_: &Path) -> Result<()> {
        bail!("Private vault directories are currently supported only on Linux and WSL")
    }
}

pub(super) use imp::{check_private, publish, stage};
