//! Read-only, fail-closed preflight for Windows vault directories.
use anyhow::{Context, Result, ensure};
use std::{
    fs, io,
    os::windows::{
        ffi::OsStrExt,
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, Prefix},
    ptr::{addr_of_mut, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, LocalFree},
    Security::{
        Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT},
        *,
    },
    Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW, GetVolumeInformationW},
    System::{
        SystemServices::ACCESS_ALLOWED_ACE_TYPE,
        Threading::{GetCurrentProcess, OpenProcessToken},
        WindowsProgramming::DRIVE_FIXED,
    },
};

fn wide(path: &Path) -> Result<Vec<u16>> {
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    ensure!(!name.contains(&0), "Invalid vault path");
    name.push(0);
    Ok(name)
}

// TOKEN_USER contains a pointer into its own allocation. Keep that allocation
// alive (and pointer-aligned) for the entire ACL check.
fn current_user() -> Result<Vec<usize>> {
    let mut handle = null_mut();
    let mut size = 0;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let token = OwnedHandle::from_raw_handle(handle);
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32)
            || (size as usize) < size_of::<TOKEN_USER>()
        {
            return Err(err.into());
        }
        let mut buf = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buf.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(buf)
    }
}

struct Descriptor(PSECURITY_DESCRIPTOR);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn private_acl(path: &Path, user: PSID) -> Result<()> {
    let name = wide(path)?;
    let (mut owner, mut acl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    // The descriptor owns all returned ACEs and SIDs; none escape this block.
    unsafe {
        let err = GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        );
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err as i32).into());
        }
        let _descriptor = Descriptor(descriptor);
        let trusted = |sid| {
            EqualSid(user, sid) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
        };
        ensure!(
            !owner.is_null() && trusted(owner),
            "Unexpected directory owner"
        );
        ensure!(
            !acl.is_null() && IsValidAcl(acl) != 0,
            "Missing or invalid private DACL"
        );
        let mut inherits = false;
        for i in 0..(*acl).AceCount {
            let mut raw = null_mut();
            if GetAce(acl, u32::from(i), &mut raw) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let header = &*raw.cast::<ACE_HEADER>();
            ensure!(
                u32::from(header.AceType) == ACCESS_ALLOWED_ACE_TYPE,
                "Unsupported access rule"
            );
            // SidStart is the first DWORD of a variable-length SID. Check the
            // fixed header and the subauthority count before comparing SIDs.
            let offset = std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart);
            let size = usize::from(header.AceSize);
            ensure!(size >= offset + 8, "Invalid access rule");
            let sid = addr_of_mut!((*raw.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast::<u8>();
            ensure!(
                size >= offset + 8 + 4 * usize::from(*sid.add(1)) && IsValidSid(sid.cast()) != 0,
                "Invalid access rule SID"
            );
            let flags = u32::from(header.AceFlags);
            if flags & INHERIT_ONLY_ACE != 0 && IsWellKnownSid(sid.cast(), WinCreatorOwnerSid) != 0
            {
                continue;
            }
            ensure!(
                trusted(sid.cast()),
                "Directory grants another principal access"
            );
            let both = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;
            inherits |= flags & (both | NO_PROPAGATE_INHERIT_ACE) == both;
        }
        ensure!(
            inherits,
            "Private permissions must propagate to child files and directories"
        );
    }
    Ok(())
}

pub(super) fn check_private(path: &Path, check_parent: bool) -> Result<()> {
    let path = std::path::absolute(path)?;
    let local_disk = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    ensure!(
        local_disk
            && !path
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir)),
        "Choose a directory on a local fixed NTFS drive"
    );
    let root = wide(path.ancestors().last().context("Missing drive root")?)?;
    let mut format = [0u16; 32];
    unsafe {
        ensure!(
            GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED,
            "Choose a directory on a local fixed NTFS drive"
        );
        if GetVolumeInformationW(
            root.as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            format.as_mut_ptr(),
            format.len() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
    }
    ensure!(
        format
            .iter()
            .copied()
            .take_while(|&c| c != 0)
            .eq("NTFS".encode_utf16()),
        "Choose a directory on a local fixed NTFS drive"
    );
    for dir in path.ancestors() {
        let meta = fs::symlink_metadata(dir)?;
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Reparse points are not supported"
        );
        ensure!(meta.is_dir(), "Expected a directory");
    }
    let token = current_user()?;
    let user = unsafe { (*token.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    private_acl(&path, user)
        .with_context(|| format!("Use a private vault directory: {}", path.display()))?;
    if check_parent {
        private_acl(path.parent().context("Missing parent directory")?, user)
            .context("Use a private parent directory")?;
    }
    Ok(())
}
