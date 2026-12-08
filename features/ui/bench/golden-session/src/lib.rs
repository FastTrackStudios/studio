//! The golden session: Unbreakable, by Crescendum (the owner's band), as
//! old Studio last saved it (`unbreakable.comped.session`), opened by the
//! rewrite's own importer and kept here as session text, with the peaks of
//! what its active takes play. Every picture, clip and bench is made from it.
//!
//! The audio is not here (`fixture/README.md`): the session opens and draws
//! without it (waveforms from the committed peaks), and plays on a machine
//! that has it, from the folder [`MEDIA_ENV`] names.
//!
//! `just golden` rebuilds the fixture from the source (`examples/build.rs`);
//! the same source gives the same files, byte for byte.

#[cfg(test)]
extern crate self as golden_session;

use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
    sync::{Arc, OnceLock},
};

use audio_item::AudioItem;
use media::{MediaPeaks, PeakLevel};
use project::{ProjectState, lanes::Owner};

/// Where the fixture's files are: the session text and its peaks.
pub fn fixture_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixture")
}

/// Where the orchestra session is: the golden session's Orchestra folder
/// with its three scores, as a small session of its own (`orchestra/README.md`).
pub fn orchestra_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("orchestra")
}

/// The orchestra session's text, in [`orchestra_folder`].
pub const ORCHESTRA_FILE: &str = "orchestra.session";

/// The orchestra project, read once and shared.
///
/// # Panics
/// The committed orchestra session doesn't read: a broken tree.
pub fn orchestra() -> Arc<ProjectState> {
    static ORCHESTRA: OnceLock<Arc<ProjectState>> = OnceLock::new();
    ORCHESTRA
        .get_or_init(|| {
            let path = orchestra_folder().join(ORCHESTRA_FILE);
            let text = std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
            Arc::new(session_text::from_text(&text).unwrap_or_else(|why| panic!("the orchestra session: {why}")))
        })
        .clone()
}

/// The session text. Kept as text, not compressed: git stores it
/// compressed (about 1.4 MB), a rebuild that changes a few lines is a
/// small delta, and the change reads in a diff.
pub const SESSION_FILE: &str = "unbreakable.session";

/// The folder of peak files, by media id (`Media/Kick.wav` →
/// `Peaks/Media/Kick.wav.reapeaks`; a sibling song's `../set in stone/Media/…`
/// → `Peaks/set in stone/Media/….reapeaks`).
pub const PEAKS_FOLDER: &str = "Peaks";

/// The environment variable naming the folder the media ids are relative
/// to (the song's folder: `Media/` and its sibling `../set in stone/` beside it).
pub const MEDIA_ENV: &str = "GOLDEN_MEDIA";

/// The environment variable naming the source session `just golden` reads.
pub const SOURCE_ENV: &str = "GOLDEN_SOURCE";

/// Why the golden fixture didn't load.
#[derive(Debug, thiserror::Error)]
pub enum GoldenError {
    #[error("{path}: {why}")]
    Read { path: String, why: String },
    #[error("the golden session text doesn't read: {0}")]
    Text(String),
}

/// The golden project, read once (about 0.7 s) and shared.
///
/// # Panics
/// The committed fixture doesn't read: a broken tree, which every test
/// built on it should report as loudly as it can.
pub fn project() -> Arc<ProjectState> {
    static PROJECT: OnceLock<Arc<ProjectState>> = OnceLock::new();
    PROJECT
        .get_or_init(|| Arc::new(read_project(&fixture_folder()).unwrap_or_else(|why| panic!("the golden fixture: {why}"))))
        .clone()
}

/// The project in the fixture folder `folder`.
///
/// # Errors
/// Its session file isn't there or doesn't read.
pub fn read_project(folder: &Path) -> Result<ProjectState, GoldenError> {
    let text = session_text_in(folder)?;
    session_text::from_text(&text).map_err(|why| GoldenError::Text(why.to_string()))
}

/// The session text in the fixture folder `folder`.
///
/// # Errors
/// Its session file isn't there.
pub fn session_text_in(folder: &Path) -> Result<String, GoldenError> {
    let path = folder.join(SESSION_FILE);
    std::fs::read_to_string(&path).map_err(|why| GoldenError::Read {
        path: path.display().to_string(),
        why: why.to_string(),
    })
}

/// Where media id `id`'s peaks are kept in a fixture folder: the id with
/// its leading `..` dropped, under [`PEAKS_FOLDER`], `.reapeaks` added.
pub fn peaks_path(folder: &Path, id: &str) -> PathBuf {
    let kept: PathBuf = Path::new(id)
        .components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .collect();
    let mut name = kept.into_os_string();
    name.push(".reapeaks");
    folder.join(PEAKS_FOLDER).join(name)
}

/// Media id `id`'s peaks, from the committed fixture: its middle and coarse
/// levels (20 and 1 a second), or none for a file no active take plays.
pub fn peaks(id: &str) -> Option<Arc<MediaPeaks>> {
    peaks_in(&fixture_folder(), id)
}

/// [`peaks`] from the fixture folder `folder`.
pub fn peaks_in(folder: &Path, id: &str) -> Option<Arc<MediaPeaks>> {
    let file = rpp::reapeaks::ReaPeaks::read(peaks_path(folder, id)).ok()?;
    Some(Arc::new(media_peaks(&file)))
}

/// A `.reapeaks` file's levels as the media contract holds them: −1 to 1,
/// at the file's own rate (as `peak-store`'s `peaks_of`, which a library
/// can't reach).
pub fn media_peaks(file: &rpp::reapeaks::ReaPeaks) -> MediaPeaks {
    let channels = file.channels.max(1);
    MediaPeaks {
        rate: file.samplerate,
        levels: file
            .levels
            .iter()
            .map(|level| PeakLevel {
                samples_per_peak: level.samples_per_peak,
                channels: u16::try_from(channels).unwrap_or(u16::MAX),
                pairs: (0..level.count)
                    .flat_map(|peak| (0..channels).map(move |channel| level.pair(channels, channel, peak)))
                    .collect(),
            })
            .collect(),
    }
}

/// The media file id `id` names on a machine that has the audio: under
/// [`MEDIA_ENV`]'s folder, when it is set and the file is there.
pub fn media_file(id: &str) -> Option<PathBuf> {
    let root = std::env::var_os(MEDIA_ENV)?;
    let file = Path::new(&root).join(id);
    file.is_file().then_some(file)
}

/// The media files `project`'s active takes play: each audio item's playing
/// take, and on a track with comps only an item on a lane a comp area
/// chooses. Muted items, the other takes and lanes no comp chooses are left
/// out: they draw with no waveform.
pub fn played_media(project: &ProjectState) -> BTreeSet<String> {
    let mut played = BTreeSet::new();
    for item in project.items.all() {
        if item.kind != audio_item::KIND || item.muted {
            continue;
        }
        let Some(audio) = AudioItem::from_data(&item.data) else { continue };
        let (start, end) = (item.position, item.position + item.length);
        let plays = match (item.lane, project.compings.get(Owner::Track(item.track))) {
            (Some(lane), Some(comping)) => comping
                .segments()
                .iter()
                .any(|segment| segment.lane == lane && segment.start < end && segment.end > start),
            _ => true,
        };
        if plays {
            played.insert(audio.source.0);
        }
    }
    played
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod score_tests;
