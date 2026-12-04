//! Private NTFS directory, kernel-enforced session lock, no-replace publication.
use super::*;
use anyhow::{Context, ensure};
use std::{fs::OpenOptions, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt}};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, MoveFileW};

#[path = "windows_acl.rs"]
mod acl;
use acl::check_private;

pub(in crate::store) fn stage(destination: &Path) -> Result<TempDir> {
    let parent = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    check_private(parent, false)?;
    Ok(tempfile::Builder::new().prefix(".snepit-init-").tempdir_in(parent)?)
}

pub(in crate::store) fn lock(path: &Path) -> Result<File> {
    check_private(path, true)?;
    // The sentinel remains after close. Sharing rights belong to the handle,
    // not the file's existence, so a crashed process cannot strand the lock.
    OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path.join("snepit-session.lock"))
        .context("Cannot lock vault; close any other open Snepit session")
}

pub(in crate::store) fn publish(staging: TempDir, destination: &Path) -> Result<()> {
    fn wide(path: &Path) -> Result<Vec<u16>> {
        let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
        ensure!(!name.contains(&0), "Invalid vault path");
        name.push(0);
        Ok(name)
    }
    let from = wide(staging.path())?;
    let to = wide(destination)?;
    // SAFETY: both NUL-terminated buffers outlive the call. MoveFileW (unlike
    // std::fs::rename) never requests replacement of an existing destination.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error()).context("Could not publish vault; the destination must not exist");
    }
    let _ = staging.keep();
    Ok(())
}
