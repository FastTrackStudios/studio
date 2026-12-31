//! Media from files: a WAV file (8 to 32-bit integer, or 32-bit float,
//! a `bext` chunk or none) decoded by `audio_files::wave`; FLAC, Ogg Vorbis, MP3,
//! AAC (in MP4/M4A) and AIFF decoded with symphonia at their own rate,
//! its encoder delay and padding trimmed where the file says them; then resampled to the engine's rate with `rubato` when
//! that differs, and held once, shared by everything that plays it. A WAV
//! the block reader refuses goes to symphonia too.
//!
//! Resampling: `rubato`'s FFT resampler (0.16.2, today's Studio's version),
//! because `dsp-core` has no general resampler (it oversamples by 2 and 4
//! only). Its delay is taken off, and the result is exactly
//! `frames × engine rate ÷ file rate` frames long, rounded. A long WAV at
//! another rate streams through the same resampler, read as it plays
//! ([`resampled`]): the same frames, never decoded whole.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use media::{Availability, Decoded, Frames, MediaError, MediaId, MediaInfo, Shape, Window};
pub use resampled::Quality;
use rubato::Resampler;
use time::SampleRate;

mod coded;
pub mod finding;
mod loads;
pub mod resampled;
mod seen;
pub mod stream;

/// Which files a store reads while they play, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Streaming {
    /// WAV files at the engine's rate at least this long, frames.
    pub longer_than: u64,
    /// Compressed files are held decoded, quick to jump about in, until
    /// they come to this many bytes: from then on those as long are read as
    /// they play too. A set's stems can come to more than the memory.
    pub most_whole: u64,
    pub shape: Shape,
    /// How long the reader sleeps when nothing needed reading.
    pub rest: Duration,
    /// Whether a render waits for frames the reader hasn't read yet
    /// ([`media::Window::waiting`]) rather than missing them: rendering
    /// offline ([`Streaming::offline`]).
    pub waits: bool,
}

impl Streaming {
    /// Files of 30 seconds and longer, a second of head and three ahead
    /// ([`Shape::seconds`]), the reader looking again every 2 ms.
    pub const fn at(rate: SampleRate) -> Streaming {
        let hz = rate.hz();
        Streaming {
            longer_than: 30 * hz as u64,
            most_whole: 3 << 30,
            shape: Shape::seconds(hz),
            rest: Duration::from_millis(2),
            waits: false,
        }
    }

    /// [`Streaming::at`] for an engine rendering offline: every WAV file at
    /// the engine's rate 30 seconds long or longer is read as it's
    /// rendered, the render waiting for what isn't read yet, so it holds a
    /// few seconds of each file, not the whole song (the Coco mix's 2,900
    /// items over a hundred 15-minute files came to 24 GB decoded whole),
    /// and comes out the same however fast the disk is.
    pub const fn offline(rate: SampleRate) -> Streaming {
        Streaming {
            shape: Shape::offline(rate.hz()),
            waits: true,
            ..Streaming::at(rate)
        }
    }
}

/// How a waiting window's reader rests between looks: 100 µs.
fn rest_a_moment() {
    std::thread::sleep(Duration::from_micros(100));
}

