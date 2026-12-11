//! Where an old session is, and what it holds: [`find`] tells an old
//! Studio song folder (or a file or directory in one) by what its files
//! start with, and [`read`] reads it whole into memory. Nothing here
//! writes: every file is opened to be read, and only read.
//!
//! The layouts, newest first (old Studio at `6985ad98f`):
//!
//! - **one file**: `<Title>.session`, the song store (SQLite, `meta.schema`
//!   1): its `main` branch the engine's project ([`crate::doc`]), its
//!   `session` part the session document (`song-file/src/lib.rs`,
//!   `session-format/src/read.rs:94`);
//! - **the pair**: the store without the part, beside
//!   `<Title>.fts-session`, the session document in a document file
//!   (`ARCHDOC`, [`crate::archdoc`]; `session/src/file/mod.rs`);
//! - **the pair before it**: the `.fts-session` a bare Loro snapshot
//!   (`SessionFile::open_or_import`, `session/src/file/mod.rs:348`);
//! - **the Styx folder**: `<Title>.session/` (or `.daw/`), a manifest and
//!   `objects/`, one of them the REAPER project it was made from
//!   (`engine-runtime/src/folder.rs:183`). Old Studio renamed one to
//!   `.legacy` on its first save into a store (`project_file.rs:602`):
//!   one so renamed is not read.
//!
//! The rewrite's own session folder (`.session-history` and a text
//! `.session`) is none of these: its `.session` is text, not SQLite.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{archdoc, doc, model::SessionModel, store};

/// What a SQLite file starts with: the song store.
pub const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Which of old Studio's layouts a song folder is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// `<Title>.session`, the store with the session in it.
    OneFile,
    /// The store beside `<Title>.fts-session`, a document file.
    Pair,
    /// The store beside `<Title>.fts-session`, a bare Loro snapshot.
    PairSnapshot,
    /// `<Title>.session/`: a manifest, its objects and the REAPER project.
    Styx,
}

impl Format {
    /// As the open report and the actions name it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Format::OneFile => "one_file",
            Format::Pair => "pair",
            Format::PairSnapshot => "pair_snapshot",
            Format::Styx => "styx",
        }
    }
}

/// An old session, found: its song folder and the files it is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub format: Format,
    /// The song folder: what media paths are relative to.
    pub song: PathBuf,
    /// The store (`<Title>.session`, SQLite), for every format but Styx.
    pub store: Option<PathBuf>,
    /// The session's own file (`<Title>.fts-session`), for the pairs.
    pub session: Option<PathBuf>,
    /// The Styx directory.
    pub styx: Option<PathBuf>,
}

impl Found {
    /// The song's title: the store's (or the Styx folder's) name.
    #[must_use]
    pub fn title(&self) -> String {
        let named = self.store.as_ref().or(self.styx.as_ref());
        named
            .and_then(|path| path.file_stem())
            .or_else(|| self.song.file_name())
            .map_or_else(|| "Song".to_owned(), |name| name.to_string_lossy().into_owned())
    }
}

/// The old session at `path` (a song folder, or a file or directory in
/// one), or `None` when it isn't one. Reads at most each candidate's first
/// bytes.
#[must_use]
pub fn find(path: &Path) -> Option<Found> {
    if path.is_dir() {
        if is_styx(path) {
            return Some(Found {
                format: Format::Styx,
                song: path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf),
                store: None,
                session: None,
                styx: Some(path.to_path_buf()),
            });
        }
        return in_folder(path);
    }
    let extension = path.extension()?.to_str()?;
    let fits = match extension {
        "session" => starts_with(path, SQLITE_MAGIC),
        "fts-session" => true,
        _ => false,
    };
    if !fits {
        return None;
    }
    in_folder(path.parent()?)
}

/// A song folder's old session: its store, the session file beside it, or
/// a Styx directory in it.
fn in_folder(folder: &Path) -> Option<Found> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    let title = folder.file_name().map(|name| name.to_string_lossy().into_owned());
    // The store named as its folder first, as old Studio named it.
    let named = |path: &&&PathBuf| {
        title
            .as_deref()
            .is_some_and(|title| path.file_stem().is_some_and(|stem| stem == title))
    };
    let stores: Vec<&PathBuf> = entries
        .iter()
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == "session") && starts_with(path, SQLITE_MAGIC))
        .collect();
    let store = stores
        .iter()
        .find(|path| named(path))
        .or(stores.first())
        .map(|path| (*path).clone());
    let sessions: Vec<&PathBuf> = entries
        .iter()
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == "fts-session"))
        .collect();
    let session = sessions
        .iter()
        .find(|path| named(path))
        .or(sessions.first())
        .map(|path| (*path).clone());
    if let Some(store) = store {
        let format = match &session {
            Some(session) if starts_with(session, archdoc::MAGIC) => Format::Pair,
            Some(_) => Format::PairSnapshot,
            None => Format::OneFile,
        };
        return Some(Found {
            format,
            song: folder.to_path_buf(),
            store: Some(store),
            session,
            styx: None,
        });
    }
    let styx = entries.iter().find(|path| is_styx(path))?;
    Some(Found {
        format: Format::Styx,
        song: folder.to_path_buf(),
        store: None,
        session: None,
        styx: Some(styx.clone()),
    })
}

