//! Samples of the recordings on show, read on a thread of their own: what
//! a waveform is drawn from below its finest peaks.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use media::{Frames, MediaId, MediaStore as _, MediaStoreRef};

/// Frames a tile.
pub const TILE: u64 = 32_768;
/// Samples kept in all, every tile's channels counted: 64 MB.
const KEPT: usize = 16 << 20;
/// Tiles waiting to be read: past this the oldest asked for are let go
/// (they've been scrolled past).
const WAITING: usize = 192;

/// One stretch of a recording: frame by frame, channel by channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub channels: usize,
    pub samples: Arc<[f32]>,
}

type Place = (MediaId, u64);

#[derive(Default)]
struct Shelf {
    /// None: nothing there to read.
    tiles: HashMap<Place, Option<Tile>>,
    /// How long each recording read from is, s; none, it can't be read.
    lengths: HashMap<MediaId, Option<f64>>,
    held: usize,
    wanted: VecDeque<Place>,
    /// Being read now.
    reading: Option<Place>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    shelf: Mutex<Shelf>,
    woken: Condvar,
    arrived: AtomicU64,
}

impl Shared {
    fn shelf(&self) -> std::sync::MutexGuard<'_, Shelf> {
        // A reader that panicked left the shelf whole: every change to it is one insert.
        self.shelf.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, place: Place, tile: Option<Tile>, length: Option<f64>) {
        let mut shelf = self.shelf();
        shelf.lengths.insert(place.0.clone(), length);
        if shelf.held > KEPT {
            // What's on screen is asked for again at once.
            shelf.tiles.clear();
            shelf.held = 0;
        }
        shelf.held += tile.as_ref().map_or(0, |tile| tile.samples.len());
        shelf.reading = None;
        shelf.tiles.insert(place, tile);
        drop(shelf);
        self.arrived.fetch_add(1, Ordering::Relaxed);
    }

    /// The tile asked for last, once there is one; none when closed.
    fn next(&self) -> Option<Place> {
        let mut shelf = self.shelf();
        loop {
            if shelf.closed {
                return None;
            }
            if let Some(place) = shelf.wanted.pop_back() {
                shelf.reading = Some(place.clone());
                return Some(place);
            }
            shelf = self.woken.wait(shelf).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Reads tiles from its store, each asked for once.
pub struct Samples {
    shared: Arc<Shared>,
    /// Read where it's asked for: nowhere to run a thread (a browser).
    here: Option<Reader>,
}

/// The files open, each read on from where it was.
struct Reader {
    store: MediaStoreRef,
    open: HashMap<MediaId, Option<Box<dyn Frames>>>,
}

impl Reader {
    fn new(store: MediaStoreRef) -> Reader {
        Reader {
            store,
            open: HashMap::new(),
        }
    }

    /// The tile there, and how long its recording is, s.
    fn read(&mut self, (id, n): &Place) -> (Option<Tile>, Option<f64>) {
        // A file that can't be read is drawn from its peaks: the item says it's offline.
        let Some(frames) = self
            .open
            .entry(id.clone())
            .or_insert_with(|| self.store.read(id.clone()).ok())
            .as_mut()
        else {
            return (None, None);
        };
        let length = (frames.rate() > 0).then(|| frames.frames() as f64 / f64::from(frames.rate()));
        (Reader::tile(frames.as_mut(), *n), length)
    }

    fn tile(frames: &mut dyn Frames, n: u64) -> Option<Tile> {
        let from = n * TILE;
        let count = frames.frames().saturating_sub(from).min(TILE) as usize;
        let channels = frames.channels().max(1);
        if count == 0 {
            return None;
        }
        let mut samples = vec![0.0f32; count * channels];
        let read = frames.read(from, &mut samples);
        samples.truncate(read * channels);
        Some(Tile {
            channels,
            samples: samples.into(),
        })
    }
}

impl Samples {
    #[must_use]
    pub fn new(store: MediaStoreRef) -> Samples {
        let shared = Arc::new(Shared::default());
        let started = {
            let (shared, store) = (shared.clone(), store.clone());
            std::thread::Builder::new().name("audio-editor-samples".into()).spawn(move || {
                let mut reader = Reader::new(store);
                while let Some(place) = shared.next() {
                    let (tile, length) = reader.read(&place);
                    shared.keep(place, tile, length);
                }
            })
        };
        let here = started.is_err().then(|| Reader::new(store));
        Samples { shared, here }
    }

    /// Counts up as tiles arrive.
    #[must_use]
    pub fn arrived(&self) -> u64 {
        self.shared.arrived.load(Ordering::Relaxed)
    }

    /// Tile `n` of `id`: `Err` while it's on its way (now asked for),
    /// `Ok(None)` past the recording's end.
    pub fn tile(&mut self, id: &MediaId, n: u64) -> Result<Option<Tile>, Waiting> {
        let place = (id.clone(), n);
        let mut shelf = self.shared.shelf();
        if let Some(tile) = shelf.tiles.get(&place) {
            return Ok(tile.clone());
        }
        if let Some(reader) = &mut self.here {
            drop(shelf);
            let (tile, length) = reader.read(&place);
            self.shared.keep(place, tile.clone(), length);
            return Ok(tile);
        }
        if shelf.reading.as_ref() != Some(&place) && !shelf.wanted.contains(&place) {
            if shelf.wanted.len() >= WAITING {
                shelf.wanted.pop_front();
            }
            shelf.wanted.push_back(place);
            drop(shelf);
            self.shared.woken.notify_one();
        }
        Err(Waiting)
    }

    /// How long `id` is, s: `Err` while it's on its way (its first tile
    /// says), `Ok(None)` when it can't be read.
    pub fn length(&mut self, id: &MediaId) -> Result<Option<f64>, Waiting> {
        let known = |samples: &Samples| samples.shared.shelf().lengths.get(id).copied();
        if let Some(length) = known(self) {
            return Ok(length);
        }
        self.tile(id, 0)?;
        known(self).ok_or(Waiting)
    }
}

/// Asked for, not here yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting;

impl Drop for Samples {
    fn drop(&mut self) {
        self.shared.shelf().closed = true;
        self.shared.woken.notify_all();
    }
}