/// The store: media files, loaded once each, kept by the file they are
/// (the same name in two songs' folders is two files; a file loaded by its
/// full path is found again by a song naming it from its own folder).
pub struct FileStore {
    playback: Quality,
    render: Quality,
    rate: u32,
    folder: Mutex<PathBuf>,
    loaded: loads::Held,
    /// Of those, the ones of setlists before, not asked for since
    /// ([`another_setlist`](Self::another_setlist)).
    before: Mutex<std::collections::HashSet<PathBuf>>,
    /// Loads asked for with `load_later`, decoded on the store's loading
    /// threads ([`loads`]).
    loads: Arc<loads::Loads>,
    /// Streamed files made ready ([`FileStore::prepare`]): each one's
    /// window opened at its start, handed to whoever streams it from there.
    ready: Arc<Mutex<HashMap<PathBuf, Arc<Window>>>>,
    /// The windows opened on each file, for as long as they're played.
    opened: Arc<Mutex<HashMap<PathBuf, Vec<std::sync::Weak<Window>>>>>,
    resident: Option<realtime_thread::resident::Budget>,
    streaming: Option<Streaming>,
    /// Started with the first window.
    reader: Mutex<Option<stream::Reader>>,
    /// Files read once and found not to stream (not a WAV, another rate,
    /// too short): played whole, never opened again to ask. A player asks
    /// for every item each time it follows an edit, and opening a file on
    /// a network or FUSE drive took seconds.
    /// With the memory each takes, bytes, known before it's loaded.
    whole: Arc<Mutex<HashMap<PathBuf, u64>>>,
    /// Compressed files read as they play ([`Streaming::most_whole`]).
    coded: Mutex<std::collections::HashSet<PathBuf>>,
    /// Each file asked about, whether it's here ([`media::MediaStore::availability`]):
    /// looked at once, then kept fresh by a thread of its own every
    /// [`LOOK_AGAIN`], so asking never touches the disk again (a window
    /// asks for every item as it draws, and a look on a network or FUSE
    /// drive took seconds).
    seen: Arc<Mutex<HashMap<PathBuf, seen::Seen>>>,
    /// Whether the thread keeping `seen` fresh has started.
    watching: std::sync::Once,
}

/// How often the files asked about are looked at again.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

impl FileStore {
    /// A store that holds media at `rate`, finding relative ids from the
    /// current folder until told otherwise.
    pub fn new(rate: SampleRate) -> FileStore {
        FileStore {
            playback: Quality::Good,
            render: Quality::Best,
            rate: rate.hz(),
            folder: Mutex::new(PathBuf::from(".")),
            loaded: Arc::new(Mutex::new(HashMap::new())),
            before: Mutex::default(),
            loads: Arc::new(loads::Loads::default()),
            ready: Arc::default(),
            opened: Arc::default(),
            resident: None,
            streaming: None,
            reader: Mutex::new(None),
            whole: Arc::default(),
            coded: Mutex::default(),
            seen: Arc::default(),
            watching: std::sync::Once::new(),
        }
    }

    /// Select the filters before opening media. Offline windows wait for
    /// reads and use the render setting, including short files and jumps.
    #[must_use]
    pub fn qualities(mut self, playback: Quality, render: Quality) -> Self {
        self.playback = playback;
        self.render = render;
        self
    }

    fn quality(&self) -> Quality {
        if self.streaming.is_some_and(|stream| stream.waits) {
            self.render
        } else {
            self.playback
        }
    }

    /// Share the device graph's limit on unswappable memory.
    pub fn resident(mut self, budget: realtime_thread::resident::Budget) -> Self {
        self.resident = Some(budget);
        self
    }

    /// The same store, reading files `streaming` takes while they play.
    pub fn streaming(self, streaming: Streaming) -> FileStore {
        FileStore {
            streaming: Some(streaming),
            ..self
        }
    }

    /// Where `id` is read from: its file, or its proxy when only that is
    /// here; none when neither is.
    fn read_from(&self, id: &MediaId) -> Option<PathBuf> {
        use media::MediaStore as _;
        match self.availability(id.clone()) {
            Availability::Here => Some(self.path(id)),
            Availability::Proxy { path } => Some(self.path(&MediaId(path))),
            Availability::Offline => None,
        }
    }

    fn path(&self, id: &MediaId) -> PathBuf {
        let path = Path::new(&id.0);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        self.folder.lock().unwrap_or_else(PoisonError::into_inner).join(path)
    }
}

