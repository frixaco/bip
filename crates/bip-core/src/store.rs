//! Cross-platform private file I/O, atomic writes, and the consolidated kernel state DB.
use rusqlite::Connection;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Create a directory readable only by the current user (`0o700` on Unix).
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

/// Create or open a file for appending with owner-only permissions (`0o600` on Unix).
pub fn open_private_append(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// Create a brand-new private file (`create_new`, `0o600` on Unix).
pub fn create_private_new(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// Atomically replace `path` with `bytes`, preserving `0o600` permissions.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_checked(path, bytes, false, || Ok(()))
}

/// Atomically replace `path` with `bytes`, optionally preserving existing file
/// permissions and running a pre-rename check (used for stow symlink safety).
pub fn write_atomic_checked(
    path: &Path,
    bytes: &[u8],
    preserve_permissions: bool,
    before_rename: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent directory"))?;
    fs::create_dir_all(parent)?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".bip-{}-{seq}.tmp", std::process::id()));
    let mut file = create_private_new(&tmp)?;
    let result = (|| {
        file.write_all(bytes)?;
        if preserve_permissions {
            file.set_permissions(fs::metadata(path)?.permissions())?;
        }
        file.sync_all()?;
        before_rename()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub const STATE_DB_FILE: &str = "state.sqlite";

/// Persistent handle to the consolidated kernel SQLite database (`state.sqlite`).
#[derive(Clone)]
pub struct StateDb(Arc<Mutex<Connection>>);

impl StateDb {
    pub fn open(data: &Path) -> rusqlite::Result<Self> {
        let map_io = |e: io::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
        create_private_dir(data).map_err(map_io)?;
        let path = data.join(STATE_DB_FILE);
        open_private_append(&path).map_err(map_io)?;
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        let _ = db.pragma_update(None, "journal_mode", "WAL");
        let _ = db.pragma_update(None, "synchronous", "NORMAL");
        match db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? {
            0 => db.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS usage(id TEXT PRIMARY KEY, count INTEGER NOT NULL, last INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS picks(query TEXT PRIMARY KEY, id TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS emoji(symbol TEXT PRIMARY KEY, pin INTEGER, keywords TEXT NOT NULL DEFAULT '');
                 CREATE TABLE IF NOT EXISTS shelf(id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT UNIQUE NOT NULL);
                 CREATE TABLE IF NOT EXISTS script_grants(path TEXT PRIMARY KEY, hash BLOB NOT NULL);
                 CREATE TABLE IF NOT EXISTS link_grants(invocation BLOB PRIMARY KEY);
                 CREATE TABLE IF NOT EXISTS ext_storage(owner TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(owner, key)) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS ext_grants(owner TEXT PRIMARY KEY, digest BLOB NOT NULL);
                 CREATE TABLE IF NOT EXISTS ext_state(owner TEXT PRIMARY KEY, enabled INTEGER NOT NULL, source TEXT);
                 CREATE TABLE IF NOT EXISTS ext_settings(owner TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(owner, key)) WITHOUT ROWID;
                 PRAGMA user_version = 3;
                 COMMIT;",
            )?,
            1 => db.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS ext_grants(owner TEXT PRIMARY KEY, digest BLOB NOT NULL);
                 CREATE TABLE IF NOT EXISTS ext_state(owner TEXT PRIMARY KEY, enabled INTEGER NOT NULL, source TEXT);
                 CREATE TABLE IF NOT EXISTS ext_settings(owner TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(owner, key)) WITHOUT ROWID;
                 PRAGMA user_version = 3;
                 COMMIT;",
            )?,
            2 => db.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS ext_state(owner TEXT PRIMARY KEY, enabled INTEGER NOT NULL, source TEXT);
                 CREATE TABLE IF NOT EXISTS ext_settings(owner TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(owner, key)) WITHOUT ROWID;
                 PRAGMA user_version = 3;
                 COMMIT;",
            )?,
            3 => {}
            _ => {
                return Err(rusqlite::Error::ToSqlConversionFailure(
                    "Unsupported Bip state database schema".into(),
                ));
            }
        }
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    pub fn with<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let mut guard = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        f(&mut guard)
    }
}
