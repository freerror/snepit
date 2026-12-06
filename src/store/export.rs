use super::{Vault, platform};
use anyhow::{Context, Result, ensure};
use git2::{Repository, RepositoryInitOptions, Signature};
use serde::Serialize;
use std::{fs, path::Path};

#[cfg(windows)]
#[path = "windows_acl.rs"]
mod acl;

impl Vault {
    /// Export current saved items only, never vault history, recovery data or editor state.
    pub fn export_plaintext(&self, destination: &Path) -> Result<()> {
        ensure!(
            destination.is_absolute(),
            "Enter an absolute path for the new export folder"
        );
        let parent = destination
            .parent()
            .context("Choose a new folder, not a drive root")?;
        let parent_path = parent
            .canonicalize()
            .context("The parent folder must already exist")?;
        ensure!(
            !parent_path.starts_with(self.repo.path().canonicalize()?),
            "Choose a folder outside the vault"
        );
        ensure!(
            !destination.try_exists()?,
            "The export folder already exists; choose a new folder"
        );
        // Plaintext exports, unlike encrypted vaults, need a private staging folder.
        #[cfg(windows)]
        acl::check_export_parent(parent)?;
        // The guard removes the plaintext staging tree on ordinary errors.
        let stage =
            platform::stage(destination).context("Could not create a private export folder")?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = fs::symlink_metadata(stage.path())?;
            ensure!(
                meta.is_dir() && meta.permissions().mode() & 0o077 == 0,
                "The export folder must have private permissions"
            );
        }
        self.write_export(stage.path())?;
        platform::publish(stage, destination).context("Could not publish export")
    }

    fn write_export(&self, root: &Path) -> Result<()> {
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main")
            .no_reinit(true)
            .external_template(false);
        let repo = Repository::init_opts(root, &opts)?;
        let mut index = repo.index()?;
        let data = self.collection();
        let mut write = |name: &str, bytes: &[u8]| -> Result<()> {
            fs::write(root.join(name), bytes)?;
            index.add_path(Path::new(name))?;
            Ok(())
        };
        // Keep CRLF, mixed line endings and literal template sources exact in Git too.
        write(
            ".gitattributes",
            b"* -text -filter -ident -working-tree-encoding\n",
        )?;
        write("projects.json", &pretty(&data.projects)?)?;
        write("contexts.json", &pretty(&data.contexts)?)?;
        fs::create_dir(root.join("snippets"))?;
        for (id, s) in &data.snippets {
            // Only numeric vault IDs enter paths, never user-controlled titles or tags.
            write(&format!("snippets/{id}.txt"), s.body.as_bytes())?;
            let metadata = serde_json::json!({
                "title": s.title, "notes": s.notes, "tags": s.tags, "project": s.project,
                "status": s.status, "archived": s.archived, "modified": s.modified,
                "language": s.language, "expand_on_copy": s.expand_on_copy,
            });
            write(&format!("snippets/{id}.json"), &pretty(&metadata)?)?;
        }
        index.write()?;
        let tree = repo.find_tree(index.write_tree()?)?;
        let signer = Signature::now("Snepit", "export@localhost")?;
        repo.commit(
            Some("HEAD"),
            &signer,
            &signer,
            "Export saved snippets and projects",
            &tree,
            &[],
        )?;
        Ok(())
    }
}

fn pretty(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}
