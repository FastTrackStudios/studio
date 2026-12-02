//! Building the golden fixture from its source: shared by `just golden`
//! (`examples/build.rs`, which writes it) and the test that the committed
//! fixture is what the importer makes today (`src/tests.rs`). Not part of
//! the library: it needs the old-session importer, a dev-dependency.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use project::ProjectState;
use rpp::{reapeaks::ReaPeaks, sessionpeaks};

/// Where the owner's machines keep the source (read only, never written).
pub const DEFAULT_SOURCE: &str = "/run/media/AudioHaven/Project/Crescendum-Rockstars-SESSIONS-2026-10-08/Crescendum/unbreakable/unbreakable.comped.session";

/// The source session: [`golden_session::SOURCE_ENV`], else [`DEFAULT_SOURCE`].
pub fn source() -> PathBuf {
    std::env::var_os(golden_session::SOURCE_ENV).map_or_else(|| PathBuf::from(DEFAULT_SOURCE), PathBuf::from)
}

/// The fixture as the importer makes it.
pub struct Built {
    /// The session text, uncompressed.
    pub text: String,
    /// Each played media file's peak file, by media id: its middle and coarse levels.
    pub peaks: BTreeMap<String, Vec<u8>>,
    /// The project, for a report.
    pub project: ProjectState,
    /// What the importer couldn't carry, counted by kind.
    pub not_carried: BTreeMap<String, usize>,
}

/// Build the fixture from the old session at `source`, working in `scratch`.
///
/// The source is copied into `scratch` and opened there (old Studio's file
/// is a database, and opening one can write beside it); its media folder
/// is only read: each played file's own peak cache (REAPER's, or old
/// Studio's), which must be current.
///
/// # Errors
/// The source isn't there, doesn't open, or a played file has no current peaks.
pub fn rebuild(source: &Path, scratch: &Path) -> Result<Built, String> {
    let song = source.parent().ok_or("the source has no folder")?;
    let name = source.file_name().ok_or("the source has no name")?;
    let copy_folder = scratch.join(song.file_name().unwrap_or(name));
    std::fs::create_dir_all(&copy_folder).map_err(|why| format!("{}: {why}", copy_folder.display()))?;
    let copy = copy_folder.join(name);
    std::fs::copy(source, &copy).map_err(|why| format!("copying {}: {why}", source.display()))?;
    // Its write-ahead log, when it has one with something in it.
    for suffix in ["-wal", "-shm"] {
        let mut beside = source.as_os_str().to_owned();
        beside.push(suffix);
        let beside = PathBuf::from(beside);
        if std::fs::metadata(&beside).is_ok_and(|meta| meta.len() > 0) {
            let mut to = copy.as_os_str().to_owned();
            to.push(suffix);
            std::fs::copy(&beside, PathBuf::from(to)).map_err(|why| format!("copying {}: {why}", beside.display()))?;
        }
    }
    // Media ids come out relative to the copy's folder, which stands where
    // the song's does: `Media/…`, and `../set in stone/Media/…` for the
    // drums, tracked in the sibling song's folder.
    let opened = old_session::open(&copy, &copy_folder).map_err(|why| format!("opening {}: {why}", copy.display()))?;
    let project = ProjectState::default().apply_all(&opened.actions).map_err(|why| format!("building the project: {why}"))?;
    let mut not_carried = BTreeMap::new();
    for entry in &opened.not_carried {
        let what = serde_json_kind(&entry.what);
        *not_carried.entry(what).or_insert(0) += 1;
    }
    let text = session_text::to_text(&project);
    let mut peaks = BTreeMap::new();
    let mut stale = Vec::new();
    for id in golden_session::played_media(&project) {
        let file = song.join(&id);
        match sessionpeaks::read_any(&file).filter(|(_, cache)| sessionpeaks::is_current(cache, &file)) {
            Some((_, cache)) => {
                peaks.insert(id, coarse(&cache).to_bytes());
            }
            None => stale.push(file.display().to_string()),
        }
    }
    if !stale.is_empty() {
        return Err(format!("{} played files have no current peaks (open the song in REAPER or old Studio once to build them):\n  {}", stale.len(), stale.join("\n  ")));
    }
    Ok(Built { text, peaks, project, not_carried })
}

/// `cache` with only its middle and coarse levels (20 and 1 a second): the
/// fine one (300 a second) is fifteen times the rest and only a close zoom
/// draws from it. REAPER also writes sections after the ladder whose
/// divisor is negative (read as about 4.29e9 samples a peak): not mip
/// levels the arrangement draws, and most of a file's bytes; left out.
pub fn coarse(cache: &ReaPeaks) -> ReaPeaks {
    let fine = rpp::reapeaks::fine_spp(cache.samplerate) as u32;
    let ladder = [fine * 15, fine * 300];
    ReaPeaks {
        levels: cache.levels.iter().filter(|level| ladder.contains(&level.samples_per_peak)).cloned().collect(),
        ..cache.clone()
    }
}

/// The kind of a not-carried entry: its variant's name.
fn serde_json_kind(what: &old_session::What) -> String {
    format!("{what:?}").split([' ', '(', '{']).next().unwrap_or_default().to_owned()
}