impl FileStore {
    /// The file `id` names, opened to stream at the store's rate, and its
    /// own rate, when it's streamed while it plays (streaming on, a WAV
    /// longer than [`Streaming::longer_than`], or another file as long once
    /// [`Streaming::most_whole`] is held; at another rate, resampled as it's
    /// read, [`resampled::Resampled`]); `None`, and it's loaded whole.
    fn streams(&self, id: &MediaId) -> Option<(Streaming, PathBuf, Box<dyn Frames>, u32)> {
        let streaming = self.streaming?;
        let path = self.path(id);
        if self.whole.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&path) {
            return None;
        }
        // A file that isn't there yet (recorded, synced) is asked about again.
        if !path.exists() {
            return None;
        }
        let (source, wave) = open_source(&path);
        let at_rate = |source: &dyn Frames| source.frames() * u64::from(self.rate) / u64::from(source.rate().max(1));
        // The memory it takes held whole.
        let bytes = source
            .as_deref()
            .map_or(0, |source| at_rate(source) * source.channels() as u64 * size_of::<f32>() as u64);
        let long = source.filter(|source| at_rate(source.as_ref()) >= streaming.longer_than);
        let source = long.filter(|_| wave || self.reads_as_it_plays(&path, streaming.most_whole));
        let own_rate = source.as_ref().map(|source| source.rate());
        let resampled = source.map(|source| at_rate_of(source, self.rate, self.quality()));
        match (resampled, own_rate) {
            (Some(Ok(source)), Some(own_rate)) => Some((streaming, path, source, own_rate)),
            (why, _) => {
                if let Some(Err(why)) = why {
                    tracing::warn!(path = %path.display(), %why, "can't stream it at the engine's rate: loaded whole");
                }
                self.whole.lock().unwrap_or_else(PoisonError::into_inner).insert(path, bytes);
                None
            }
        }
    }

    /// Whether the compressed file at `path` is read as it plays: once what's
    /// held whole, or on its way, is `most_whole`; once it is, it stays so.
    fn reads_as_it_plays(&self, path: &Path, most_whole: u64) -> bool {
        let mut coded = self.coded.lock().unwrap_or_else(PoisonError::into_inner);
        if coded.contains(path) {
            return true;
        }
        let loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if loaded.contains_key(path) {
            return false;
        }
        // One that doesn't say how long it is counts once it's decoded.
        let bytes = |(path, expected): (&PathBuf, &u64)| {
            let held = loaded
                .get(path)
                .map_or(0, |held| held.frames() * usize::from(held.info.channels) * size_of::<f32>());
            (*expected).max(held as u64)
        };
        let past = self
            .whole
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(bytes)
            .sum::<u64>()
            >= most_whole;
        if past {
            coded.insert(path.to_path_buf());
        }
        past
    }

    /// The files just let go of aren't held any more: whether they're held
    /// whole is asked again.
    fn let_go(&self, gone: &[PathBuf]) {
        let mut whole = self.whole.lock().unwrap_or_else(PoisonError::into_inner);
        for path in gone {
            whole.remove(path);
        }
    }

    /// Make `id` ready to play, as playing it would: loaded whole when it
    /// would be (held, so playing it later reads nothing); when it streams
    /// while it plays, its window opened at its start (where a player
    /// opens it) and kept, handed over when it plays. Whether it was
    /// loaded. For a setlist's songs, made ready before they're played.
    pub fn prepare(&self, id: MediaId) -> Result<bool, MediaError> {
        use media::MediaStore as _;
        if self.streams(&id).is_some() {
            let path = self.path(&id);
            if !self.ready.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&path)
                && let Some(window) = self.open_window(&id, 0, media::Way::FORWARD)
            {
                self.ready.lock().unwrap_or_else(PoisonError::into_inner).insert(path, window);
            }
            return Ok(false);
        }
        self.load(id).map(|_| true)
    }

    /// The memory `id` takes made ready ([`prepare`](Self::prepare)),
    /// bytes, read from its header alone: its frames when it's loaded
    /// whole, its window when it streams. `whole` is what the files loaded
    /// whole have come to before it, and is added to: past
    /// [`Streaming::most_whole`] a compressed one streams too. `None` when
    /// it isn't here or doesn't read.
    pub fn takes(&self, id: &MediaId, whole: &mut u64) -> Option<u64> {
        let path = self.path(id);
        let held = self
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&path)
            .map(|held| (held.frames() * usize::from(held.info.channels) * size_of::<f32>()) as u64);
        if let Some(bytes) = held {
            *whole += bytes;
            return Some(bytes);
        }
        if !path.exists() {
            return None;
        }
        let (source, wave) = open_source(&path);
        let source = source?;
        let frame = source.channels() as u64 * size_of::<f32>() as u64;
        let frames = source.frames() * u64::from(self.rate) / u64::from(source.rate().max(1));
        let bytes = frames * frame;
        if let Some(streaming) = self.streaming
            && frames >= streaming.longer_than
            && (wave || *whole >= streaming.most_whole)
        {
            return Some((streaming.shape.head + streaming.shape.ring) * frame);
        }
        *whole += bytes;
        Some(bytes)
    }

    /// What was made ready of `ids` let go (a song of the setlist released):
    /// their windows, and their frames where they were loaded whole. One
    /// still played is freed once nothing plays it.
    pub fn release(&self, ids: impl IntoIterator<Item = MediaId>) {
        let paths: Vec<PathBuf> = ids.into_iter().map(|id| self.path(&id)).collect();
        let mut ready = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
        let windows: Vec<_> = paths.iter().filter_map(|path| ready.remove(path)).collect();
        drop(ready);
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let frames: Vec<_> = paths.iter().filter_map(|path| loaded.remove(path)).collect();
        drop(loaded);
        self.let_go(&paths);
        // Freed here, with no lock held.
        drop((windows, frames));
    }

    /// The memory the files loaded whole take, bytes.
    pub fn held_whole(&self) -> u64 {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|held| (held.frames() * usize::from(held.info.channels) * size_of::<f32>()) as u64)
            .sum()
    }

    /// The windows made ready let go (the setlist made ready again).
    pub fn forget_prepared(&self) {
        self.ready.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Another setlist is made ready: the files loaded whole go once it is,
    /// those it hasn't ([`forget_before`](Self::forget_before)).
    pub fn another_setlist(&self) {
        let loaded: Vec<PathBuf> = self.loaded.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
        self.before.lock().unwrap_or_else(PoisonError::into_inner).extend(loaded);
    }

    /// The files loaded whole for setlists before that this one never asked
    /// for let go; one still playing stays until it's asked again. How many.
    pub fn forget_before(&self) -> usize {
        let before = std::mem::take(&mut *self.before.lock().unwrap_or_else(PoisonError::into_inner));
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut gone, mut playing) = (Vec::new(), Vec::new());
        for path in before {
            match loaded.get(&path).map(Arc::strong_count) {
                Some(1) => {
                    loaded.remove(&path);
                    gone.push(path);
                }
                Some(_) => playing.push(path),
                None => {}
            }
        }
        drop(loaded);
        self.let_go(&gone);
        self.before.lock().unwrap_or_else(PoisonError::into_inner).extend(playing);
        gone.len()
    }

    /// The files loaded whole that nothing plays now (the store alone holds
    /// them) let go: what a store keeping only the songs in play does when
    /// one is left. How many.
    pub fn forget_unplayed(&self) -> usize {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let mut gone = Vec::new();
        loaded.retain(|path, decoded| {
            let played = Arc::strong_count(decoded) > 1;
            if !played {
                gone.push(path.clone());
            }
            played
        });
        drop(loaded);
        self.let_go(&gone);
        gone.len()
    }

    /// `id`'s window opened at `from`, read by the reader from then on.
    fn open_window(&self, id: &MediaId, from: u64, way: media::Way) -> Option<Arc<Window>> {
        let (streaming, path, mut source, own_rate) = self.streams(id)?;
        // Looked at from now on: written over, it's opened again.
        self.here(&path);
        let info = MediaInfo {
            source_rate: own_rate,
            rate: self.rate,
            channels: u16::try_from(source.channels()).unwrap_or(u16::MAX),
            frames: source.frames(),
        };
        let (file, rate, quality) = (path.clone(), self.rate, self.quality());
        let window = if !streaming.waits && streaming.shape == Shape::seconds(rate) {
            let mut head = stream::Head::new(source.as_mut());
            Window::open_way(info, &mut head, from, streaming.shape, way)
        } else {
            Window::open_way(info, source.as_mut(), from, streaming.shape, way)
        };
        let window = window.landing_from(move || at_rate_of(open_file(&file)?, rate, quality).ok());
        let window = Arc::new(if streaming.waits {
            window.waiting(rest_a_moment)
        } else if let Some(budget) = &self.resident {
            window.with_resident_samples(|head, buffers| {
                let mut held = budget.resident();
                held.keep(head);
                for samples in buffers {
                    held.keep(samples);
                }
                Box::new(held)
            })
        } else {
            window
        });
        let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
        if reader.is_none() {
            *reader = Some(stream::Reader::start(streaming.rest).ok()?);
        }
        reader.as_ref()?.add(window.clone(), source);
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let windows = opened.entry(path).or_default();
        windows.retain(|window| window.strong_count() > 0);
        windows.push(Arc::downgrade(&window));
        Some(window)
    }

    /// Whether a file is at `path`: as last looked ([`FileStore::seen`]),
    /// looked at now only the first time it's asked about.
    fn here(&self, path: &Path) -> bool {
        if let Some(here) = self.seen.lock().unwrap_or_else(PoisonError::into_inner).get(path) {
            return here.here();
        }
        let first = seen::Seen::first(path);
        let here = first.here();
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), first);
        self.watching.call_once(|| {
            let watch = self.watch();
            let started = std::thread::Builder::new().name("media-seen".into()).spawn(move || {
                loop {
                    std::thread::sleep(LOOK_AGAIN);
                    if !watch.look() {
                        return;
                    }
                }
            });
            if let Err(why) = started {
                tracing::warn!(%why, "no thread to look at media again: what's here is as first seen");
            }
        });
        here
    }

    /// What looks at the files asked about again.
    fn watch(&self) -> seen::Watch {
        seen::Watch {
            quality: self.quality(),
            seen: Arc::downgrade(&self.seen),
            loaded: Arc::downgrade(&self.loaded),
            ready: Arc::downgrade(&self.ready),
            whole: Arc::downgrade(&self.whole),
            opened: Arc::downgrade(&self.opened),
            longer_than: self.streaming.map(|streaming| streaming.longer_than),
            loads: Arc::downgrade(&self.loads),
            rate: self.rate,
        }
    }

    /// Move queued resident reads under the new playhead ahead of later ones.
    pub fn prefer(&self, ids: &std::collections::HashSet<MediaId>) {
        self.loads.prefer(ids);
    }

    /// The windows its reader fills, and the memory they hold, bytes.
    pub fn streamed(&self) -> (usize, usize) {
        self.reader
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or((0, 0), stream::Reader::held)
    }
}