/// A Styx directory: named `.session` or `.daw`, with a manifest and `objects/`.
fn is_styx(path: &Path) -> bool {
    path.is_dir() && path.extension().is_some_and(|e| e == "session" || e == "daw") && path.join(OBJECTS).is_dir() && manifest(path).is_ok()
}

const OBJECTS: &str = "objects";

/// The Styx directory's one manifest: its one `*.session` file, else its
/// one `*.daw` (`session-format/src/project.rs:408`, `choose_manifest`).
fn manifest(dir: &Path) -> Result<PathBuf, ReadError> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|why| ReadError::io(dir, &why))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    names.sort();
    for extension in ["session", "daw"] {
        let found: Vec<&PathBuf> = names
            .iter()
            .filter(|path| path.extension().is_some_and(|e| e == extension))
            .collect();
        match found.as_slice() {
            [one] => return Ok((*one).clone()),
            [] => {}
            many => {
                return Err(ReadError::Styx(format!(
                    "{} manifests in {}; a Styx folder holds one",
                    many.len(),
                    dir.display()
                )));
            }
        }
    }
    Err(ReadError::Styx(format!("no manifest in {}", dir.display())))
}

fn starts_with(path: &Path, magic: &[u8]) -> bool {
    use std::io::Read as _;
    let mut head = vec![0; magic.len()];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok() && head == magic
}

/// Reading an old session failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("reading {path}: {why}")]
    Io { path: String, why: String },
    #[error("the song store: {0}")]
    Store(String),
    #[error("the session's document file: {0}")]
    Document(String),
    #[error("the Styx folder: {0}")]
    Styx(String),
    #[error("the store holds no project (no `main` branch)")]
    NoProject,
}

impl ReadError {
    fn io(path: &Path, why: &std::io::Error) -> ReadError {
        ReadError::Io {
            path: path.display().to_string(),
            why: why.to_string(),
        }
    }
}

/// An old session, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub found: Found,
    pub source: Source,
}

/// What an old session holds, by kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// The engine's project as old Studio's model, and what else the store
    /// and the session document hold.
    Model(Box<ModelSource>),
    /// A Styx folder: the REAPER project it was made from.
    Rpp(RppSource),
}

/// The store's project and what surrounds it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSource {
    pub model: SessionModel,
    /// The project document's `meta.schema` (1 to [`doc::SCHEMA`]; none
    /// before the stamp).
    pub schema: Option<i64>,
    /// The blobs the model names (effect states), by name.
    pub blobs: BTreeMap<String, Vec<u8>>,
    /// Effect states the model names and the store doesn't hold.
    pub missing_blobs: Vec<String>,
    /// The store's branches other than `main`, and the session file's.
    pub branches: Vec<String>,
    /// How many steps `main` records: its undo history.
    pub steps: usize,
    /// What the session document holds beyond the project (none when
    /// there is no session document).
    pub session: Option<SessionDocument>,
}

/// The session document (`fts.session`): what in it the project doesn't
/// already hold. Its tempo, markers and regions were seeded from the
/// project (`song-file/src/convert.rs:459`) and are the project's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionDocument {
    /// Its timeline lanes.
    pub lanes: usize,
    /// The items on them.
    pub items: usize,
    /// Its ruler lanes.
    pub rulers: usize,
    /// Each extension's id (`ext:<id>`: the chart, the cues…).
    pub extensions: Vec<String>,
}

/// A Styx folder's REAPER project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RppSource {
    /// The project text it was made from, as kept in its objects.
    pub text: String,
    /// What it was called.
    pub name: String,
    /// The folder was edited after it was made (`provenance.edited`): old
    /// Studio patched the project with the manifest's changes.
    pub edited: bool,
}

/// Read the old session `found` points at, every file read only.
///
/// # Errors
/// A file can't be read, or isn't what it says.
pub fn read(found: &Found) -> Result<Read, ReadError> {
    let source = match found.format {
        Format::Styx => Source::Rpp(styx(found.styx.as_deref().unwrap_or(&found.song))?),
        Format::OneFile | Format::Pair | Format::PairSnapshot => Source::Model(Box::new(model(found)?)),
    };
    Ok(Read {
        found: found.clone(),
        source,
    })
}

fn bytes(path: &Path) -> Result<Vec<u8>, ReadError> {
    std::fs::read(path).map_err(|why| ReadError::io(path, &why))
}

