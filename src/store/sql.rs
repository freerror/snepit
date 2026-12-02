use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, ffi};
use serde::{Serialize, de::DeserializeOwned};
use std::{fs, path::Path};
use zeroize::Zeroizing;

fn connect(path: &Path, secret: &str, flags: OpenFlags) -> Result<Connection> {
    ensure!(!secret.is_empty(), "A vault passphrase is required");
    let db = Connection::open_with_flags(path, flags)?;
    let version: String = db.query_row("PRAGMA cipher_version", [], |row| row.get(0))?;
    ensure!(version.starts_with("4."), "SQLCipher 4 is required");
    // Prevent SQLCipher from interpreting user input as its raw hexadecimal key syntax.
    let passphrase = Zeroizing::new(format!("snepit:v1:{secret}"));
    let len = passphrase.len().try_into().context("Passphrase too long")?;
    // SQLCipher copies the bytes; no SQL statement needs to carry the secret.
    let result = unsafe { ffi::sqlite3_key(db.handle(), passphrase.as_ptr().cast(), len) };
    ensure!(result == ffi::SQLITE_OK, "Could not configure SQLCipher");
    db.pragma_update(None, "cipher_memory_security", "ON")?;
    db.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(db)
}

pub(super) fn seal(repo: &Path, secret: &str, value: &impl Serialize) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir_in(repo)?;
    let path = dir.path().join("snapshot");
    let mut db = connect(
        &path,
        secret,
        OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    // This staging database is never published until it is closed. It needs
    // neither a disk-backed rollback journal nor a persistent WAL sidecar.
    let mode: String = db.query_row("PRAGMA journal_mode = MEMORY", [], |row| row.get(0))?;
    ensure!(mode == "memory", "Could not configure an in-memory journal");
    let tx = db.transaction()?;
    let payload = Zeroizing::new(serde_json::to_vec(value)?);
    tx.execute_batch("PRAGMA user_version = 1; CREATE TABLE snapshot (payload BLOB NOT NULL);")?;
    tx.execute("INSERT INTO snapshot VALUES (?1)", [payload.as_slice()])?;
    tx.commit()?;
    db.close().map_err(|(_, error)| error)?;
    let bytes = fs::read(path)?;
    ensure!(
        !bytes.starts_with(b"SQLite format 3\0"),
        "Refusing to publish unencrypted storage"
    );
    dir.close()?;
    Ok(bytes)
}

pub(super) fn unseal<T: DeserializeOwned>(repo: &Path, secret: &str, bytes: &[u8]) -> Result<T> {
    ensure!(
        !bytes.starts_with(b"SQLite format 3\0"),
        "Unencrypted vault snapshots are not supported"
    );
    let dir = tempfile::tempdir_in(repo)?;
    let path = dir.path().join("snapshot");
    fs::write(&path, bytes)?;
    let db = connect(&path, secret, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let version: u32 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .context("Could not unlock snapshot (incorrect passphrase or damaged vault)")?;
    ensure!(version == 1, "Unsupported vault format version {version}");
    let payload = Zeroizing::new(db.query_row("SELECT payload FROM snapshot", [], |row| {
        row.get::<_, Vec<u8>>(0)
    })?);
    let snapshot = serde_json::from_slice(&payload).context("Invalid snapshot data")?;
    db.close().map_err(|(_, error)| error)?;
    dir.close()?;
    Ok(snapshot)
}
