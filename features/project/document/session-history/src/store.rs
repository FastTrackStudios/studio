//! `.session-history`: one Turso file, embedded and local (no sync, no
//! network), holding the project's Loro document as
//!
//! ```text
//! meta       key → value               the schema this build writes; the app's
//!                                      version that last saved it; which version
//!                                      of the song was open from which step on,
//!                                      and the song's own as it was left (an
//!                                      older build reads neither)
//! updates    seq → at, data            every step's changes, appended, never rewritten
//! snapshots  upto → at, data           the whole document as of update `upto`
//! saves      seq → upto, hash, file    each `.session` write: the update it
//!                                      corresponds to and the SHA-256 of its text
//! steps       revision → version, step  the history's steps (`history::Step`
//!                                      as JSON) and the document's version after each
//! marks       name → at, at_when        names set on the history
//! checkpoints name → at, parent, text   versions of the song: its text as it
//!                                      was, so a checkpoint outlives a prune
//! writes      seq → text, song, show    the text files' hashes and what they say
//!                                      together, noted before they are written:
//!                                      the last write that finished, and any
//!                                      after it that was cut short
//! ```
//!
//! The last four came after the first four, beside them: a file written
//! before them opens and gains them empty.
//!
//! Opening reads the newest snapshot and every update after it. Turso's
//! API is async; the store drives it to completion on the calling thread
//! (old Studio's `session-format` store did the same, with the same pins).

use std::{
    path::Path,
    sync::{PoisonError, RwLock, RwLockReadGuard},
};

use sha2::{Digest, Sha256};
use turso::transaction::TransactionBehavior;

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

/// The text files as they were written (or were being): each one's hash as
/// it is on disk, and the project they say, as one session text. The text
/// and not the document's version: a history let go of still has what the
/// files were made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    pub song: String,
    pub show: Option<String>,
    /// For files somebody else wrote, noted before what they changed goes in
    /// the history: its last update then. With one after it, it went in.
    pub after: Option<i64>,
}

/// What a history holds, to load a document from: the newest snapshot (if
/// any) and every update after it, in order.
pub struct Stored {
    pub snapshot: Option<Vec<u8>>,
    pub updates: Vec<Vec<u8>>,
}

impl Stored {
    /// All of it, in the order a document takes it in.
    pub fn all(self) -> Vec<Vec<u8>> {
        self.snapshot.into_iter().chain(self.updates).collect()
    }
}

/// The history file, open. The file it's in can go with its drive, and be
/// opened again ([`Store::go_on_in`]).
pub struct Store {
    file: RwLock<Option<File>>,
}

struct File {
    conn: turso::Connection,
    /// Kept so the file stays open as long as the store.
    _db: turso::Database,
}

/// The connection of a [`Store`] that has its file, which it keeps meanwhile.
struct Conn<'a>(RwLockReadGuard<'a, Option<File>>);

impl std::ops::Deref for Conn<'_> {
    type Target = turso::Connection;
    fn deref(&self) -> &turso::Connection {
        &self.0.as_ref().expect("looked at as it was taken").conn
    }
}

/// How long opening waits for another's write to end.
const OPEN_WAITS: std::time::Duration = std::time::Duration::from_secs(3);

/// How often a file another program has is looked at again.
const OPEN_LOOKS: std::time::Duration = std::time::Duration::from_millis(50);

/// The file at `path`, once no other program has it: one that's closing has
/// it for a moment longer than the song itself.
async fn the_file(path: &Path) -> StoreResult<turso::Database> {
    let end = std::time::Instant::now() + OPEN_WAITS;
    loop {
        match turso::Builder::new_local(&path.to_string_lossy()).build().await {
            Err(why) if is_anothers(&why) && std::time::Instant::now() < end => std::thread::sleep(OPEN_LOOKS),
            opened => return Ok(opened?),
        }
    }
}

