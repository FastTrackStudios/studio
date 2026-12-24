//! Streaming, on this device: the songs streamed in and how far each has
//! arrived, the quality they're heard at, hearing their stems, and making a
//! song ready to be shared (old Studio's `SESSION_STREAMS`,
//! `SESSION_STREAM_QUALITY`, `SESSION_MULTITRACKS`, `SESSION_PREPARE`).
//!
//! What this does itself, all of it on this machine:
//! - **prepare**: a song's media files each get an Ogg Vorbis proxy beside
//!   them (`Media/Proxies/<name>.ogg`, Vorbis quality 0.4 as old Studio
//!   made its reference) unless one newer than the file is there, and their
//!   peaks (through the peak store: cached in `Media/Peaks/`), so a song
//!   can be shared and drawn before its full audio arrives.
//! - **quality** and **hearing**: this device's setting, held while it runs.
//! - **streams**: the songs it's told are streaming in ([`StreamingStore::stream_in`])
//!   and what has arrived of each ([`StreamingStore::arrived`]).
//!
//! What fetches a song from elsewhere (a library, a share link, Drive, a
//! peer's engine) is not here: it would call `stream_in` and `arrived` as
//! bytes come, and play the proxies (`media::Window` over a decoded proxy)
//! while the originals are missing.
//!
//! A reference mix needs the engine's render of the song; asked for here, it
//! is said to have failed, with why.