impl media::MediaStore for FileStore {
    fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError> {
        if let Some(decoded) = self.audio(id.clone()) {
            return Ok(decoded.info);
        }
        let path = self.read_from(&id).ok_or_else(|| MediaError::NotFound { id: id.clone() })?;
        let decoded = decode(&path, self.rate, self.quality()).map_err(|why| MediaError::Unreadable { id: id.clone(), why })?;
        let info = decoded.info;
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(self.path(&id), decoded);
        Ok(info)
    }

    fn load_later(&self, id: MediaId) -> media::Loading {
        if self.audio(id.clone()).is_some() {
            return media::Loading::Ready;
        }
        // Not here at all: said at once, nothing to load.
        let Some(read_from) = self.read_from(&id) else {
            return media::Loading::Failed {
                why: MediaError::NotFound { id },
            };
        };
        self.loads
            .ask(&self.loaded, self.path(&id), read_from, id, self.rate, self.quality())
    }

    fn on_loaded(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.loads.on_loaded(wake);
    }

    fn loads_pending(&self) -> usize {
        self.loads.pending()
    }

    fn loads_ended(&self) -> u64 {
        self.loads.ended_count()
    }

    fn wait_loaded(&self, most: Duration) -> bool {
        self.loads.wait(most)
    }

    fn audio(&self, id: MediaId) -> Option<Arc<Decoded>> {
        let path = self.path(&id);
        self.before.lock().unwrap_or_else(PoisonError::into_inner).remove(&path);
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner).get(&path).cloned()
    }

    fn set_folder(&self, folder: String) {
        *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = PathBuf::from(folder);
    }

    fn stream(&self, id: MediaId, from: u64, way: media::Way) -> Option<Arc<Window>> {
        // Made ready from its start: that window.
        if from == 0
            && way == media::Way::FORWARD
            && let Some(window) = self.ready.lock().unwrap_or_else(PoisonError::into_inner).get(&self.path(&id))
        {
            return Some(window.clone());
        }
        self.open_window(&id, from, way)
    }

    fn underruns(&self) -> u64 {
        self.reader
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(0, stream::Reader::underruns)
    }

    fn availability(&self, id: MediaId) -> Availability {
        if self.here(&self.path(&id)) {
            return Availability::Here;
        }
        match media_streaming::proxy_path(&id.0) {
            Some(proxy) if self.here(&self.path(&MediaId(proxy.clone()))) => Availability::Proxy { path: proxy },
            _ => Availability::Offline,
        }
    }

    fn read(&self, id: MediaId) -> Result<Box<dyn Frames>, MediaError> {
        let path = self.path(&id);
        if !path.is_file() {
            return Err(MediaError::NotFound { id });
        }
        // Peak jobs consume this at the source rate, one chunk at a time.
        // Keep decoding incremental for formats with a reliable length.
        if let Some(frames) = open_file(&path) {
            return Ok(frames);
        }
        let (rate, channels) = read(&path).map_err(|why| MediaError::Unreadable { id, why })?;
        Ok(Box::new(media::Planar { rate, channels }))
    }
}

