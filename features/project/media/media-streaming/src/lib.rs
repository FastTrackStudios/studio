//! Media streaming: songs whose recordings come from elsewhere (a library,
//! a share link, another engine), how far along each is, what this device
//! hears them from, and making a song ready to be shared. The old engine's
//! `SESSION_STREAMS`, `SESSION_STREAM_QUALITY`, `SESSION_MULTITRACKS` and
//! `SESSION_PREPARE` (`engine-runtime/src/client/stream_quality.rs`,
//! `engine-core/src/studio_engine/set.rs` at `6985ad98f`).
//!
//! - [`SongStream`]: one streamed song, its recordings (each a proxy's
//!   bytes and how many have arrived), the least arrived first, and its
//!   [`StreamState`] by [`StreamState::of`].
//! - [`StreamQuality`]: proxies only (the default) or full resolution. A
//!   setting of this device, kept for every set: not the project's, not synced.
//! - [`Hearing`]: whether streamed songs are heard by their stems or still
//!   by a stereo reference.
//! - [`Prepare`] and [`Prepared`]: a song folded whole, its Ogg proxies
//!   ([`proxy_path`]) and peaks made, and its reference mix when asked.
//! - [`StreamingAction`] and the [`Streaming`] service.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What streamed songs are heard from on this device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StreamQuality {
    /// The compressed proxies only; an original is never fetched.
    #[default]
    Proxies,
    /// The proxies first; once every song's proxies are here, the original
    /// recordings, one at a time behind everything else, each take moving
    /// to its original the next time its song is stopped.
    Full,
}

/// How much of one recording a streamed song has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Arrival {
    /// The proxy, as the song names it (`Media/Proxies/Kick.ogg`).
    pub path: String,
    pub bytes: u64,
    pub arrived: u64,
}

impl Arrival {
    pub fn complete(&self) -> bool {
        self.arrived >= self.bytes
    }

    /// Arrived over bytes, as a fraction compared without dividing.
    fn less_arrived(&self, other: &Arrival) -> core::cmp::Ordering {
        (u128::from(self.arrived) * u128::from(other.bytes.max(1))).cmp(&(u128::from(other.arrived) * u128::from(self.bytes.max(1))))
    }
}

/// How far along a streamed song is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    /// Every recording it plays is here, kept on disk.
    Local,
    /// Some of it is.
    Arriving,
    /// Nothing yet.
    Streaming,
}

impl StreamState {
    /// Local when every recording is complete (a song of none is too),
    /// arriving when any byte has come, else streaming.
    pub fn of(recordings: &[Arrival]) -> StreamState {
        if recordings.iter().all(Arrival::complete) {
            StreamState::Local
        } else if recordings.iter().any(|recording| recording.arrived > 0) {
            StreamState::Arriving
        } else {
            StreamState::Streaming
        }
    }
}

/// Whether a song can play from its playhead.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Readiness {
    pub playhead: f64,
    /// Seconds from the playhead every playing recording has.
    pub buffered: f64,
    pub ready: bool,
    /// Recordings missing something soon after the playhead.
    pub waiting_on: u32,
}

/// One song streamed in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SongStream {
    /// The song as opened here.
    pub song: String,
    /// Where its files are mirrored.
    pub folder: String,
    pub state: StreamState,
    /// Heard by its reference now: its stems are coming in behind it.
    pub by_reference: bool,
    /// The originals it can move to at full resolution, and how many are here.
    pub originals: u32,
    pub originals_here: u32,
    /// Takes moved to their originals.
    pub on_originals: u32,
    #[serde(default)]
    pub readiness: Option<Readiness>,
    /// The least arrived first.
    pub recordings: Vec<Arrival>,
}

impl SongStream {
    /// `song` in `folder` with `recordings`: its state worked out and its
    /// recordings put least arrived first (then by path).
    pub fn new(song: impl Into<String>, folder: impl Into<String>, mut recordings: Vec<Arrival>) -> SongStream {
        recordings.sort_by(|a, b| a.less_arrived(b).then_with(|| a.path.cmp(&b.path)));
        SongStream {
            song: song.into(),
            folder: folder.into(),
            state: StreamState::of(&recordings),
            by_reference: false,
            originals: 0,
            originals_here: 0,
            on_originals: 0,
            readiness: None,
            recordings,
        }
    }