use std::{
    num::{NonZeroU8, NonZeroU32},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use media::{Built, MediaId, MediaStore as _, MediaStoreRef, PeakStore as _, PeakStoreRef};
use media_streaming::{Hearing, Prepare, Prepared, SongStream, StreamQuality, StreamingError, check_prepare, proxy_path};

/// Old Studio's proxy quality (Vorbis VBR, -0.1 to 1).
pub const PROXY_QUALITY: f32 = 0.4;

/// What a song's media is: the audio files `Media/` holds.
const AUDIO: [&str; 9] = ["wav", "flac", "aif", "aiff", "mp3", "ogg", "m4a", "aac", "w64"];

/// Streaming, on this device.
pub struct StreamingStore {
    /// Where relative paths are found from.
    base: PathBuf,
    media: MediaStoreRef,
    peaks: PeakStoreRef,
    songs: Mutex<Vec<SongStream>>,
    setting: Mutex<(StreamQuality, Hearing)>,
}

impl StreamingStore {
    /// Reading media through `media`, its peaks through `peaks`, relative
    /// paths from `base`.
    pub fn new(base: impl Into<PathBuf>, media: MediaStoreRef, peaks: PeakStoreRef) -> StreamingStore {
        StreamingStore {
            base: base.into(),
            media,
            peaks,
            songs: Mutex::new(Vec::new()),
            setting: Mutex::default(),
        }
    }

    /// The same, `songs` streaming in.
    pub fn with_songs(self, songs: Vec<SongStream>) -> StreamingStore {
        *self.songs.lock().unwrap_or_else(PoisonError::into_inner) = songs;
        self
    }

    /// `song` is streaming in from now on (replacing one of its name).
    pub fn stream_in(&self, song: SongStream) {
        let mut songs = self.songs.lock().unwrap_or_else(PoisonError::into_inner);
        songs.retain(|held| held.song != song.song);
        songs.push(song);
    }

    /// `arrived` bytes of `song`'s recording `path` are here now.
    pub fn arrived(&self, song: &str, path: &str, arrived: u64) {
        let mut songs = self.songs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = songs.iter_mut().find(|held| held.song == song) {
            let mut recordings = std::mem::take(&mut held.recordings);
            if let Some(recording) = recordings.iter_mut().find(|recording| recording.path == path) {
                recording.arrived = arrived.min(recording.bytes);
            }
            // Made again, so its state and order follow what arrived.
            let by_reference = held.by_reference;
            *held = SongStream {
                by_reference,
                ..SongStream::new(held.song.clone(), held.folder.clone(), recordings)
            };
        }
    }

    fn path(&self, path: &str) -> PathBuf {
        let path = Path::new(path);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.base.join(path)
        }
    }

    /// The songs `prepare` names: a streamed song's folder; a song's file
    /// or folder (one holding a `.session` or `.RPP`); or a folder of them.
    fn songs_at(&self, asked: &str) -> Vec<(String, PathBuf)> {
        let streamed = self
            .songs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|song| song.folder == asked)
            .map(|song| song.song.clone());
        let path = self.path(asked);
        if let Some(title) = streamed {
            return vec![(title, path)];
        }
        let titled = |folder: &Path| {
            (
                folder
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                folder.to_path_buf(),
            )
        };
        if path.is_file() && is_song_file(&path) {
            return path.parent().map(|folder| vec![titled(folder)]).unwrap_or_default();
        }
        if is_song_folder(&path) {
            return vec![titled(&path)];
        }
        let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|folder| is_song_folder(folder))
            .map(|folder| titled(&folder))
            .collect();
        found.sort();
        found
    }

    /// One song's proxies and peaks, each kept when current.
    fn prepare_song(&self, title: String, folder: &Path, shown: String, reference: bool) -> Prepared {
        let mut prepared = Prepared {
            title,
            folder: shown,
            proxies_made: 0,
            proxies_current: 0,
            peaks_made: 0,
            peaks_current: 0,
            reference: None,
            failed: Vec::new(),
        };
        for media in media_files(folder) {
            let relative = media.strip_prefix(folder).unwrap_or(&media).to_string_lossy().replace('\\', "/");
            match proxy_path(&relative).map(|proxy| folder.join(proxy)) {
                Some(proxy) if !stays_in(folder, &proxy) => prepared.failed.push(format!("{relative}: its proxy: {LINKED_OUT}")),
                Some(proxy) if newer(&proxy, &media) => prepared.proxies_current += 1,
                Some(proxy) => match self.write_proxy(&media, &proxy) {
                    Ok(()) => prepared.proxies_made += 1,
                    Err(why) => prepared.failed.push(format!("{relative}: its proxy: {why}")),
                },
                None => {}
            }
            // Beside the media: this folder is the one it was asked to
            // prepare, and nothing outside it is.
            if !stays_in(folder, &media.with_file_name("Peaks").join("peaks")) {
                prepared.failed.push(format!("{relative}: its peaks: {LINKED_OUT}"));
                continue;
            }
            match self.peaks.build_beside(MediaId(media.display().to_string())) {
                Ok(Built::File { path: Some(_) }) => prepared.peaks_made += 1,
                Ok(Built::File { path: None }) => prepared.failed.push(format!("{relative}: its peaks couldn't be written beside it")),
                Ok(Built::Cache { .. } | Built::Held) => prepared.peaks_current += 1,
                Err(why) => prepared.failed.push(format!("{relative}: its peaks: {why}")),
            }
        }
        if reference {
            prepared
                .failed
                .push("the reference mix: rendering it needs the engine (render the open song)".into());
        }
        prepared
    }

    /// `media` as an Ogg Vorbis file at `proxy`, at its own rate and
    /// channels: written aside, then renamed into place.
    fn write_proxy(&self, media: &Path, proxy: &Path) -> Result<(), String> {
        use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
        let mut frames = self
            .media
            .read(MediaId(media.display().to_string()))
            .map_err(|why| why.to_string())?;
        let channels = frames.channels().max(1);
        let count = NonZeroU8::new(u8::try_from(channels).map_err(|_| format!("{channels} channels"))?).ok_or("no channels")?;
        let rate = NonZeroU32::new(frames.rate()).ok_or("no rate")?;
        if let Some(folder) = proxy.parent() {
            std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
        }
        let partial = proxy.with_extension("ogg.partial");
        let file = std::io::BufWriter::new(std::fs::File::create(&partial).map_err(|why| why.to_string())?);
        let mut encoder = VorbisEncoderBuilder::new(rate, count, file)
            .map_err(|why| why.to_string())?
            .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
                target_quality: PROXY_QUALITY,
            })
            .build()
            .map_err(|why| why.to_string())?;
        const PIECE: usize = 16_384;
        let mut interleaved = vec![0.0; PIECE * channels];
        let mut planar = vec![Vec::with_capacity(PIECE); channels];
        let mut at = 0;
        loop {
            let read = frames.read(at, &mut interleaved);
            if read == 0 {
                break;
            }
            for channel in &mut planar {
                channel.clear();
            }
            for frame in interleaved[..read * channels].chunks_exact(channels) {
                for (channel, sample) in planar.iter_mut().zip(frame) {
                    channel.push(*sample);
                }
            }
            encoder.encode_audio_block(&planar).map_err(|why| why.to_string())?;
            at += read as u64;
        }
        encoder.finish().map_err(|why| why.to_string())?;
        std::fs::rename(&partial, proxy).map_err(|why| why.to_string())
    }
}