fn model(found: &Found) -> Result<ModelSource, ReadError> {
    let store_path = found.store.as_deref().ok_or(ReadError::NoProject)?;
    let file = store::ProjectFile::read(&bytes(store_path)?).map_err(|why| ReadError::Store(why.to_string()))?;
    if !file.branch_names().contains(&store::MAIN) {
        return Err(ReadError::NoProject);
    }
    let project = file.doc(store::MAIN).map_err(|why| ReadError::Store(why.to_string()))?;
    let schema = project
        .get_map("meta")
        .get("schema")
        .and_then(|value| value.into_value().ok())
        .and_then(|value| value.into_i64().ok());
    let model = doc::SessionDoc::from_loro(project).read();
    let mut blobs = BTreeMap::new();
    let mut missing_blobs = Vec::new();
    let named = model
        .tracks
        .iter()
        .flat_map(|track| track.fx.iter().chain(&track.input_fx))
        .chain(&model.project.master.fx)
        .chain(&model.project.monitoring_fx)
        .filter_map(|fx| fx.state.clone());
    for name in named {
        match file.blob(&name) {
            Ok(blob) => {
                blobs.insert(name, blob);
            }
            Err(_) => missing_blobs.push(name),
        }
    }
    missing_blobs.sort();
    missing_blobs.dedup();
    let mut branches: Vec<String> = file
        .branch_names()
        .into_iter()
        .filter(|name| *name != store::MAIN)
        .map(str::to_owned)
        .collect();
    let session_doc = match (found.format, &found.session) {
        (Format::OneFile, _) if file.has_part(store::SESSION, store::MAIN) => Some(
            file.part(store::SESSION, store::MAIN)
                .map_err(|why| ReadError::Store(why.to_string()))?,
        ),
        (Format::Pair, Some(path)) => {
            let read = archdoc::read(&bytes(path)?, store::MAIN).map_err(|why| ReadError::Document(why.to_string()))?;
            branches.extend(
                read.branches
                    .into_iter()
                    .filter(|name| name != store::MAIN)
                    .map(|name| format!("{name} (session file)")),
            );
            Some(read.doc)
        }
        (Format::PairSnapshot, Some(path)) => {
            let doc = loro::LoroDoc::new();
            doc.import(&bytes(path)?).map_err(|why| ReadError::Document(why.to_string()))?;
            Some(doc)
        }
        _ => None,
    };
    Ok(ModelSource {
        steps: file.steps(store::MAIN),
        model,
        schema,
        blobs,
        missing_blobs,
        branches,
        session: session_doc.as_ref().map(session_document),
    })
}

/// What a session document holds beyond the project.
fn session_document(doc: &loro::LoroDoc) -> SessionDocument {
    let count = |name: &str| doc.get_map(name).len();
    let mut extensions: Vec<String> = doc.get_map("extensions").keys().map(|key| key.to_string()).collect();
    extensions.sort();
    SessionDocument {
        lanes: count("lanes"),
        items: count("items"),
        rulers: count("rulers"),
        extensions,
    }
}

/// A Styx folder's source project: `provenance { format @Rpp, source
/// sha256-…, original_name …, edited … }` in its manifest, the source an
/// object of that name.
fn styx(dir: &Path) -> Result<RppSource, ReadError> {
    let manifest_path = manifest(dir)?;
    let text = std::fs::read_to_string(&manifest_path).map_err(|why| ReadError::io(&manifest_path, &why))?;
    let provenance = provenance(&text).ok_or_else(|| ReadError::Styx(format!("{} has no REAPER provenance", manifest_path.display())))?;
    if provenance.format != "@Rpp" {
        return Err(ReadError::Styx(format!(
            "its provenance is {}, not a REAPER project",
            provenance.format
        )));
    }
    let object = dir.join(OBJECTS).join(&provenance.source);
    let source = bytes(&object)?;
    let digest = sha256_name(&source);
    if digest != provenance.source {
        return Err(ReadError::Styx(format!("{} isn't what its name says ({digest})", object.display())));
    }
    Ok(RppSource {
        text: String::from_utf8_lossy(&source).into_owned(),
        name: provenance.name,
        edited: provenance.edited,
    })
}

struct Provenance {
    format: String,
    source: String,
    name: String,
    edited: bool,
}

/// The manifest's `provenance` block, read line by line as old Studio's
/// writer leaves it (`session-format/src/project.rs`).
fn provenance(manifest: &str) -> Option<Provenance> {
    let mut lines = manifest.lines().skip_while(|line| line.trim() != "provenance {").skip(1);
    let mut fields = BTreeMap::new();
    for line in lines.by_ref() {
        let line = line.trim();
        if line == "}" {
            break;
        }
        if let Some((key, value)) = line.split_once(char::is_whitespace) {
            fields.insert(key.to_owned(), value.trim().trim_matches('"').to_owned());
        }
    }
    Some(Provenance {
        format: fields.remove("format")?,
        source: fields.remove("source")?,
        name: fields.remove("original_name").unwrap_or_default(),
        edited: fields.get("edited").is_some_and(|edited| edited == "true"),
    })
}

/// An object's name: `sha256-<hex>` of its bytes.
fn sha256_name(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    let mut name = String::from("sha256-");
    for byte in digest {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}
