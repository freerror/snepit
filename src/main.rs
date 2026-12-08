use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use snepit::Vault;
use std::{env, fs, io::IsTerminal, path::PathBuf};
use zeroize::Zeroizing;

mod tui;

#[derive(Parser)]
#[command(
    version,
    about = "An offline terminal snippet vault",
    after_help = "First run: snepit init, then snepit. Use ? for keyboard help in the app.\n\
                  To back up your history, copy the entire vault directory with snepit closed.\n\
                  A lost passphrase cannot be recovered.\n\
                  Optional mirror (desktop and terminal): start instances from copies of the same vault.\n\
                  Set SNEPIT_SYNC_VAULT to the local vault path, SNEPIT_SYNC_URL to the HTTPS service URL,\n\
                  and SNEPIT_SYNC_TOKEN to its bearer token. Unset SNEPIT_SYNC_VAULT to work local-only."
)]
struct Cli {
    /// Override the default vault (%LOCALAPPDATA%\Snepit\vault.git on Windows; $XDG_DATA_HOME/snepit/vault.git on Unix).
    #[arg(long, global = true, value_name = "DIRECTORY")]
    vault: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a private, passphrase-encrypted vault.
    Init,
}

#[cfg(windows)]
fn default_vault() -> Result<PathBuf> {
    snepit::local_vault_path(env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .context("Cannot locate LocalAppData; specify --vault")
}

#[cfg(all(test, windows))]
#[test]
fn windows_tui_uses_desktop_vault_unless_overridden() -> Result<()> {
    let expected =
        snepit::local_vault_path(env::var_os("LOCALAPPDATA").map(PathBuf::from)).unwrap();
    assert!(expected.is_absolute() && expected.ends_with("Snepit/vault.git"));
    for argv in [
        vec!["snepit"],
        vec!["snepit", "init"],
        vec!["snepit", "--vault", "alternate"],
    ] {
        let path = Cli::try_parse_from(&argv)?
            .vault
            .map_or_else(default_vault, Ok)?;
        assert_eq!(
            path,
            if argv.contains(&"--vault") {
                PathBuf::from("alternate")
            } else {
                expected.clone()
            }
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn default_vault() -> Result<PathBuf> {
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".local/share"))
        })
        .context("Set XDG_DATA_HOME or specify --vault")?;
    Ok(base.join("snepit/vault.git"))
}

fn main() -> Result<()> {
    let args = Cli::parse();
    let path = args.vault.map_or_else(default_vault, Ok)?;
    match args.command {
        Some(Command::Init) => {
            ensure!(!path.exists(), "Vault already exists: {}", path.display());
            let secret = Zeroizing::new(rpassword::prompt_password("New vault passphrase: ")?);
            let again = Zeroizing::new(rpassword::prompt_password("Confirm passphrase: ")?);
            ensure!(*secret == *again, "Passphrases did not match");
            drop(again);
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            Vault::init(&path, secret)?;
            println!(
                "Vault created at {}. Run snepit with the same --vault option (if supplied).",
                path.display()
            );
            Ok(())
        }
        None => {
            ensure!(
                std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
                "Opening snepit requires an interactive terminal"
            );
            ensure!(
                path.exists(),
                "Vault not found at {} (run snepit init first)",
                path.display()
            );
            let secret = Zeroizing::new(rpassword::prompt_password("Vault passphrase: ")?);
            tui::run(Vault::open(&path, secret)?)
        }
    }
}
