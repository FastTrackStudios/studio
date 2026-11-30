//! `.session-history`: one Turso file, embedded and local (no sync, no
//! network), holding the project's Loro document as
//!
//! ```text
//! meta       key → value               the schema this build writes
//! updates    seq → at, data            every step's changes, appended, never rewritten
//! snapshots  upto → at, data           the whole document as of update `upto`
//! saves      seq → upto, hash, file    each `.session` write: the update it
//!                                      corresponds to and the SHA-256 of its text
//! ```
//!
//! Opening reads the newest snapshot and every update after it. Turso's
//! API is async; the store drives it to completion on the calling thread
//! (old Studio's `session-format` store did the same, with the same pins).

use std::path::Path;

use sha2::{Digest, Sha256};

/// The schema this build writes, kept in `meta.schema`.
pub const SCHEMA: i64 = 1;

/// A snapshot is taken once this many updates have been appended since the last.
pub const SNAPSHOT_EVERY: i64 = 64;

/// Why the history file couldn't be read or written.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the history file: {0}")]
    Database(#[from] turso::Error),
    #[error("the history file is schema {found}; this build reads {SCHEMA}")]
    Schema { found: i64 },
    #[error("the history file holds a value that isn't bytes")]
    NotBytes,
    #[error("a change couldn't be written to the history: {0}")]
    Unwritten(String),
}

pub type StoreResult<T> = Result<T, StoreError>;

/// A `.session` write: which update it was written at, and its text's hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavePoint {
    pub upto: i64,
    pub hash: String,
    pub file: String,
}

/// What a history holds, to load a document from: the newest snapshot (if
/// any) and every update after it, in order.
pub struct Stored {
    pub snapshot: Option<Vec<u8>>,
    pub updates: Vec<Vec<u8>>,
}

/// The history file, open.
pub struct Store {
    conn: turso::Connection,
    /// Kept so the file stays open as long as the store.
    _db: turso::Database,
}

/// Run `future` to completion here.
fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    pollster::block_on(future)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// A text's name in the save points: its SHA-256, lowercase hex.
pub fn hash_of(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(row: &turso::Row, column: usize) -> StoreResult<Vec<u8>> {
    match row.get_value(column)? {
        turso::Value::Blob(data) => Ok(data),
        turso::Value::Null | turso::Value::Integer(_) | turso::Value::Real(_) | turso::Value::Text(_) => Err(StoreError::NotBytes),
    }
}

impl Store {
    /// Open the history file at `path`, made if it isn't there.
    pub fn open(path: &Path) -> StoreResult<Store> {
        run(async {
            let db = turso::Builder::new_local(&path.to_string_lossy()).build().await?;
            let conn = db.connect()?;
            for sql in [
                "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
                "CREATE TABLE IF NOT EXISTS updates (seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, data BLOB NOT NULL)",
                "CREATE TABLE IF NOT EXISTS snapshots (upto INTEGER PRIMARY KEY, at INTEGER NOT NULL, data BLOB NOT NULL)",
                "CREATE TABLE IF NOT EXISTS saves (seq INTEGER PRIMARY KEY AUTOINCREMENT, upto INTEGER NOT NULL, \
                 hash TEXT NOT NULL, file TEXT NOT NULL, at INTEGER NOT NULL)",
            ] {
                conn.execute(sql, ()).await?;
            }
            let store = Store { conn, _db: db };
            let mut rows = store.conn.query("SELECT value FROM meta WHERE key = 'schema'", ()).await?;
            match rows.next().await? {
                None => {
                    drop(rows);
                    store
                        .conn
                        .execute("INSERT INTO meta (key, value) VALUES ('schema', ?1)", (SCHEMA.to_string(),))
                        .await?;
                }
                Some(row) => {
                    let found = row.get::<String>(0)?.parse().unwrap_or(-1);
                    if found != SCHEMA {
                        return Err(StoreError::Schema { found });
                    }
                }
            }
            Ok(store)
        })
    }

    /// Append one step's changes. Returns its number.
    pub fn append(&self, update: &[u8]) -> StoreResult<i64> {
        run(async {
            self.conn
                .execute("INSERT INTO updates (at, data) VALUES (?1, ?2)", (now(), update.to_vec()))
                .await?;
            self.last_update_async().await
        })
    }

    async fn last_update_async(&self) -> StoreResult<i64> {
        let mut rows = self.conn.query("SELECT COALESCE(MAX(seq), 0) FROM updates", ()).await?;
        Ok(match rows.next().await? {
            Some(row) => row.get(0)?,
            None => 0,
        })
    }

    /// The number of the last update appended; 0 when there are none.
    pub fn last_update(&self) -> StoreResult<i64> {
        run(self.last_update_async())
    }

    /// The update the newest snapshot holds the document as of; 0 when there's none.
    pub fn last_snapshot(&self) -> StoreResult<i64> {
        run(async {
            let mut rows = self.conn.query("SELECT COALESCE(MAX(upto), 0) FROM snapshots", ()).await?;
            Ok(match rows.next().await? {
                Some(row) => row.get(0)?,
                None => 0,
            })
        })
    }

    /// Keep the whole document as of update `upto`.
    pub fn snapshot(&self, upto: i64, document: &[u8]) -> StoreResult<()> {
        run(async {
            self.conn
                .execute(
                    "INSERT INTO snapshots (upto, at, data) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(upto) DO UPDATE SET at = excluded.at, data = excluded.data",
                    (upto, now(), document.to_vec()),
                )
                .await?;
            Ok(())
        })
    }

    /// The newest snapshot and every update after it.
    pub fn load(&self) -> StoreResult<Stored> {
        run(async {
            let mut rows = self
                .conn
                .query("SELECT upto, data FROM snapshots ORDER BY upto DESC LIMIT 1", ())
                .await?;
            let (upto, snapshot) = match rows.next().await? {
                Some(row) => (row.get::<i64>(0)?, Some(bytes(&row, 1)?)),
                None => (0, None),
            };
            drop(rows);
            let mut rows = self
                .conn
                .query("SELECT data FROM updates WHERE seq > ?1 ORDER BY seq", (upto,))
                .await?;
            let mut updates = Vec::new();
            while let Some(row) = rows.next().await? {
                updates.push(bytes(&row, 0)?);
            }
            Ok(Stored { snapshot, updates })
        })
    }

    /// Note that `file`, whose text hashes to `hash`, was written as of update `upto`.
    pub fn save_point(&self, upto: i64, hash: &str, file: &str) -> StoreResult<()> {
        run(async {
            self.conn
                .execute(
                    "INSERT INTO saves (upto, hash, file, at) VALUES (?1, ?2, ?3, ?4)",
                    (upto, hash.to_string(), file.to_string(), now()),
                )
                .await?;
            Ok(())
        })
    }

    /// The last `.session` write, if there's been one.
    pub fn last_save(&self) -> StoreResult<Option<SavePoint>> {
        run(async {
            let mut rows = self
                .conn
                .query("SELECT upto, hash, file FROM saves ORDER BY seq DESC LIMIT 1", ())
                .await?;
            Ok(match rows.next().await? {
                Some(row) => Some(SavePoint {
                    upto: row.get(0)?,
                    hash: row.get(1)?,
                    file: row.get(2)?,
                }),
                None => None,
            })
        })
    }

    /// How many updates the history holds (they're never removed).
    pub fn update_count(&self) -> StoreResult<i64> {
        run(async {
            let mut rows = self.conn.query("SELECT COUNT(*) FROM updates", ()).await?;
            Ok(match rows.next().await? {
                Some(row) => row.get(0)?,
                None => 0,
            })
        })
    }
}