/// The WAV reader checks the container on the same handle it decodes.
fn read(path: &Path) -> Result<(u32, Vec<Vec<f32>>), String> {
    read_wav(path).or_else(|why| read_other(path).map_err(|other| if is_riff_wave(path) { format!("{why}; {other}") } else { other }))
}

/// Whether the file starts as a WAV file does: `RIFF`, a length, `WAVE`.
fn is_riff_wave(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0; 12];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok()
        && ((matches!(&head[..4], b"RIFF" | b"RF64" | b"BW64") && &head[8..] == b"WAVE") || &head[..4] == b"riff")
}

/// The file at `path`, read where it's asked, at its own rate.
fn open_file(path: &Path) -> Option<Box<dyn Frames>> {
    open_source(path).0
}

/// Keep the format decision made while opening the reader. Reopening
/// every WAV to identify it twice more is expensive on a large session.
fn open_source(path: &Path) -> (Option<Box<dyn Frames>>, bool) {
    if let Ok(wave) = stream::WavFrames::open(path) {
        return (Some(Box::new(wave)), true);
    }
    if is_riff_wave(path) {
        return (None, true);
    }
    (
        coded::CodedFrames::open(path)
            .ok()
            .map(|source| Box::new(source) as Box<dyn Frames>),
        false,
    )
}

