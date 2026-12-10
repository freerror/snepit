//! Per-user, per-vault settings, deliberately outside the repository and its backups.
use super::{Mirror, SyncSession, Vault};
use crate::store::sql;
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    url: String,
    credential: String,
}

type Connection = (String, Zeroizing<String>);

fn config_root() -> Option<PathBuf> {
    #[cfg(windows)]
    let root = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| known_folders::get_known_folder_path(known_folders::KnownFolder::LocalAppData));
    #[cfg(not(windows))]
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".config"))
        });
    Some(root?.join("snepit").join("sync"))
}

impl Vault {
    fn sync_file(&self, root: &Path) -> Result<PathBuf> {
        let path = self.repo.path().canonicalize()?;
        let key =
            git2::Oid::hash_object(git2::ObjectType::Blob, path.as_os_str().as_encoded_bytes())?;
        Ok(root.join(format!("{key}.toml")))
    }

    fn sync_connection(&self, file: &Path) -> Result<Option<Connection>> {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("Cannot read sync settings"),
        };
        // Parser errors can quote user-supplied credentials. Never display the document.
        let Settings { url, credential } =
            toml::from_str(&text).map_err(|_| anyhow!("Invalid sync settings TOML"))?;
        let bytes = STANDARD
            .decode(credential)
            .context("Invalid saved sync credential")?;
        let (bound_url, token): (String, String) = sql::unseal(
            file.parent().context("Missing settings directory")?,
            &self.secret,
            &bytes,
        )
        .map_err(|_| anyhow!("Cannot unlock saved sync credential; enter a new token"))?;
        let token = Zeroizing::new(token);
        ensure!(
            bound_url == url,
            "Mirror address changed; enter a new token"
        );
        Ok(Some((url, token)))
    }

    fn current_connection(&self) -> Result<Option<Connection>> {
        match config_root() {
            Some(root) => self.sync_connection(&self.sync_file(&root)?),
            None => Ok(None),
        }
    }

    pub fn sync_address(&self) -> Result<Option<String>> {
        Ok(self.current_connection()?.map(|(url, _)| url))
    }

    pub fn start_sync(&self) -> Result<Option<SyncSession>> {
        self.current_connection()?
            .map(|(url, token)| self.spawn_mirror(Mirror::new(&url, &token)?))
            .transpose()
    }

    /// Validate and persist before stopping the old worker; never run two publishers together.
    pub fn configure_sync(
        &self,
        session: &mut Option<SyncSession>,
        connection: Option<(&str, &str)>,
    ) -> Result<()> {
        let root = config_root().context("Cannot locate the user settings directory")?;
        self.configure_at(&self.sync_file(&root)?, session, connection)
    }

    fn configure_at(
        &self,
        file: &Path,
        session: &mut Option<SyncSession>,
        connection: Option<(&str, &str)>,
    ) -> Result<()> {
        let Some((url, token)) = connection else {
            match fs::remove_file(file) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e).context("Cannot remove sync settings"),
            }
            *session = None;
            return Ok(());
        };
        let url = url.trim();
        let mirror = Mirror::new(url, token)?;
        let dir = file.parent().context("Missing settings directory")?;
        fs::create_dir_all(dir)?;
        // Bind the token to its endpoint and never stage it inside the vault.
        let bytes = sql::seal(dir, &self.secret, &(url, token))?;
        let settings = Settings {
            url: url.into(),
            credential: STANDARD.encode(bytes),
        };
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(toml::to_string(&settings)?.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(file).context("Cannot save sync settings")?;
        drop(session.take());
        *session = Some(
            self.spawn_mirror(mirror)
                .context("Settings saved, but could not start sync")?,
        );
        Ok(())
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_round_trip_and_replace_without_revealing_or_redirecting_token() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let repo = dir.path().join("vault.git");
        let file = dir.path().join("settings/test.toml");
        let pass = Zeroizing::new("settings test passphrase".to_owned());
        let vault = Vault::init(&repo, pass.clone())?;
        let url = "http://127.0.0.1:1";
        let token = "test-bearer".repeat(4);
        let mut session = None;
        vault.configure_at(&file, &mut session, Some((url, &token)))?;
        assert!(session.is_some());
        let saved = fs::read_to_string(&file)?;
        assert!(saved.contains(url) && !saved.contains(&token));
        assert!(
            vault
                .configure_at(&file, &mut session, Some((url, "short")))
                .is_err()
        );
        assert!(session.is_some());
        assert_eq!(fs::read_to_string(&file)?, saved);
        drop(session.take());
        drop(vault);
        let vault = Vault::open(&repo, pass)?;
        let (address, secret) = vault.sync_connection(&file)?.unwrap();
        assert_eq!(address, url);
        assert_eq!(*secret, token);
        fs::write(&file, saved.replace(url, "https://other.invalid"))?;
        assert!(vault.sync_connection(&file).is_err());
        fs::write(&file, "this is not toml")?;
        assert!(vault.sync_connection(&file).is_err());
        vault.configure_at(&file, &mut session, None)?;
        assert!(session.is_none() && vault.sync_connection(&file)?.is_none());
        assert!(!file.exists());
        Ok(())
    }
}