/// Whether another program has the file to itself. The library has no error
/// of its own for it, only these words.
fn is_anothers(why: &turso::Error) -> bool {
    why.to_string().contains("locked by another process")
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
            let db = the_file(path).await?;
            let mut conn = db.connect()?;
            // A transaction begun to write takes in the database of temporary
            // tables too. As a file it's made for each song that's opened, and
            // waited for until it's on the disk, twice: seconds on a busy
            // drive, for a file that's empty.
            conn.pragma_update("temp_store", "MEMORY").await?;
            // A first save needs just one durable commit for all the tables and their version.
            // Another copy of the song may be keeping a step just now: that's
            // over in a moment, and no reason not to open it.
            conn.busy_timeout(OPEN_WAITS)?;
            let schema = conn.transaction_with_behavior(TransactionBehavior::Immediate).await?;
            for sql in [
                "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
                "CREATE TABLE IF NOT EXISTS updates (seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, data BLOB NOT NULL)",
                "CREATE TABLE IF NOT EXISTS snapshots (upto INTEGER PRIMARY KEY, at INTEGER NOT NULL, data BLOB NOT NULL)",
                "CREATE TABLE IF NOT EXISTS saves (seq INTEGER PRIMARY KEY AUTOINCREMENT, upto INTEGER NOT NULL, \
                 hash TEXT NOT NULL, file TEXT NOT NULL, at INTEGER NOT NULL)",
                "CREATE TABLE IF NOT EXISTS steps (revision INTEGER PRIMARY KEY, version BLOB NOT NULL, step TEXT NOT NULL)",
                "CREATE TABLE IF NOT EXISTS marks (name TEXT PRIMARY KEY, at INTEGER NOT NULL, at_when INTEGER NOT NULL)",
                "CREATE TABLE IF NOT EXISTS checkpoints (name TEXT PRIMARY KEY, at INTEGER NOT NULL, parent TEXT, \
                 text TEXT NOT NULL, at_when INTEGER NOT NULL)",
                "CREATE TABLE IF NOT EXISTS writes (seq INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL, \
                 song TEXT NOT NULL, show TEXT, taken_after INTEGER)",
            ] {
                schema.execute(sql, ()).await?;
            }
            let mut rows = schema.query("SELECT value FROM meta WHERE key = 'schema'", ()).await?;
            match rows.next().await? {
                None => {
                    drop(rows);
                    schema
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
            // A folder copied to another machine can still contain absolute
            // paths into the original. Remember that root with the history.
            schema
                .execute(
                    "INSERT OR IGNORE INTO meta (key, value) VALUES ('song_folder', ?1)",
                    (path.parent().unwrap_or(Path::new(".")).to_string_lossy().into_owned(),),
                )
                .await?;
            schema.commit().await?;
            conn.busy_timeout(std::time::Duration::ZERO)?;
            Ok(Store {
                file: RwLock::new(Some(File { conn, _db: db })),
            })
        })
    }

    /// The connection to the file there is now.
    fn conn(&self) -> StoreResult<Conn<'_>> {
        let file = self.file.read().unwrap_or_else(PoisonError::into_inner);
        match *file {
            Some(_) => Ok(Conn(file)),
            None => Err(StoreError::Unwritten("its drive isn't connected".into())),
        }
    }

    /// Let go of the file: nothing is read or written until there's another.
    pub fn close(&self) {
        *self.file.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// From now on, the file `other` has open.
    pub fn go_on_in(&self, other: Store) {
        *self.file.write().unwrap_or_else(PoisonError::into_inner) = other.file.into_inner().unwrap_or_else(PoisonError::into_inner);
    }

    /// Append one step's changes. Returns its number.
    pub fn append(&self, update: &[u8]) -> StoreResult<i64> {
        run(async {
            self.conn()?
                .execute("INSERT INTO updates (at, data) VALUES (?1, ?2)", (now(), update.to_vec()))
                .await?;
            self.last_update_async().await
        })
    }

    /// Carry the waiting rows and their latest snapshot in one commit.
    /// A snapshot covers exactly the prefix present when it was taken.
    pub fn append_batch(&self, updates: Vec<Vec<u8>>, snapshot: Option<(usize, Vec<u8>)>) -> StoreResult<()> {
        run(async {
            self.undo_what_is_open().await?;
            let written = self.write_batch(updates, snapshot).await;
            if written.is_err()
                && let Err(why) = self.undo_what_is_open().await
            {
                tracing::error!(%why, "a batch that failed half way isn't undone yet");
            }
            written
        })
    }

    async fn write_batch(&self, mut updates: Vec<Vec<u8>>, snapshot: Option<(usize, Vec<u8>)>) -> StoreResult<()> {
        let sql = "INSERT INTO updates (at, data) VALUES (?1, ?2)";
        if updates.len() == 1 && snapshot.is_none() {
            self.conn()?.execute(sql, (now(), updates.pop().expect("one update"))).await?;
            return Ok(());
        }
        let mut conn = self.conn()?.clone();
        let tx = conn.transaction().await?;
        let mut prefix = None;
        for (index, data) in updates.into_iter().enumerate() {
            tx.execute(sql, (now(), data)).await?;
            if snapshot.as_ref().is_some_and(|(count, _)| index + 1 == *count) {
                prefix = Some(tx.last_insert_rowid());
            }
        }
        if let (Some(upto), Some((_, data))) = (prefix, snapshot) {
            tx.execute("INSERT INTO snapshots (upto, at, data) VALUES (?1, ?2, ?3)", (upto, now(), data))
                .await?;
            tx.execute("DELETE FROM snapshots WHERE upto < ?1", (upto,)).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Undo a batch that failed half way. The library leaves its transaction
    /// open, and does this only for the clone of the connection it was begun
    /// on: whatever is written next would go in it, be taken for written, and
    /// go with it as the file closes.
    async fn undo_what_is_open(&self) -> StoreResult<()> {
        if !self.conn()?.is_autocommit()? {
            self.conn()?.execute("ROLLBACK", ()).await?;
        }
        Ok(())
    }

    async fn last_update_async(&self) -> StoreResult<i64> {
        // Pruned, only the snapshot says how far it went.
        let last = "SELECT MAX(COALESCE((SELECT MAX(seq) FROM updates), 0), COALESCE((SELECT MAX(upto) FROM snapshots), 0))";
        let mut rows = self.conn()?.query(last, ()).await?;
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
            let mut rows = self.conn()?.query("SELECT COALESCE(MAX(upto), 0) FROM snapshots", ()).await?;
            Ok(match rows.next().await? {
                Some(row) => row.get(0)?,
                None => 0,
            })
        })
    }

    /// Keep `snapshot` of the log's first `count` updates, only if those are
    /// still all there, unpruned, as we read them. What was appended since
    /// is read after it. One atomic insert, never replacing a newer snapshot
    /// or deleting anything, even when another writer wins the race.
    pub fn cache_initial(&self, count: i64, snapshot: Vec<u8>) -> StoreResult<bool> {
        run(async {
            let inserted = self
                .conn()?
                .execute(
                    "INSERT INTO snapshots (upto, at, data) SELECT ?1, ?2, ?3 \
                 WHERE NOT EXISTS (SELECT 1 FROM snapshots) \
                 AND (SELECT COUNT(*) FROM updates WHERE seq BETWEEN 1 AND ?1) = ?1",
                    (count, now(), snapshot),
                )
                .await?;
            Ok(inserted == 1)
        })
    }

    /// Keep the whole document as of update `upto`, in place of the
    /// snapshots before it: opening reads only the newest, and each holds
    /// the whole document with its history, so an older one is never read
    /// again (and a history kept every 64 updates would otherwise grow by
    /// a whole document each time).
    pub fn snapshot(&self, upto: i64, document: &[u8]) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute(
                    "INSERT INTO snapshots (upto, at, data) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(upto) DO UPDATE SET at = excluded.at, data = excluded.data",
                    (upto, now(), document.to_vec()),
                )
                .await?;
            self.conn()?.execute("DELETE FROM snapshots WHERE upto < ?1", (upto,)).await?;
            Ok(())
        })
    }

    /// Fold the write-ahead log into the history file and empty it. Turso
    /// leaves it growing a page per write otherwise (3.7 MB of log for a
    /// 4 KB file after 192 small edits, each saved).
    pub fn checkpoint(&self) -> StoreResult<()> {
        run(async {
            let mut rows = self.conn()?.query("PRAGMA wal_checkpoint(TRUNCATE)", ()).await?;
            while rows.next().await?.is_some() {}
            Ok(())
        })
    }

    /// The bytes the history keeps: its updates', and its snapshots'.
    pub fn bytes(&self) -> StoreResult<(u64, u64)> {
        run(async {
            let mut rows = self
                .conn()?
                .query(
                    "SELECT COALESCE((SELECT SUM(LENGTH(data)) FROM updates), 0), COALESCE((SELECT SUM(LENGTH(data)) FROM snapshots), 0)",
                    (),
                )
                .await?;
            let (updates, snapshots): (i64, i64) = match rows.next().await? {
                Some(row) => (row.get(0)?, row.get(1)?),
                None => (0, 0),
            };
            Ok((u64::try_from(updates).unwrap_or(0), u64::try_from(snapshots).unwrap_or(0)))
        })
    }

    /// The newest snapshot and every update after it.
    pub fn load(&self) -> StoreResult<Stored> {
        run(async {
            let mut rows = self
                .conn()?
                .query("SELECT upto, data FROM snapshots ORDER BY upto DESC LIMIT 1", ())
                .await?;
            let (upto, snapshot) = match rows.next().await? {
                Some(row) => (row.get::<i64>(0)?, Some(bytes(&row, 1)?)),
                None => (0, None),
            };
            drop(rows);
            let mut rows = self
                .conn()?
                .query("SELECT data FROM updates WHERE seq > ?1 ORDER BY seq", (upto,))
                .await?;
            let mut updates = Vec::new();
            while let Some(row) = rows.next().await? {
                updates.push(bytes(&row, 0)?);
            }
            Ok(Stored { snapshot, updates })
        })
    }

    /// What the document was at update `upto`, or `None` when the history no
    /// longer goes back to it (it was let go of).
    pub fn load_upto(&self, upto: i64) -> StoreResult<Option<Stored>> {
        self.load_through(upto, true)
    }

    /// Replay only a continuous sequence from the beginning. After
    /// pruning, the missing rows make this return None.
    pub fn without_snapshot(&self, upto: i64) -> StoreResult<Option<Stored>> {
        self.load_through(upto, false)
    }

    fn load_through(&self, upto: i64, use_snapshot: bool) -> StoreResult<Option<Stored>> {
        run(async {
            // Older builds noted a save just after a prune as of 0: it's of
            // the snapshot the prune left, just before the first update.
            let mut rows = self
                .conn()?
                .query("SELECT MIN(seq), (SELECT COALESCE(MAX(upto), 0) FROM snapshots) FROM updates", ())
                .await?;
            let upto = match rows.next().await? {
                Some(row) if upto == 0 => match row.get::<Option<i64>>(0)? {
                    Some(first) => first - 1,
                    None => row.get(1)?,
                },
                Some(_) | None => upto,
            };
            drop(rows);
            let mut rows = self
                .conn()?
                .query(
                    "SELECT upto, data FROM snapshots WHERE upto <= ?1 ORDER BY upto DESC LIMIT 1",
                    (if use_snapshot { upto } else { -1 },),
                )
                .await?;
            let (from, snapshot) = match rows.next().await? {
                Some(row) => (row.get::<i64>(0)?, Some(bytes(&row, 1)?)),
                None => (0, None),
            };
            drop(rows);
            let mut rows = self
                .conn()?
                .query(
                    "SELECT seq, data FROM updates WHERE seq > ?1 AND seq <= ?2 ORDER BY seq",
                    (from, upto),
                )
                .await?;
            let mut updates = Vec::new();
            let mut last = from;
            while let Some(row) = rows.next().await? {
                if row.get::<i64>(0)? != last + 1 {
                    return Ok(None);
                }
                last += 1;
                updates.push(bytes(&row, 1)?);
            }
            Ok((last == upto).then_some(Stored { snapshot, updates }))
        })
    }

    /// Note that `file`, whose text hashes to `hash`, was written as of update `upto`.
    pub fn save_point(&self, upto: i64, hash: &str, file: &str) -> StoreResult<()> {
        run(async {
            self.conn()?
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
                .conn()?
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

    /// The update the first save is of: the document as its text first said it.
    pub(crate) fn first_save_point(&self) -> StoreResult<Option<i64>> {
        run(async {
            let mut rows = self.conn()?.query("SELECT upto FROM saves ORDER BY seq LIMIT 1", ()).await?;
            Ok(match rows.next().await? {
                Some(row) => Some(row.get(0)?),
                None => None,
            })
        })
    }

    /// The hash of the first text noted: the one the history began with, for
    /// a song that was there before it.
    pub(crate) fn first_save(&self) -> StoreResult<Option<String>> {
        run(async {
            let mut rows = self.conn()?.query("SELECT hash FROM saves ORDER BY seq LIMIT 1", ()).await?;
            Ok(match rows.next().await? {
                Some(row) => Some(row.get(0)?),
                None => None,
            })
        })
    }

    /// Whether the song was ever saved as a text of this hash.
    pub(crate) fn has_save(&self, hash: &str) -> StoreResult<bool> {
        run(async {
            let mut rows = self
                .conn()?
                .query("SELECT 1 FROM saves WHERE hash = ?1 LIMIT 1", (hash.to_owned(),))
                .await?;
            Ok(rows.next().await?.is_some())
        })
    }

    /// When the last save was noted (seconds).
    pub(crate) fn last_save_at(&self) -> StoreResult<Option<i64>> {
        self.time("SELECT MAX(at) FROM saves")
    }

    /// When the history began (seconds).
    pub(crate) fn begun_at(&self) -> StoreResult<Option<i64>> {
        self.time("SELECT MIN(at) FROM (SELECT at FROM updates UNION ALL SELECT at FROM snapshots UNION ALL SELECT at FROM saves)")
    }

    fn time(&self, sql: &'static str) -> StoreResult<Option<i64>> {
        run(async {
            let mut rows = self.conn()?.query(sql, ()).await?;
            Ok(match rows.next().await? {
                Some(row) => match row.get_value(0)? {
                    turso::Value::Integer(at) => Some(at),
                    _ => None,
                },
                None => None,
            })
        })
    }

    /// When the last change was kept.
    pub fn last_change(&self) -> StoreResult<Option<i64>> {
        run(async {
            let mut rows = self
                .conn()?
                .query(
                    "SELECT COALESCE((SELECT MAX(at) FROM updates), (SELECT MAX(at) FROM snapshots))",
                    (),
                )
                .await?;
            Ok(match rows.next().await? {
                Some(row) => match row.get_value(0)? {
                    turso::Value::Integer(at) => Some(at),
                    _ => None,
                },
                None => None,
            })
        })
    }

    /// Note text files about to be written, or read as they are.
    pub fn put_write(&self, written: &Written) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute(
                    "INSERT INTO writes (text, song, show, taken_after) VALUES (?1, ?2, ?3, ?4)",
                    (
                        written.text.clone(),
                        written.song.clone(),
                        written.show.clone().map_or(turso::Value::Null, turso::Value::Text),
                        written.after.map_or(turso::Value::Null, turso::Value::Integer),
                    ),
                )
                .await?;
            Ok(())
        })
    }

    /// The last write noted finished: those before it are let go of.
    pub fn write_finished(&self) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute("DELETE FROM writes WHERE seq < (SELECT MAX(seq) FROM writes)", ())
                .await?;
            Ok(())
        })
    }

    /// The write noted as `seq` finished, and it's the only one that counts.
    pub fn keep_write(&self, seq: i64) -> StoreResult<()> {
        run(async {
            self.conn()?.execute("DELETE FROM writes WHERE seq <> ?1", (seq,)).await?;
            Ok(())
        })
    }

    /// The write noted as `seq` never was.
    pub fn drop_write(&self, seq: i64) -> StoreResult<()> {
        run(async {
            self.conn()?.execute("DELETE FROM writes WHERE seq = ?1", (seq,)).await?;
            Ok(())
        })
    }

    /// The last write that finished, then those after it that didn't, each
    /// with its number.
    pub fn writes(&self) -> StoreResult<Vec<(i64, Written)>> {
        run(async {
            let mut rows = self
                .conn()?
                .query("SELECT seq, text, song, show, taken_after FROM writes ORDER BY seq", ())
                .await?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().await? {
                let written = Written {
                    text: row.get(1)?,
                    song: row.get(2)?,
                    show: match row.get_value(3)? {
                        turso::Value::Text(show) => Some(show),
                        turso::Value::Null | turso::Value::Integer(_) | turso::Value::Real(_) | turso::Value::Blob(_) => None,
                    },
                    after: row.get(4)?,
                };
                out.push((row.get(0)?, written));
            }
            Ok(out)
        })
    }

    pub(crate) fn meta(&self, key: &str) -> StoreResult<Option<String>> {
        run(async {
            let mut rows = self
                .conn()?
                .query("SELECT value FROM meta WHERE key = ?1", (key.to_owned(),))
                .await?;
            Ok(match rows.next().await? {
                Some(row) => Some(row.get(0)?),
                None => None,
            })
        })
    }

    pub(crate) fn set_meta(&self, key: &str, value: &str) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    (key.to_owned(), value.to_owned()),
                )
                .await?;
            Ok(())
        })
    }

    /// The version of the app that last saved the song here.
    pub fn saved_by(&self) -> StoreResult<Option<String>> {
        self.meta("saved_by")
    }

    pub fn set_saved_by(&self, version: &str) -> StoreResult<()> {
        self.set_meta("saved_by", version)
    }

    /// Which version of the song was open, by the step from which on it was,
    /// as JSON; none, its own all along.
    pub fn open_versions(&self) -> StoreResult<Option<String>> {
        self.meta("open_versions")
    }

    pub fn set_open_versions(&self, opened: &str) -> StoreResult<()> {
        self.set_meta("open_versions", opened)
    }

    /// The song's own version as text, as it was when another was opened in
    /// its place; none until one is.
    pub fn main_text(&self) -> StoreResult<Option<String>> {
        self.meta("main_text")
    }

    pub fn set_main_text(&self, text: &str) -> StoreResult<()> {
        self.set_meta("main_text", text)
    }

    /// How many updates the history holds (they're never removed).
    pub fn update_count(&self) -> StoreResult<i64> {
        run(async {
            let mut rows = self.conn()?.query("SELECT COUNT(*) FROM updates", ()).await?;
            Ok(match rows.next().await? {
                Some(row) => row.get(0)?,
                None => 0,
            })
        })
    }

    /// Keep (or keep again) the history's step `revision`: the document's
    /// version after it, and the step as JSON.
    pub fn put_step(&self, revision: i64, version: &[u8], step: &str) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute(
                    "INSERT INTO steps (revision, version, step) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(revision) DO UPDATE SET version = excluded.version, step = excluded.step",
                    (revision, version.to_vec(), step.to_string()),
                )
                .await?;
            Ok(())
        })
    }

    /// Every step kept: revision, version, step as JSON, in revision order.
    pub fn steps(&self) -> StoreResult<Vec<(i64, Vec<u8>, String)>> {
        run(async {
            let mut rows = self
                .conn()?
                .query("SELECT revision, version, step FROM steps ORDER BY revision", ())
                .await?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().await? {
                out.push((row.get(0)?, bytes(&row, 1)?, row.get(2)?));
            }
            Ok(out)
        })
    }

    pub fn put_mark(&self, name: &str, at: i64, when: i64) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute(
                    "INSERT INTO marks (name, at, at_when) VALUES (?1, ?2, ?3)",
                    (name.to_string(), at, when),
                )
                .await?;
            Ok(())
        })
    }

    pub fn delete_mark(&self, name: &str) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute("DELETE FROM marks WHERE name = ?1", (name.to_string(),))
                .await?;
            Ok(())
        })
    }

    /// Every mark: name, the revision it names, when it was set.
    pub fn marks(&self) -> StoreResult<Vec<(String, i64, i64)>> {
        run(async {
            let mut rows = self.conn()?.query("SELECT name, at, at_when FROM marks ORDER BY at", ()).await?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().await? {
                out.push((row.get(0)?, row.get(1)?, row.get(2)?));
            }
            Ok(out)
        })
    }

    /// Keep a checkpoint: the song's text as it is, at revision `at`.
    pub fn put_checkpoint(&self, checkpoint: &Checkpoint) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute(
                    "INSERT INTO checkpoints (name, at, parent, text, at_when) VALUES (?1, ?2, ?3, ?4, ?5)",
                    (
                        checkpoint.name.clone(),
                        checkpoint.at,
                        checkpoint.parent.clone().map_or(turso::Value::Null, turso::Value::Text),
                        checkpoint.text.clone(),
                        checkpoint.when,
                    ),
                )
                .await?;
            Ok(())
        })
    }

    pub fn delete_checkpoint(&self, name: &str) -> StoreResult<()> {
        run(async {
            self.conn()?
                .execute("DELETE FROM checkpoints WHERE name = ?1", (name.to_string(),))
                .await?;
            Ok(())
        })
    }

    /// Every checkpoint, oldest first.
    pub fn checkpoints(&self) -> StoreResult<Vec<Checkpoint>> {
        run(async {
            let mut rows = self
                .conn()?
                .query("SELECT name, at, parent, text, at_when FROM checkpoints ORDER BY at_when, name", ())
                .await?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().await? {
                let parent = match row.get_value(2)? {
                    turso::Value::Text(parent) => Some(parent),
                    _ => None,
                };
                out.push(Checkpoint {
                    name: row.get(0)?,
                    at: row.get(1)?,
                    parent,
                    text: row.get(3)?,
                    when: row.get(4)?,
                });
            }
            Ok(out)
        })
    }

    /// Let go of every update and snapshot, keeping `shallow` (the document
    /// as it is, with no history before it) as of update `upto`. The bytes
    /// given back: what was let go of, less what's kept in its place.
    pub fn compact(&self, upto: i64, shallow: &[u8]) -> StoreResult<u64> {
        run(async {
            let mut rows = self
                .conn()?
                .query(
                    "SELECT COALESCE((SELECT SUM(LENGTH(data)) FROM updates WHERE seq <= ?1), 0) + \
                     COALESCE((SELECT SUM(LENGTH(data)) FROM snapshots), 0)",
                    (upto,),
                )
                .await?;
            let before: i64 = match rows.next().await? {
                Some(row) => row.get(0)?,
                None => 0,
            };
            drop(rows);
            // The song as it is goes in before anything goes out: cut short
            // anywhere, the newest snapshot and what follows it are whole.
            self.conn()?
                .execute(
                    "INSERT INTO snapshots (upto, at, data) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(upto) DO UPDATE SET at = excluded.at, data = excluded.data",
                    (upto, now(), shallow.to_vec()),
                )
                .await?;
            self.conn()?.execute("DELETE FROM snapshots WHERE upto <> ?1", (upto,)).await?;
            self.conn()?.execute("DELETE FROM updates WHERE seq <= ?1", (upto,)).await?;
            Ok(u64::try_from(before).unwrap_or(0).saturating_sub(shallow.len() as u64))
        })
    }
}