/// `source`'s frames at `rate`.
fn at_rate_of(source: Box<dyn Frames>, rate: u32, quality: Quality) -> Result<Box<dyn Frames>, String> {
    if source.rate() == rate {
        return Ok(source);
    }
    Ok(Box::new(resampled::Resampled::with_quality(source, rate, quality)?))
}

/// What symphonia takes the file at `path` to be; delay and padding off
/// when `gapless`.
fn probe(path: &Path, gapless: bool) -> Result<Box<dyn symphonia::core::formats::FormatReader>, String> {
    use symphonia::core::{formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint};
    let file = std::fs::File::open(path).map_err(|why| why.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    let options = FormatOptions {
        enable_gapless: gapless,
        ..FormatOptions::default()
    };
    symphonia::default::get_probe()
        .format(&hint, stream, &options, &MetadataOptions::default())
        .map(|probed| probed.format)
        .map_err(|why| why.to_string())
}

/// An MP3 whose header doesn't give its padding (LAME's does) has none to
/// trim, and its length may be a guess from its first frames' size: wrong
/// for a file of varying ones.
fn length_is_a_guess(params: &symphonia::core::codecs::CodecParameters) -> bool {
    params.codec == symphonia::core::codecs::CODEC_TYPE_MP3 && params.padding.is_none()
}

/// Any other file symphonia decodes (its content probed; the extension a
/// hint), at its own rate: the first audio track, every packet, its
/// channel count from what decodes (an M4A's header may not say it).
fn read_other(path: &Path) -> Result<(u32, Vec<Vec<f32>>), String> {
    use symphonia::core::{
        audio::SampleBuffer,
        codecs::{CODEC_TYPE_NULL, CODEC_TYPE_VORBIS, DecoderOptions},
        errors::Error,
    };
    let mut format = probe(path, true)?;
    // Its length may be a guess, which the reader would cut it to: read all
    // of it.
    if format.tracks().iter().any(|track| length_is_a_guess(&track.codec_params)) {
        format = probe(path, false)?;
    }
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("no audio in it")?;
    let (track_id, mut rate) = (track.id, track.codec_params.sample_rate.unwrap_or(0));
    // The frames the file says it holds, delay and padding off where it
    // gives them (an Ogg stream's last granule, an MP3's LAME header).
    let declared = track.codec_params.n_frames;
    let exact = track.codec_params.codec == CODEC_TYPE_VORBIS;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|why| why.to_string())?;
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let mut longest = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(why)) if why.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(why) => return Err(why.to_string()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged packet is skipped, as a player would.
            Err(Error::DecodeError(_)) => continue,
            Err(why) => return Err(why.to_string()),
        };
        let spec = *decoded.spec();
        let count = spec.channels.count();
        if channels.is_empty() {
            channels = vec![Vec::new(); count];
            rate = spec.rate;
        }
        if count != channels.len() || decoded.frames() == 0 {
            continue;
        }
        let samples = buffer.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if samples.capacity() < decoded.capacity() * count {
            *samples = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        longest = longest.max(decoded.frames());
        samples.copy_interleaved_ref(decoded);
        for (k, sample) in samples.samples().iter().enumerate() {
            channels[k % count].push(*sample);
        }
    }
    if channels.is_empty() || rate == 0 {
        return Err("no audio in it".into());
    }
    let kept = kept(channels[0].len(), declared, exact, longest);
    for channel in &mut channels {
        channel.truncate(kept);
    }
    Ok((rate, channels))
}