impl media_streaming::Streaming for StreamingStore {
    fn streams(&self, song: Option<String>, top: Option<u32>) -> Vec<SongStream> {
        self.songs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|stream| song.as_ref().is_none_or(|song| *song == stream.song))
            .map(|stream| stream.clone().top(top))
            .collect()
    }

    fn quality(&self) -> StreamQuality {
        self.setting.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    fn set_quality(&self, quality: StreamQuality) -> StreamQuality {
        self.setting.lock().unwrap_or_else(PoisonError::into_inner).0 = quality;
        quality
    }

    fn load_multitracks(&self) -> Hearing {
        let referenced = self
            .songs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|song| song.by_reference);
        let mut setting = self.setting.lock().unwrap_or_else(PoisonError::into_inner);
        setting.1 = Hearing { stems: true, referenced };
        setting.1
    }

    fn prepare(&self, prepare: Prepare) -> Result<Vec<Prepared>, StreamingError> {
        check_prepare(&prepare)?;
        let songs = self.songs_at(&prepare.path);
        if songs.is_empty() {
            return Err(StreamingError::NotASong { path: prepare.path });
        }
        let single = songs.len() == 1;
        Ok(songs
            .into_iter()
            .map(|(title, folder)| {
                let shown = if single && self.path(&prepare.path) == folder {
                    prepare.path.clone()
                } else {
                    folder.display().to_string()
                };
                self.prepare_song(title, &folder, shown, prepare.reference)
            })
            .collect())
    }
}

/// Why nothing was written for a file whose folder is somewhere else.
const LINKED_OUT: &str = "its folder is a link out of the song's, so nothing is written there";

/// Whether writing `file` lands inside `folder`, links followed: a song's
/// `Media` (or a folder of takes in it) may be a link to a recording drive
/// nobody asked to write on. Asked of the nearest folder of `file`'s that's
/// there, the rest being made in it.
fn stays_in(folder: &Path, file: &Path) -> bool {
    let there = file.ancestors().skip(1).find(|part| part.symlink_metadata().is_ok());
    match (folder.canonicalize(), there.map(Path::canonicalize)) {
        (Ok(folder), Some(Ok(there))) => there.starts_with(folder),
        _ => false,
    }
}

fn is_song_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("session") || extension.eq_ignore_ascii_case("rpp"))
}

fn is_song_folder(path: &Path) -> bool {
    path.is_dir()
        && std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| is_song_file(&entry.path()))
}

/// Every audio file under `folder`'s `Media/`, leaving out what's derived
/// from them (proxies, peaks), in path order.
fn media_files(folder: &Path) -> Vec<PathBuf> {
    fn walk(folder: &Path, into: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !matches!(name.as_str(), "Proxies" | "Peaks" | "peaks") {
                    walk(&path, into);
                }
            } else if path
                .extension()
                .is_some_and(|extension| AUDIO.iter().any(|audio| extension.eq_ignore_ascii_case(audio)))
            {
                into.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&folder.join("Media"), &mut files);
    files.sort();
    files
}

/// Whether `derived` is there and no older than `source`.
fn newer(derived: &Path, source: &Path) -> bool {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    match (modified(derived), modified(source)) {
        (Some(derived), Some(source)) => derived >= source,
        (Some(_), None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
