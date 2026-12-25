//! Media: the sound an item plays, named by a [`MediaId`] and held decoded
//! at the engine's rate by a [`MediaStore`].
//!
//! The document holds ids, never audio. The store loads a file once, on
//! the control side, and hands out the decoded samples ([`Decoded`]) to be
//! shared with the real-time thread, which reads them and never touches a
//! disk.
//!
//! A long file can be read while it plays instead ([`Window`]): the store
//! opens a window onto it per clip, its reader keeps it filled ahead, and
//! the real-time thread reads what's there, never waiting for what isn't.
//! Either way an item's media is a [`Source`].
//!
//! **Not here yet** (today's media has them; each has a home in this
//! folder): the preload budget; streamed compressed media;
//! reading and writing peaks files (their values, ladder and place are
//! [`MediaPeaks`] and [`peaks_path`], here); the Media Bay (usage counts,
//! replace, rename); proxies and share links (`media-streaming`, its
//! contract beside this one); audio
//! accessors; serving song files to a peer.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, sync::Arc, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where a song's files nothing uses are put, inside its folder. The search
/// for its missing files looks there too, and no new take is given the name
/// of one there: an undo may still play it.
pub const ASIDE: &str = "Unused Media";

/// A piece of media: its path, relative to the project's folder or absolute.
/// A file and a link to it are the same media only once the store has
/// resolved them; the id is what the document says.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct MediaId(pub String);

impl From<&str> for MediaId {
    fn from(path: &str) -> MediaId {
        MediaId(path.into())
    }
}

/// What a piece of media is, once loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MediaInfo {
    /// The file's own sample rate.
    pub source_rate: u32,
    /// The rate it's held at: the engine's.
    pub rate: u32,
    pub channels: u16,
    /// How long it is, in frames at `rate`.
    pub frames: u64,
}

/// A piece of media, decoded at the engine's rate: every channel, as long
/// as each other. Shared (`Arc`) with the real-time thread, never copied.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decoded {
    pub info: MediaInfo,
    channels: Vec<Vec<f32>>,
}

impl Decoded {
    /// `channels`, each the same length, at `rate` (from a file at `source_rate`).
    pub fn new(source_rate: u32, rate: u32, channels: Vec<Vec<f32>>) -> Decoded {
        let frames = channels.iter().map(Vec::len).min().unwrap_or(0);
        let channels: Vec<Vec<f32>> = channels
            .into_iter()
            .map(|mut channel| {
                channel.truncate(frames);
                channel
            })
            .collect();
        Decoded {
            info: MediaInfo {
                source_rate,
                rate,
                channels: channels.len() as u16,
                frames: frames as u64,
            },
            channels,
        }
    }

    /// Channel `n`, or nothing if there's no such channel.
    pub fn channel(&self, n: usize) -> &[f32] {
        self.channels.get(n).map_or(&[], Vec::as_slice)
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn frames(&self) -> usize {
        self.info.frames as usize
    }
}

/// Why media couldn't be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MediaError {
    #[error("there's no file at {}", id.0)]
    NotFound { id: MediaId },
    #[error("{} couldn't be read: {why}", id.0)]
    Unreadable { id: MediaId, why: String },
}

/// Where media comes from. Loading is slow (a disk, a decoder), so it's
/// done on the control side; [`audio`](MediaStore::audio) is quick.
#[architect::service(fake)]
pub trait MediaStore {
    /// Decode `id` at the engine's rate and keep it. Loading it again is
    /// free and gives the same media.
    fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError>;

    /// The decoded media, if it has been loaded.
    #[traced(skip)]
    fn audio(&self, id: MediaId) -> Option<Arc<Decoded>>;

    /// Where relative ids are found from now on: the project's folder.
    fn set_folder(&self, folder: String);

