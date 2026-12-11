//! Old Studio's song store (`Song.session`, a Turso/SQLite file at
//! schema 1) read from its bytes: a pure-Rust reader of the file's pages
//! ([`sqlite`]) and zstd decoder. Ported as is from old Studio's
//! `session_format::read` (`6985ad98f`,
//! `crates/studio-core/session/session-format/src/read.rs`), which gave
//! the same answers as its store's own reads over the same file.

mod sqlite;

use std::collections::HashMap;

pub use sqlite::SqliteError;

/// The branch every project has: the song itself.
pub const MAIN: &str = "main";

/// The part the session primitive's document is kept in (the store's
/// `SESSION`).
pub const SESSION: &str = "session";

/// The `meta` key the song's id is kept under (the store's `ID_KEY`).
pub const ID_KEY: &str = "id";

/// The schema this reader understands (`meta.schema`).
const SCHEMA: i64 = 1;

/// The song's id (`meta.id`) from a project file's bytes — or only its
/// first pages: the meta table is near the start of the file, so a reader
/// scanning many folders need not read whole songs. `None` when the bytes
/// are not a store, hold no id, or stop before the meta table does.
#[must_use]
pub fn song_id(bytes: &[u8]) -> Option<String> {
    let db = sqlite::Db::new(bytes).ok()?;
    db.rows("meta")
        .ok()?
        .into_iter()
        .find(|row| row.get(0).text() == Some(ID_KEY))
        .and_then(|row| row.get(1).text().map(|v| v.trim().to_owned()))
        .filter(|v| !v.is_empty())
}

