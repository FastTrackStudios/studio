//! Old Studio's document file (`ARCHDOC`): the `.fts-session` of the old
//! pair, the session primitive's document beside the engine's store.
//! Ported as is from old Studio's `session::file::{format, index}`
//! (`6985ad98f`, `crates/studio-core/session/session/src/file/`), which
//! were themselves Architect's `crdt::file` byte for byte.

#[allow(dead_code, reason = "ported whole from old Studio; only its reading half is used here")]
mod format;
#[allow(dead_code, reason = "ported whole from old Studio; only its reading half is used here")]
mod index;

/// What went wrong with a document file's bytes.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("not a document file: {0}")]
    NotADocument(String),
    #[error("loro: {0}")]
    Loro(String),
    #[error("no branch {0}")]
    NoBranch(String),
}

/// What an ARCHDOC file starts with.
pub const MAGIC: &[u8; 8] = b"ARCHDOC\0";

/// An ARCHDOC file, read: the document on the branch asked for, its
/// `meta` values (`kind`, `schema`, `id`, `name`) and every branch it has.
pub struct Read {
    pub doc: loro::LoroDoc,
    pub meta: Vec<(String, String)>,
    pub branches: Vec<String>,
}

/// The document an ARCHDOC file holds, as of its last step on `branch`.
///
/// # Errors
/// Not a document file, or its branch won't build.
pub fn read(bytes: &[u8], branch: &str) -> Result<Read, FileError> {
    let parsed = format::parse(bytes)?;
    let index = index::Index::from_records(parsed.records);
    let meta = ["kind", "schema", "id", "name"]
        .iter()
        .filter_map(|key| index.meta(key).map(|value| ((*key).to_owned(), value.to_owned())))
        .collect();
    let mut branches = index.branches();
    branches.sort();
    Ok(Read {
        doc: index.materialize(branch)?,
        meta,
        branches,
    })
}
