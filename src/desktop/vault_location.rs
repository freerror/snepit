use anyhow::Result;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) fn default_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
    snepit::local_vault_path(base)
}

pub(super) fn remembered(setting: &Path) -> Option<PathBuf> {
    let path = PathBuf::from(fs::read_to_string(setting).ok()?);
    path.is_absolute().then_some(path)
}

pub(super) fn remember(setting: &Path, path: &str) -> Result<()> {
    let parent = setting.parent().expect("settings beside default vault");
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(path.as_bytes())?;
    temp.persist(setting)?;
    Ok(())
}

pub(super) fn pick(current: &Path, create: bool, owner: Option<&eframe::Frame>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(if create {
        "Choose a parent folder for the new vault"
    } else {
        "Choose the vault folder to unlock"
    });
    let start = if create {
        current.parent()
    } else {
        Some(current)
    };
    if let Some(dir) = start.and_then(|p| p.ancestors().find(|p| p.is_absolute() && p.is_dir())) {
        dialog = dialog.set_directory(dir);
    }
    if let Some(owner) = owner {
        dialog = dialog.set_parent(owner);
    }
    let directory = dialog.pick_folder()?;
    Some(if create {
        directory.join(current.file_name().unwrap_or_else(|| "vault.git".as_ref()))
    } else {
        directory
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Gate;

    #[test]
    fn remembers_only_successfully_opened_vaults() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let default = dir.path().join("profile/vault.git");
        let startup = || Gate::with_default(Some(default.clone()));
        let mut gate = startup();
        assert_eq!(Path::new(&gate.path), default);
        let setting = gate.setting.clone().unwrap();
        let first = dir.path().join("shared vault Ω.git");
        let key = "fixture passphrase";
        gate.path = first.to_str().unwrap().into();
        gate.create = true;
        gate.secret.push_str(key);
        gate.confirmation.push_str(key);
        drop(gate.unlock()?);
        assert_eq!(fs::read_to_string(&setting)?, gate.path);

        let mut gate = startup();
        assert_eq!(Path::new(&gate.path), first);
        assert!(!gate.create && gate.secret.is_empty());
        drop(snepit::Vault::init(&default, key.to_owned().into())?);
        gate.path = default.to_str().unwrap().into();
        gate.secret.push_str("wrong password");
        assert!(gate.unlock().is_err());
        assert_eq!(Path::new(&startup().path), first);
        gate.secret.push_str(key);
        drop(gate.unlock()?);
        assert_eq!(Path::new(&startup().path), default);

        fs::write(setting, "relative/path")?;
        assert_eq!(Path::new(&startup().path), default);
        Ok(())
    }
}
