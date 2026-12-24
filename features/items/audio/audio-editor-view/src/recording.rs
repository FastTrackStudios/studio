//! A recording as the waveform the canvas draws: its peaks, and its
//! samples once a column is narrower than the finest of them.

use std::cell::RefCell;
use std::hash::Hasher as _;
use std::rc::Rc;
use std::sync::Arc;

use audio_editor_canvas::{Read, Trace};
use audio_item::{ChannelMode, warp::Warp};
use media::{MediaId, MediaPeaks, PeakStore as _, PeakStoreRef};

use crate::samples::{Samples, TILE};

/// Assumed until a recording's peaks say.
const RATE: f64 = 48_000.0;

fn key_of(parts: impl std::hash::Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// One recording, heard as an item's channels say.
pub struct Recording {
    id: MediaId,
    channels: ChannelMode,
    store: PeakStoreRef,
    peaks: RefCell<Option<Arc<MediaPeaks>>>,
    samples: Option<Rc<RefCell<Samples>>>,
}

/// How low and high a stretch goes.
type Reach = (f32, f32);

const NOWHERE: Reach = (f32::INFINITY, f32::NEG_INFINITY);

fn wider(a: Reach, b: Reach) -> Reach {
    (a.0.min(b.0), a.1.max(b.1))
}

impl Recording {
    #[must_use]
    pub fn new(id: MediaId, channels: ChannelMode, store: PeakStoreRef, samples: Option<Rc<RefCell<Samples>>>) -> Recording {
        Recording {
            id,
            channels,
            store,
            peaks: RefCell::new(None),
            samples,
        }
    }

    fn peaks(&self) -> Option<Arc<MediaPeaks>> {
        let mut held = self.peaks.borrow_mut();
        if held.is_none() {
            *held = self.store.peaks(self.id.clone());
        }
        held.clone()
    }

    /// Which of a recording's `count` channels are heard.
    fn heard(&self, count: usize) -> std::ops::Range<usize> {
        match self.channels {
            ChannelMode::Normal | ChannelMode::Mono => 0..count,
            ChannelMode::Left => 0..count.min(1),
            ChannelMode::Right => count.min(2).saturating_sub(1)..count.min(2),
        }
    }

    /// The samples from frame `from` up to `until`; none while they're on
    /// their way.
    fn sampled(&self, from: f64, until: f64) -> Option<Reach> {
        let mut samples = self.samples.as_ref()?.borrow_mut();
        let first = from.floor().max(0.0) as u64;
        let last = (until.ceil().max(0.0) as u64).max(first + 1);
        let mut reach = NOWHERE;
        for n in first / TILE..=(last - 1) / TILE {
            let Ok(tile) = samples.tile(&self.id, n) else { return None };
            let Some(tile) = tile else { continue };
            let start = n * TILE;
            let held = (tile.samples.len() / tile.channels) as u64;
            for frame in first.max(start)..last.min(start + held) {
                let at = (frame - start) as usize * tile.channels;
                for channel in self.heard(tile.channels) {
                    let sample = tile.samples[at + channel];
                    reach = wider(reach, (sample, sample));
                }
            }
        }
        Some(reach)
    }

    fn peaked(&self, peaks: &MediaPeaks, from: f64, until: f64) -> Reach {
        let Some(level) = peaks.level_for(until - from) else {
            return NOWHERE;
        };
        let window = f64::from(level.samples_per_peak);
        let first = (from / window).floor().max(0.0) as usize;
        let last = ((until / window).ceil().max(0.0) as usize).max(first + 1).min(level.count());
        let mut reach = NOWHERE;
        for peak in first..last {
            for channel in self.heard(usize::from(level.channels)) {
                let (high, low) = level.pair(channel, peak);
                reach = wider(reach, (low, high));
            }
        }
        reach
    }

    /// How high all but the loudest fiftieth of its quarter seconds go, so
    /// one stick click doesn't make the rest small.
    fn loudness(&self) -> Option<f32> {
        let peaks = self.peaks()?;
        let level = peaks.level_for(f64::from(peaks.rate) / 4.0)?;
        let mut highs: Vec<f32> = (0..level.count())
            .map(|peak| {
                self.heard(usize::from(level.channels))
                    .map(|channel| level.pair(channel, peak))
                    .fold(0.0, |most: f32, (high, low)| most.max(high.abs()).max(low.abs()))
            })
            .collect();
        highs.sort_by(f32::total_cmp);
        highs.get((highs.len() * 49 / 50).min(highs.len().saturating_sub(1))).copied()
    }

    /// Each of `out`, over the seconds of the recording `covers` gives it.
    fn fill(&self, out: &mut [Reach], covers: impl Fn(usize) -> (f64, f64)) -> Read {
        let Some(peaks) = self.peaks() else { return Read::Nothing };
        let rate = f64::from(peaks.rate);
        let finest = peaks
            .levels
            .iter()
            .map(|level| level.samples_per_peak)
            .min()
            .map_or(f64::INFINITY, f64::from);
        let mut read = Read::Whole;
        for (column, out) in out.iter_mut().enumerate() {
            let (from, until) = covers(column);
            let (from, until) = (from * rate, until * rate);
            let fine = if until - from < finest && self.samples.is_some() {
                // One missing: the rest of these are too, or soon will be.
                let sampled = if read == Read::Whole { self.sampled(from, until) } else { None };
                if sampled.is_none() {
                    read = Read::Rough;
                }
                sampled
            } else {
                None
            };
            // Nothing sampled there (past its end, a file that can't be read): its peaks.
            let reach = fine
                .filter(|reach| reach.0 <= reach.1)
                .unwrap_or_else(|| self.peaked(&peaks, from, until));
            *out = if reach.0 > reach.1 { (0.0, 0.0) } else { reach };
        }
        if read == Read::Rough {
            self.ask_ahead(covers(0).0 * rate, covers(out.len().saturating_sub(1)).1 * rate);
        }
        read
    }

    /// Every tile from frame `from` to `until`, asked for.
    fn ask_ahead(&self, from: f64, until: f64) {
        let Some(samples) = &self.samples else { return };
        let mut samples = samples.borrow_mut();
        let (a, b) = (from.min(until).max(0.0) as u64 / TILE, from.max(until).max(0.0) as u64 / TILE);
        for n in a..=b {
            // Only asked for: it's drawn when it's here.
            let _ = samples.tile(&self.id, n);
        }
    }
}

impl Trace for Recording {
    fn key(&self) -> u64 {
        key_of((&self.id.0, self.channels as u8))
    }

    fn sample(&self) -> f64 {
        self.peaks
            .borrow()
            .as_ref()
            .map_or(1.0 / RATE, |peaks| 1.0 / f64::from(peaks.rate.max(1)))
    }

    fn columns(&self, from: f64, step: f64, out: &mut [Reach]) -> Read {
        self.fill(out, |column| (from + column as f64 * step, from + (column + 1) as f64 * step))
    }

    fn loudness(&self) -> Option<f32> {
        Recording::loudness(self)
    }
}

/// A recording as an item with stretch markers, or one played backwards,
/// plays it: over the item's own seconds.
pub struct Warped {
    pub recording: Rc<Recording>,
    pub warp: Warp,
}

impl Trace for Warped {
    fn key(&self) -> u64 {
        let markers: Vec<[u64; 3]> = self
            .warp
            .markers
            .iter()
            .map(|marker| [marker.position, marker.source, marker.slope].map(f64::to_bits))
            .collect();
        key_of((
            self.recording.key(),
            self.warp.offset.to_bits(),
            self.warp.rate.to_bits(),
            markers,
            self.warp.reversed.map(f64::to_bits),
        ))
    }

    fn sample(&self) -> f64 {
        self.recording.sample()
    }

    fn columns(&self, from: f64, step: f64, out: &mut [Reach]) -> Read {
        self.recording.fill(out, |column| self.warp.span(from + column as f64 * step, step))
    }

    fn loudness(&self) -> Option<f32> {
        self.recording.loudness()
    }
}
