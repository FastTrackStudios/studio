//! Samples of the recordings on show: what a waveform is drawn from below
//! its finest peaks.

use std::collections::HashMap;
use std::sync::Arc;

use media::{Frames, MediaId, MediaStore as _, MediaStoreRef};

use crate::shelf::{Shelf, Waiting};

/// Frames a tile.
pub const TILE: u64 = 32_768;
/// Samples kept in all, every tile's channels counted: 64 MB.
const KEPT: usize = 16 << 20;

/// One stretch of a recording: frame by frame, channel by channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub channels: usize,
    pub samples: Arc<[f32]>,
}

/// A tile (none: nothing there to read), and how long its recording is, s
/// (none: it can't be read).
type Read = (Option<Tile>, Option<f64>);

/// The recordings open, each read on from where it was.
pub(crate) struct Files {
    store: MediaStoreRef,
    open: HashMap<MediaId, Option<Box<dyn Frames>>>,
}

impl Files {
    pub(crate) fn new(store: MediaStoreRef) -> Files {
        Files {
            store,
            open: HashMap::new(),
        }
    }

    /// `id`; none, it can't be read: it's drawn from its peaks, and the item
    /// says it's offline.
    pub(crate) fn of(&mut self, id: &MediaId) -> Option<&mut dyn Frames> {
        let open = self.open.entry(id.clone()).or_insert_with(|| self.store.read(id.clone()).ok());
        match open {
            Some(frames) => Some(frames.as_mut()),
            None => None,
        }
    }
}

fn read(files: &mut Files, (id, n): &(MediaId, u64)) -> Read {
    let Some(frames) = files.of(id) else { return (None, None) };
    let length = (frames.rate() > 0).then(|| frames.frames() as f64 / f64::from(frames.rate()));
    (tile(frames, *n), length)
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

/// Reads tiles from its store, each asked for once.
pub struct Samples {
    tiles: Shelf<(MediaId, u64), Read>,
    /// How long each recording read from is.
    lengths: HashMap<MediaId, Option<f64>>,
}

impl Samples {
    #[must_use]
    pub fn new(store: MediaStoreRef) -> Samples {
        let size = |(tile, _): &Read| tile.as_ref().map_or(0, |tile| tile.samples.len());
        let reader = move || {
            let mut files = Files::new(store.clone());
            move |place: &(MediaId, u64)| read(&mut files, place)
        };
        Samples {
            tiles: Shelf::new("audio-editor-samples", KEPT, size, reader),
            lengths: HashMap::new(),
        }
    }

    /// Counts up as tiles arrive.
    #[must_use]
    pub fn arrived(&self) -> u64 {
        self.tiles.arrived()
    }

    /// Tile `n` of `id`: `Err` while it's on its way (now asked for),
    /// `Ok(None)` past the recording's end.
    pub fn tile(&mut self, id: &MediaId, n: u64) -> Result<Option<Tile>, Waiting> {
        let (tile, length) = self.tiles.get(&(id.clone(), n))?;
        if self.lengths.get(id) != Some(&length) {
            self.lengths.insert(id.clone(), length);
        }
        Ok(tile)
    }

    /// How long `id` is, s: `Err` while it's on its way (its first tile
    /// says), `Ok(None)` when it can't be read.
    pub fn length(&mut self, id: &MediaId) -> Result<Option<f64>, Waiting> {
        if let Some(length) = self.lengths.get(id) {
            return Ok(*length);
        }
        self.tile(id, 0)?;
        self.lengths.get(id).copied().ok_or(Waiting)
    }
}