    /// A window of its own onto `id` for a clip that starts at its frame
    /// `from`, kept filled by the store's reader, if the store reads `id`
    /// while it plays (a long file, a store that streams); otherwise none:
    /// [`load`](MediaStore::load) it whole.
    #[traced(skip)]
    /// Read `way` ([`Way`]): `from` its first frame as it plays (a
    /// reversed clip's highest, a looped clip's position before any wrap).
    fn stream(&self, id: MediaId, from: u64, way: Way) -> Option<Arc<Window>>;

    /// Blocks its windows couldn't play since it started (what they needed
    /// wasn't read yet): heard as that clip's silence.
    #[traced(skip)]
    fn underruns(&self) -> u64;

    /// `id`'s frames at its own rate, read as they're asked for (a WAV file
    /// from disk; anything else decoded first, and let go of after): for
    /// what reads a whole file once, as peaks are made, without holding
    /// it. Slow; never on the audio thread.
    #[traced(skip)]
    fn read(&self, id: MediaId) -> Result<alloc::boxed::Box<dyn Frames>, MediaError>;

    /// Whether `id` is here to play: its file, only its proxy (played in
    /// its place, as old Studio did for a song whose originals hadn't
    /// arrived), or neither: offline. Quick (it looks, it doesn't read);
    /// on the control side.
    fn availability(&self, id: MediaId) -> Availability;

    /// `id` decoded, or on its way: [`Loading::Ready`] when it's held
    /// ([`audio`](MediaStore::audio) has it), [`Loading::Pending`] while a
    /// load of it runs off the caller's thread (asked again, the same load),
    /// [`Loading::Failed`] once, for a load that couldn't be done (asked
    /// again after, it's tried again: a file recorded or synced meanwhile).
    /// Never decodes on the caller's thread where the store loads in the
    /// background; a store that can't loads it there and then
    /// ([`load_now`]).
    fn load_later(&self, id: MediaId) -> Loading;

    /// `wake` called (on the loading thread) each time a load asked for with
    /// [`load_later`](MediaStore::load_later) ends, done or failed: whoever
    /// left an item silent while it loaded follows it again.
    #[traced(skip)]
    #[fake(skip)]
    fn on_loaded(&self, wake: Arc<dyn Fn() + Send + Sync>);

    /// Loads asked for and not yet ended.
    #[traced(skip)]
    fn loads_pending(&self) -> usize;

    /// How many loads asked for have ended, done or failed, since the
    /// store began: whoever follows what arrived knows from it whether
    /// anything has since it last looked (a load ends a moment before its
    /// wake is heard).
    #[traced(skip)]
    fn loads_ended(&self) -> u64;

    /// Wait (at most `most`) for every load asked for to end: an offline
    /// render, which can't be late, waits for its media before it renders.
    /// Whether none is left.
    fn wait_loaded(&self, most: core::time::Duration) -> bool;
}

/// Where a [`MediaStore::load_later`] is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "loading", rename_all = "snake_case")]
pub enum Loading {
    /// Held: [`MediaStore::audio`] has it.
    Ready,
    /// Being loaded off the caller's thread.
    #[default]
    Pending,
    /// It couldn't be: said once.
    Failed { why: MediaError },
}

/// [`MediaStore::load_later`] for a store that loads on the caller's
/// thread (in memory, a test's): loaded there and then.
pub fn load_now<S: MediaStore + ?Sized>(store: &S, id: MediaId) -> Loading {
    match store.load(id) {
        Ok(_) => Loading::Ready,
        Err(why) => Loading::Failed { why },
    }
}

/// Whether a piece of media is here to play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "media", rename_all = "snake_case")]
pub enum Availability {
    /// Its file is here.
    Here,
    /// Its file isn't, its proxy (`path`) is: that plays instead.
    Proxy { path: String },
    /// Neither: its items are silent, and drawn as offline, until it's
    /// found again (relinked).
    Offline,
}