    pub fn files(&self) -> usize {
        self.recordings.len()
    }

    pub fn complete(&self) -> usize {
        self.recordings.iter().filter(|recording| recording.complete()).count()
    }

    pub fn bytes(&self) -> u64 {
        self.recordings.iter().map(|recording| recording.bytes).sum()
    }

    pub fn arrived(&self) -> u64 {
        self.recordings.iter().map(|recording| recording.arrived).sum()
    }

    /// Only its `top` least arrived recordings listed (all for none).
    pub fn top(mut self, top: Option<u32>) -> SongStream {
        if let Some(top) = top {
            self.recordings.truncate(top as usize);
        }
        self
    }
}

/// How streamed songs are heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hearing {
    /// By their stems, once asked for.
    pub stems: bool,
    /// Some song is still heard by its stereo reference.
    pub referenced: bool,
}

/// SESSION_PREPARE: make songs ready to be shared and downloaded, in place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Prepare {
    /// A song folder, a `.session` or `.RPP`, or a folder of song folders.
    pub path: String,
    /// Render its reference mix too.
    #[serde(default)]
    pub reference: bool,
}

/// One song prepared. Each step keeps what's already there and current.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Prepared {
    pub title: String,
    pub folder: String,
    pub proxies_made: u32,
    pub proxies_current: u32,
    /// Peaks files written beside the media now, and those there already.
    pub peaks_made: u32,
    pub peaks_current: u32,
    /// The reference mix's file, when one was asked for.
    #[serde(default)]
    pub reference: Option<String>,
    /// What failed, each with why.
    #[serde(default)]
    pub failed: Vec<String>,
}

/// The folder proxies go in, beside the media.
pub const PROXIES_FOLDER: &str = "Proxies";

/// Where `media`'s proxy goes: `Media/Kick.wav` → `Media/Proxies/Kick.ogg`
/// (the extension dropped, as the old engine wrote it). None for a path
/// with no file name or one already a proxy.
pub fn proxy_path(media: &str) -> Option<String> {
    let (folder, name) = match media.rfind('/') {
        Some(at) => (&media[..at], &media[at + 1..]),
        None => ("", media),
    };
    let stem = name.rfind('.').map_or(name, |dot| &name[..dot]);
    if stem.is_empty() || folder.rsplit('/').next() == Some(PROXIES_FOLDER) {
        return None;
    }
    let mut path = String::new();
    if !folder.is_empty() {
        path.push_str(folder);
        path.push('/');
    }
    path.push_str(PROXIES_FOLDER);
    path.push('/');
    path.push_str(stem);
    path.push_str(".ogg");
    Some(path)
}

/// Everything anyone can ask of streaming. As JSON
/// `{"action": "set_stream_quality", "quality": "full"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StreamingAction {
    /// SESSION_STREAMS: every streamed song (or `song` alone), each with
    /// its `top` least arrived recordings (all when none).
    ReadStreams {
        #[serde(default)]
        song: Option<String>,
        #[serde(default)]
        top: Option<u32>,
    },
    /// SESSION_STREAM_QUALITY with nothing given.
    ReadStreamQuality,
    /// SESSION_STREAM_QUALITY.
    SetStreamQuality { quality: StreamQuality },
    /// SESSION_MULTITRACKS: hear every streamed song by its stems.
    LoadMultitracks,
    /// SESSION_PREPARE.
    PrepareForSharing(Prepare),
}

/// Why streaming refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum StreamingError {
    #[error("say which song or folder to prepare")]
    NoPath,
    #[error("{path} isn't a song, a song folder or a folder of them")]
    NotASong { path: String },
    #[error("it failed: {why}")]
    Failed { why: String },
}

/// Prepare refuses an empty path before touching anything.
pub fn check_prepare(prepare: &Prepare) -> Result<(), StreamingError> {
    if prepare.path.trim().is_empty() {
        Err(StreamingError::NoPath)
    } else {
        Ok(())
    }
}

/// Streaming, on this device.
#[architect::service(fake)]
pub trait Streaming {
    /// Every streamed song, or `song` alone (none if it isn't streamed),
    /// each with its `top` least arrived recordings.
    fn streams(&self, song: Option<String>, top: Option<u32>) -> Vec<SongStream>;