/// Why a project file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{0}")]
    File(#[from] SqliteError),
    #[error("schema {found} is not one this build reads")]
    Schema { found: i64 },
    #[error("no branch {0}")]
    NoBranch(String),
    #[error("a {0} row is missing a column")]
    Column(&'static str),
    #[error("decompressing: {0}")]
    Compression(String),
    #[error("loro: {0}")]
    Loro(String),
    #[error("no blob {0}")]
    Missing(String),
    #[error("blob {0} is not what its name says")]
    Corrupt(String),
}

type Result<T> = std::result::Result<T, ReadError>;

/// A branch as the file records it: what it forked from, and where.
struct Branch {
    parent: Option<String>,
    /// The parent's frontiers at the fork, encoded.
    base: Option<Vec<u8>>,
}

/// A project file, read whole into memory: its branches, snapshots and
/// history as packed, its blobs packed until asked for.
pub struct ProjectFile {
    branches: HashMap<String, Branch>,
    /// Branch → (the last update the snapshot covers, the snapshot packed).
    snapshots: HashMap<String, (i64, Vec<u8>)>,
    /// (seq, branch, update packed), in seq order.
    updates: Vec<(i64, String, Vec<u8>)>,
    blobs: HashMap<String, Vec<u8>>,
    /// `meta.id`: the song's id.
    id: Option<String>,
    /// (part, branch) → (the last update the snapshot covers, packed).
    part_snapshots: HashMap<(String, String), (i64, Vec<u8>)>,
    /// (seq, part, branch, update packed), in seq order.
    part_updates: Vec<(i64, String, String, Vec<u8>)>,
}

impl ProjectFile {
    /// Read the file in `bytes`.
    ///
    /// # Errors
    /// Not a project file, one of a schema this build does not read, or
    /// malformed.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let db = sqlite::Db::new(bytes)?;
        let meta = db.rows("meta")?;
        let meta_value = |key: &str| {
            meta.iter()
                .find(|row| row.get(0).text() == Some(key))
                .and_then(|row| row.get(1).text().map(str::to_owned))
        };
        let schema = meta_value("schema").and_then(|v| v.parse().ok());
        let id = meta_value(ID_KEY);
        if let Some(found) = schema
            && found != SCHEMA
        {
            return Err(ReadError::Schema { found });
        }
        let branches = db
            .rows("branches")?
            .into_iter()
            .map(|mut row| {
                let name = text(row.take(0)).ok_or(ReadError::Column("branches"))?;
                let parent = text(row.take(1));
                let base = row.take(2).into_bytes();
                Ok((name, Branch { parent, base }))
            })
            .collect::<Result<_>>()?;
        let snapshots = db
            .rows("snapshots")?
            .into_iter()
            .map(|mut row| {
                let branch = text(row.take(0)).ok_or(ReadError::Column("snapshots"))?;
                let upto = row.get(1).int().ok_or(ReadError::Column("snapshots"))?;
                let data = row.take(3).into_bytes().ok_or(ReadError::Column("snapshots"))?;
                Ok((branch, (upto, data)))
            })
            .collect::<Result<_>>()?;
        // `seq` is the rowid: stored as NULL in the record.
        let updates = db
            .rows("updates")?
            .into_iter()
            .map(|mut row| {
                let branch = text(row.take(1)).ok_or(ReadError::Column("updates"))?;
                let data = row.take(4).into_bytes().ok_or(ReadError::Column("updates"))?;
                Ok((row.rowid, branch, data))
            })
            .collect::<Result<_>>()?;
        let blobs = db
            .rows("blobs")?
            .into_iter()
            .map(|mut row| {
                let hash = text(row.take(0)).ok_or(ReadError::Column("blobs"))?;
                let data = row.take(3).into_bytes().ok_or(ReadError::Column("blobs"))?;
                Ok((hash, data))
            })
            .collect::<Result<_>>()?;
        // A file written before parts has no tables for them: no parts.
        let optional = |name: &str| match db.rows(name) {
            Ok(rows) => Ok(rows),
            Err(SqliteError::NoTable(_)) => Ok(Vec::new()),
            Err(e) => Err(ReadError::File(e)),
        };
        let part_snapshots = optional("part_snapshots")?
            .into_iter()
            .map(|mut row| {
                let part = text(row.take(0)).ok_or(ReadError::Column("part_snapshots"))?;
                let branch = text(row.take(1)).ok_or(ReadError::Column("part_snapshots"))?;
                let upto = row.get(2).int().ok_or(ReadError::Column("part_snapshots"))?;
                let data = row.take(4).into_bytes().ok_or(ReadError::Column("part_snapshots"))?;
                Ok(((part, branch), (upto, data)))
            })
            .collect::<Result<_>>()?;
        let part_updates = optional("part_updates")?
            .into_iter()
            .map(|mut row| {
                let part = text(row.take(1)).ok_or(ReadError::Column("part_updates"))?;
                let branch = text(row.take(2)).ok_or(ReadError::Column("part_updates"))?;
                let data = row.take(4).into_bytes().ok_or(ReadError::Column("part_updates"))?;
                Ok((row.rowid, part, branch, data))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            branches,
            snapshots,
            updates,
            blobs,
            id,
            part_snapshots,
            part_updates,
        })
    }

    /// The song's id (`meta.id`), when it has one.
    #[must_use]
    pub fn song_id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// Whether `branch` holds anything of part `part`.
    #[must_use]
    pub fn has_part(&self, part: &str, branch: &str) -> bool {
        self.part_snapshots.contains_key(&(part.to_owned(), branch.to_owned()))
            || self.part_updates.iter().any(|(_, p, b, _)| p == part && b == branch)
    }

    /// Part `part` of `branch` (the session's document is [`SESSION`]):
    /// its snapshot, then every update after it, as
    /// the old store's `load_part` had it. Empty when it holds
    /// none.
    ///
    /// # Errors
    /// Its history would not decompress or import.
    pub fn part(&self, part: &str, branch: &str) -> Result<loro::LoroDoc> {
        let doc = loro::LoroDoc::new();
        let upto = match self.part_snapshots.get(&(part.to_owned(), branch.to_owned())) {
            Some((upto, packed)) => {
                doc.import(&unpack(packed)?).map_err(|e| ReadError::Loro(e.to_string()))?;
                *upto
            }
            None => 0,
        };
        let updates = self
            .part_updates
            .iter()
            .filter(|(seq, p, b, _)| p == part && b == branch && *seq > upto)
            .map(|(_, _, _, packed)| unpack(packed))
            .collect::<Result<Vec<_>>>()?;
        if !updates.is_empty() {
            doc.import_batch(&updates).map_err(|e| ReadError::Loro(e.to_string()))?;
        }
        Ok(doc)
    }

    /// `branch`'s doc: its snapshot if it has one, else its parent forked
    /// where it forked; then every update of its own after that — as
    /// the old store's `load` had it.
    ///
    /// # Errors
    /// No such branch, or its history would not decompress or import.
    pub fn doc(&self, branch: &str) -> Result<loro::LoroDoc> {
        self.doc_at_depth(branch, 0)
    }

    fn doc_at_depth(&self, branch: &str, depth: usize) -> Result<loro::LoroDoc> {
        let found = self.branches.get(branch).ok_or_else(|| ReadError::NoBranch(branch.to_owned()))?;
        let updates_after = |upto: i64| {
            self.updates
                .iter()
                .filter(|(seq, name, _)| name == branch && *seq > upto)
                .map(|(_, _, packed)| unpack(packed))
                .collect::<Result<Vec<_>>>()
        };
        let loro_error = |e: loro::LoroError| ReadError::Loro(e.to_string());
        match (self.snapshots.get(branch), &found.parent, &found.base) {
            // The snapshot, then each update after it on its own. In one
            // batch Loro detaches the doc and checks it out again at the end,
            // working out the whole history's versions to do it: Unbreakable's
            // comped session (a snapshot of 1.47 GB unpacked, then two
            // autosaves of about 100 bytes) took 54 s for the two updates that
            // way and 2 s this way, the same doc.
            (Some((upto, packed)), _, _) => {
                let doc = loro::LoroDoc::new();
                doc.import(&unpack(packed)?).map_err(loro_error)?;
                for update in updates_after(*upto)? {
                    doc.import(&update).map_err(loro_error)?;
                }
                Ok(doc)
            }
            // A branch is never its own ancestor; a file that says so is
            // broken, not a reason to recurse forever.
            (None, Some(parent), Some(base)) if depth < self.branches.len() => {
                let from = self.doc_at_depth(parent, depth + 1)?;
                let at = loro::Frontiers::decode(base).map_err(|e| ReadError::Loro(e.to_string()))?;
                let doc = from.fork_at(&at).map_err(loro_error)?;
                import_all(&doc, &updates_after(0)?)?;
                Ok(doc)
            }
            _ => {
                let doc = loro::LoroDoc::new();
                import_all(&doc, &updates_after(0)?)?;
                Ok(doc)
            }
        }
    }

    /// The blob named `hash`, checked against its name.
    ///
    /// # Errors
    /// It is not here, would not decompress, or is not what its name says.
    pub fn blob(&self, hash: &str) -> Result<Vec<u8>> {
        let packed = self.blobs.get(hash).ok_or_else(|| ReadError::Missing(hash.to_owned()))?;
        let bytes = unpack(packed)?;
        if hash_of(&bytes) != hash {
            return Err(ReadError::Corrupt(hash.to_owned()));
        }
        Ok(bytes)
    }

    /// Every blob's name.
    /// Every branch the file records, by name, sorted.
    #[must_use]
    pub fn branch_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.branches.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// How many steps the file records on `branch` (each update one).
    #[must_use]
    pub fn steps(&self, branch: &str) -> usize {
        self.updates.iter().filter(|(_, on, _)| on == branch).count()
    }

    pub fn blob_names(&self) -> impl Iterator<Item = &str> {
        self.blobs.keys().map(String::as_str)
    }
}

fn text(value: sqlite::Value) -> Option<String> {
    match value {
        sqlite::Value::Text(text) => Some(text),
        _ => None,
    }
}

/// A blob's name: its SHA-256, lowercase hex — the store's.
fn hash_of(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Bytes the store packed with zstd, unpacked.
fn unpack(packed: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read as _;
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(packed).map_err(|e| ReadError::Compression(e.to_string()))?;
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).map_err(|e| ReadError::Compression(e.to_string()))?;
    Ok(out)
}

/// Every update into `doc` at once, as the store does: one import works
/// the state out once.
fn import_all(doc: &loro::LoroDoc, updates: &[Vec<u8>]) -> Result<()> {
    if !updates.is_empty() {
        doc.import_batch(updates).map_err(|e| ReadError::Loro(e.to_string()))?;
    }
    Ok(())
}