/// Where an item's waveform comes from: each media file's peaks, built
/// once (from a cache beside it that is still current, its own
/// `.sessionpeaks` or REAPER's `.reapeaks`, or else from the file, then
/// cached) and held.
#[architect::service(fake)]
pub trait PeakStore {
    /// `id`'s peaks, if they're built. Quick: a view asks as it draws.
    #[traced(skip)]
    fn peaks(&self, id: MediaId) -> Option<Arc<MediaPeaks>>;

    /// Build `id`'s peaks and hold them, saying where they came from.
    /// Built already, it's free. Slow otherwise (it reads the whole file):
    /// never on the audio thread; its progress is a job.
    fn build(&self, id: MediaId) -> Result<Built, MediaError>;

    /// [`build`](Self::build), and leave the peaks beside the file even
    /// outside the project's folder, where a store never writes by itself:
    /// for whoever was asked to write there (a song folder made ready to
    /// share). `Cache` when this store's own are beside it already (not
    /// REAPER's alone), `File` with the path they're written at now, and no
    /// path when they couldn't be; held already is no answer, for the file
    /// may still have none. The caller answers for where that is: links are
    /// followed.
    fn build_beside(&self, id: MediaId) -> Result<Built, MediaError>;

    /// Where relative ids are found from now on: the project's folder.
    fn set_folder(&self, folder: String);

    /// Counts up each time it holds new peaks: what a view watches to ask
    /// for them again.
    #[traced(skip)]
    fn version(&self) -> u64;
}

/// Where a media file's peaks came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Built {
    /// Held already.
    Held,
    /// A cache still current for the file: its path.
    Cache { path: String },
    /// Read from the file itself, and cached at `path` (none if the cache
    /// couldn't be written: they're held all the same).
    File { path: Option<String> },
}

/// The media an item plays: decoded whole, or read while it plays.
#[derive(Debug, Clone)]
pub enum Source {
    Resident(Arc<Decoded>),
    Streamed(Arc<Window>),
}

impl Source {
    pub fn frames(&self) -> usize {
        match self {
            Source::Resident(decoded) => decoded.frames(),
            Source::Streamed(window) => window.frames(),
        }
    }

    pub fn channel_count(&self) -> usize {
        match self {
            Source::Resident(decoded) => decoded.channel_count(),
            Source::Streamed(window) => window.channel_count(),
        }
    }
}

impl From<Arc<Decoded>> for Source {
    fn from(decoded: Arc<Decoded>) -> Source {
        Source::Resident(decoded)
    }
}

impl From<Arc<Window>> for Source {
    fn from(window: Arc<Window>) -> Source {
        Source::Streamed(window)
    }
}

mod peaks;
pub use self::peaks::*;
mod window;
pub use self::window::*;

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::vec;
    use std::string::ToString;

    use super::*;

    #[test]
    fn decoded_media_is_as_long_as_its_shortest_channel() {
        let decoded = Decoded::new(44_100, 48_000, vec![vec![0.5; 10], vec![0.25; 8]]);
        assert_eq!(
            decoded.info,
            MediaInfo {
                source_rate: 44_100,
                rate: 48_000,
                channels: 2,
                frames: 8
            }
        );
        assert_eq!(decoded.channel(1), [0.25; 8]);
        assert_eq!((decoded.channel(5), decoded.channel_count(), decoded.frames()), (&[][..], 2, 8));
    }

    #[test]
    fn an_id_is_its_path_and_errors_say_which() {
        let id = MediaId::from("Media/kick.wav");
        assert_eq!(serde_json::to_string(&id).unwrap(), r#""Media/kick.wav""#);
        assert!(MediaError::NotFound { id }.to_string().contains("Media/kick.wav"));
    }

    #[test]
    fn the_fake_answers_what_a_test_tells_it() {
        let fake = FakeMediaStore::new();
        fake.on_audio(|_| Some(Arc::new(Decoded::new(48_000, 48_000, vec![vec![1.0]]))));
        assert_eq!(fake.audio("a.wav".into()).unwrap().frames(), 1);
    }
}