/// How many of the `decoded` frames of a file are its sound, when it says it
/// holds `declared`: not every decoder trims the last packet to that (Vorbis
/// and AAC don't). Only an Ogg stream's last granule is `exact`. Another's
/// count is trusted for the padding in the last packet, no `longest`-frame
/// packet's worth or more: a fragmented M4A says 0, one may count in
/// something other than frames, and a bare AAC stream's is a guess.
fn kept(decoded: usize, declared: Option<u64>, exact: bool, longest: usize) -> usize {
    match declared.and_then(|frames| usize::try_from(frames).ok()) {
        Some(declared) if exact || decoded.saturating_sub(declared) < longest => decoded.min(declared),
        _ => decoded,
    }
}

/// A WAV file's rate and its channels as `f32` from −1 to 1.
fn read_wav(path: &Path) -> Result<(u32, Vec<Vec<f32>>), hound::Error> {
    let mut reader = audio_files::wave::Reader::open(path)?;
    let spec = reader.spec();
    let count = usize::from(spec.channels);
    let mut left = reader.duration();
    // Never allocate an extra copy of the whole take. Bound initial
    // reservations too: a damaged header can claim a very long recording.
    let reserve = left.min((4_194_304 / count) as u64) as usize;
    let mut channels: Vec<Vec<f32>> = (0..count).map(|_| Vec::with_capacity(reserve)).collect();
    let chunk = (16_384 / count).max(1);
    let mut interleaved = vec![0.; chunk * count];
    while left != 0 {
        let frames = left.min(chunk as u64) as usize;
        let block = &mut interleaved[..frames * count];
        if reader.read_f32(block) != block.len() {
            return Err(hound::Error::FormatError("incomplete WAV samples"));
        }
        for (index, channel) in channels.iter_mut().enumerate() {
            channel.extend(block.iter().skip(index).step_by(count).copied());
        }
        left -= frames as u64;
    }
    for channel in &mut channels {
        channel.shrink_to_fit();
    }
    Ok((spec.sample_rate, channels))
}