    fn quality(&self) -> StreamQuality;

    /// Says what it is now.
    fn set_quality(&self, quality: StreamQuality) -> StreamQuality;

    /// Hear every streamed song by its stems: they come in now, each song
    /// moving over from its reference as they arrive.
    fn load_multitracks(&self) -> Hearing;

    /// By [`check_prepare`] first; then one [`Prepared`] per song found.
    fn prepare(&self, prepare: Prepare) -> Result<Vec<Prepared>, StreamingError>;
}

/// The JSON Schema of [`StreamingAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(StreamingAction)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::vec;
    use std::string::ToString;

    use super::*;

    fn arrival(path: &str, bytes: u64, arrived: u64) -> Arrival {
        Arrival {
            path: path.to_string(),
            bytes,
            arrived,
        }
    }

    #[test]
    fn quality_is_proxies_unless_set() {
        assert_eq!(StreamQuality::default(), StreamQuality::Proxies);
        assert_eq!(serde_json::to_string(&StreamQuality::Full).unwrap(), r#""full""#);
    }

    #[test]
    fn a_song_is_local_arriving_or_streaming() {
        assert_eq!(StreamState::of(&[arrival("a", 10, 10)]), StreamState::Local);
        assert_eq!(StreamState::of(&[]), StreamState::Local);
        assert_eq!(StreamState::of(&[arrival("a", 10, 10), arrival("b", 10, 0)]), StreamState::Arriving);
        assert_eq!(StreamState::of(&[arrival("a", 10, 0), arrival("b", 10, 0)]), StreamState::Streaming);
    }

    #[test]
    fn a_songs_recordings_are_least_arrived_first_and_add_up() {
        let song = SongStream::new(
            "Song",
            "Songs/Song",
            vec![
                arrival("big", 1_000, 900),
                arrival("kick", 10, 1),
                arrival("snare", 100, 10),
                arrival("done", 5, 5),
            ],
        );
        let order: Vec<&str> = song.recordings.iter().map(|recording| recording.path.as_str()).collect();
        assert_eq!(
            order,
            ["kick", "snare", "big", "done"],
            "a tenth, a tenth (by path), nine tenths, all"
        );
        assert_eq!((song.files(), song.complete(), song.bytes(), song.arrived()), (4, 1, 1_115, 916));
        assert_eq!(song.state, StreamState::Arriving);
        assert_eq!(song.clone().top(Some(2)).recordings.len(), 2);
        assert_eq!(song.top(None).recordings.len(), 4);
    }

    #[test]
    fn a_proxy_drops_the_extension_into_a_proxies_folder() {
        assert_eq!(proxy_path("Media/Kick.wav").as_deref(), Some("Media/Proxies/Kick.ogg"));
        assert_eq!(proxy_path("Kick").as_deref(), Some("Proxies/Kick.ogg"));
        assert_eq!(proxy_path("Media/Proxies/Kick.ogg"), None);
        assert_eq!(proxy_path("Media/.wav"), None);
    }

    #[test]
    fn prepare_needs_a_path() {
        let prepare = |path: &str| Prepare {
            path: path.to_string(),
            reference: false,
        };
        assert_eq!(check_prepare(&prepare("  ")), Err(StreamingError::NoPath));
        assert_eq!(check_prepare(&prepare("Songs/Song")), Ok(()));
    }

    #[test]
    fn actions_read_as_json() {
        let action: StreamingAction = serde_json::from_str(r#"{"action": "set_stream_quality", "quality": "full"}"#).unwrap();
        assert_eq!(
            action,
            StreamingAction::SetStreamQuality {
                quality: StreamQuality::Full
            }
        );
        let action: StreamingAction = serde_json::from_str(r#"{"action": "prepare_for_sharing", "path": "x"}"#).unwrap();
        assert_eq!(
            action,
            StreamingAction::PrepareForSharing(Prepare {
                path: "x".to_string(),
                reference: false
            })
        );
        assert!(action_schema().as_value().to_string().contains("load_multitracks"));
    }

    #[test]
    fn the_fake_answers_what_a_test_tells_it() {
        let fake = FakeStreaming::new();
        fake.on_quality(|| StreamQuality::Full);
        assert_eq!(fake.quality(), StreamQuality::Full);
    }
}