/// A version of the song kept in its history: its text as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub name: String,
    /// The history's revision when it was made.
    pub at: i64,
    /// The version open when it was made.
    pub parent: Option<String>,
    pub text: String,
    /// Seconds since 1970.
    pub when: i64,
}

#[cfg(test)]
mod tests {
    use turso::transaction::Transaction;

    use super::*;

    /// Opened while another copy of the song is keeping a step.
    #[test]
    fn a_write_going_on_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let writing = Store::open(&path).unwrap();
        let (begun, wait) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            run(async {
                let conn = writing.conn().unwrap();
                let write = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).await.unwrap();
                write.execute("INSERT INTO meta VALUES ('a', 'b')", ()).await.unwrap();
                begun.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(100));
                write.commit().await.unwrap();
            });
        });
        wait.recv().unwrap();
        let opened = Store::open(&path).unwrap();
        other.join().unwrap();
        assert_eq!(opened.meta("a").unwrap().as_deref(), Some("b"));
    }

    /// The history the test below has a program of its own open.
    const TO_OPEN: &str = "SESSION_HISTORY_TEST_TO_OPEN";

    /// Opened where no temporary file can be made: none is, so none is
    /// waited for either.
    #[test]
    fn opening_makes_no_temporary_file() {
        if let Some(path) = std::env::var_os(TO_OPEN) {
            Store::open(Path::new(&path)).unwrap().append(b"one").unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        // A new history, then one that's there.
        for updates in [&["one"][..], &["one", "one"]] {
            let opened = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "store::tests::opening_makes_no_temporary_file"])
                .env(TO_OPEN, &path)
                .env("TMPDIR", dir.path().join("not there"))
                .output()
                .unwrap();
            assert!(opened.status.success(), "{}", String::from_utf8_lossy(&opened.stdout));
            assert_eq!(in_the_file(&path), batch(updates));
        }
    }

    /// The updates another reader of the file at `path` finds: those that are
    /// in it, not only asked for.
    fn in_the_file(path: &Path) -> Vec<Vec<u8>> {
        Store::open(path).unwrap().load().unwrap().updates
    }

    fn batch(updates: &[&str]) -> Vec<Vec<u8>> {
        updates.iter().map(|update| update.as_bytes().to_vec()).collect()
    }

    /// The disk full in the middle of a batch, say.
    #[test]
    fn a_batch_that_fails_half_way_is_undone_and_what_comes_after_it_is_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let store = Store::open(&path).unwrap();
        store.append(b"one").unwrap();
        run(store.conn().unwrap().execute("DROP TABLE snapshots", ())).unwrap();
        assert!(
            store
                .append_batch(batch(&["two", "three"]), Some((2, b"all three".to_vec())))
                .is_err()
        );
        store.append_batch(batch(&["two and three"]), None).unwrap();
        store.append_batch(batch(&["four", "five"]), None).unwrap();
        drop(store);
        assert_eq!(in_the_file(&path), batch(&["one", "two and three", "four", "five"]));
    }

    #[test]
    fn a_batch_refused_while_another_writes_is_in_the_file_once_its_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let store = Store::open(&path).unwrap();
        let other = Store::open(&path).unwrap();
        run(async {
            let conn = other.conn().unwrap();
            let write = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).await.unwrap();
            write.execute("INSERT INTO meta VALUES ('a', 'b')", ()).await.unwrap();
            assert!(store.append_batch(batch(&["one", "two"]), None).is_err());
            write.commit().await.unwrap();
        });
        store.append_batch(batch(&["one and two"]), None).unwrap();
        assert_eq!(in_the_file(&path), batch(&["one and two"]));
    }

    #[test]
    fn refusing_a_newer_schema_leaves_its_tables_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        run(async {
            let db = turso::Builder::new_local(&path.to_string_lossy()).build().await.unwrap();
            let conn = db.connect().unwrap();
            conn.execute("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)", ())
                .await
                .unwrap();
            conn.execute("INSERT INTO meta VALUES ('schema', ?1)", ((SCHEMA + 1).to_string(),))
                .await
                .unwrap();
            assert!(matches!(Store::open(&path), Err(StoreError::Schema { found }) if found == SCHEMA + 1));
            let mut rows = conn
                .query("SELECT name FROM sqlite_schema WHERE name = 'updates'", ())
                .await
                .unwrap();
            assert!(rows.next().await.unwrap().is_none());
        });
    }
}