/// `channels` at `from` Hz, resampled to `to` Hz: as long as the same time
/// at the new rate, rounded to the nearest frame, starting on the same instant.
/// The file at `path` decoded whole at `rate`: read, and resampled when
/// it's at another. On the caller's thread: [`media::MediaStore::load`]'s,
/// or a loading thread's.
fn decode(path: &Path, rate: u32, quality: Quality) -> Result<Arc<Decoded>, String> {
    let (source_rate, channels) = read(path)?;
    let channels = if source_rate == rate {
        channels
    } else {
        resample(channels, source_rate, rate, quality)?
    };
    Ok(Arc::new(Decoded::new(source_rate, rate, channels)))
}

fn resample(channels: Vec<Vec<f32>>, from: u32, to: u32, quality: Quality) -> Result<Vec<Vec<f32>>, String> {
    let frames_in = channels.first().map_or(0, Vec::len);
    let wanted = ((frames_in as u64 * u64::from(to) + u64::from(from) / 2) / u64::from(from)) as usize;
    let mut resampler = quality.converter(from, to, channels.len())?;
    let delay = resampler.output_delay();
    let mut out: Vec<Vec<f32>> = vec![Vec::with_capacity(wanted + delay + 4_096); channels.len()];
    let mut at = 0;
    // Each round takes a chunk (the last one short, then nothing but its
    // tail), so this ends; the bound is there in case it doesn't.
    for _ in 0..=frames_in / 64 + 64 {
        if out.first().map_or(0, Vec::len) >= wanted + delay {
            break;
        }
        let need = resampler.input_frames_next();
        let chunk: Vec<&[f32]> = channels
            .iter()
            .map(|channel| &channel[at.min(frames_in)..(at + need).min(frames_in)])
            .collect();
        let produced = if at + need <= frames_in {
            resampler.process(&chunk, None)
        } else if at < frames_in {
            resampler.process_partial(Some(&chunk), None)
        } else {
            // Nothing left to give: flush what it holds (an empty chunk
            // is refused, and the whole load with it).
            resampler.process_partial::<&[f32]>(None, None)
        }
        .map_err(|why| why.to_string())?;
        at += need;
        for (into, from) in out.iter_mut().zip(produced) {
            into.extend(from);
        }
    }
    for channel in &mut out {
        channel.drain(..delay.min(channel.len()));
        channel.resize(wanted, 0.0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
