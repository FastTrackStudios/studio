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
    /// It starts again where it ends, as often as it's played on.
    looped: bool,
    store: PeakStoreRef,
    peaks: RefCell<Option<Arc<MediaPeaks>>>,
    samples: Option<Rc<RefCell<Samples>>>,
}

/// How low and high a stretch goes.
type Reach = (f32, f32);

/// Seconds of a recording, from and until.
type Stretch = (f64, f64);

/// What a recording `long` seconds long plays from `from` until `until`
/// when it starts again at its end: one stretch of it, or its end and then
/// its start. Longer than all of it, all of it.
fn lapped((from, until): Stretch, long: f64) -> (Stretch, Option<Stretch>) {
    let wide = until - from;
    if wide >= long {
        return ((0.0, long), None);
    }
    // One a hair before the start rounds to the very end: that's the start.
    let start = Some(from.rem_euclid(long)).filter(|start| *start < long).unwrap_or(0.0);
    let end = start + wide;
    if end <= long {
        ((start, end), None)
    } else {
        ((start, long), Some((0.0, end - long)))
    }
}

const NOWHERE: Reach = (f32::INFINITY, f32::NEG_INFINITY);

fn wider(a: Reach, b: Reach) -> Reach {
    (a.0.min(b.0), a.1.max(b.1))
}

impl Recording {
    #[must_use]
    pub fn new(id: MediaId, channels: ChannelMode, looped: bool, store: PeakStoreRef, samples: Option<Rc<RefCell<Samples>>>) -> Recording {
        Recording {
            id,
            channels,
            looped,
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

    /// How long it is, s, and whether that's exact: its peaks say to a
    /// window, which laps would add up.
    fn length(&self, peaks: &MediaPeaks) -> (f64, bool) {
        let read = self.samples.as_ref().map(|samples| samples.borrow_mut().length(&self.id));
        if let Some(Ok(Some(length))) = read {
            return (length, true);
        }
        let frames = peaks
            .levels
            .iter()
            .map(|level| level.count() as f64 * f64::from(level.samples_per_peak))
            .fold(f64::INFINITY, f64::min);
        let length = if frames.is_finite() {
            frames / f64::from(peaks.rate.max(1))
        } else {
            0.0
        };
        // One that can't be read never says more; one on its way will.
        (length, !matches!(read, Some(Err(_))))
    }

    /// How low and high frames `from` until `until` go: from its samples
    /// when `fine`, `read` said rough when they aren't here.
    fn reach(&self, peaks: &MediaPeaks, (from, until): Stretch, fine: bool, read: &mut Read) -> Reach {
        let sampled = if fine {
            // One missing: the rest of these are too, or soon will be.
            let sampled = if *read == Read::Whole { self.sampled(from, until) } else { None };
            if sampled.is_none() {
                *read = Read::Rough;
            }
            sampled
        } else {
            None
        };
        // Nothing sampled there (past its end, a file that can't be read): its peaks.
        sampled
            .filter(|reach| reach.0 <= reach.1)
            .unwrap_or_else(|| self.peaked(peaks, from, until))
    }

    /// Each of `out`, over the seconds of the recording `covers` gives it,
    /// as if it never ended when it's looped.
    fn fill(&self, out: &mut [Reach], covers: impl Fn(usize) -> Stretch) -> Read {
        let Some(peaks) = self.peaks() else { return Read::Nothing };
        let rate = f64::from(peaks.rate);
        let finest = peaks
            .levels
            .iter()
            .map(|level| level.samples_per_peak)
            .min()
            .map_or(f64::INFINITY, f64::from);
        // An empty one has nothing to start again.
        let lap = self.looped.then(|| self.length(&peaks)).filter(|(long, _)| *long * rate >= 1.0);
        let parts = |stretch: Stretch| lap.map_or((stretch, None), |(long, _)| lapped(stretch, long));
        let mut read = Read::Whole;
        for (column, out) in out.iter_mut().enumerate() {
            let stretch = covers(column);
            let fine = (stretch.1 - stretch.0) * rate < finest && self.samples.is_some();
            let (first, rest) = parts(stretch);
            let reach = std::iter::once(first)
                .chain(rest)
                .map(|(from, until)| self.reach(&peaks, (from * rate, until * rate), fine, &mut read))
                .fold(NOWHERE, wider);
            *out = if reach.0 > reach.1 { (0.0, 0.0) } else { reach };
        }
        if read == Read::Rough {
            let (a, b) = (covers(0), covers(out.len().saturating_sub(1)));
            let (first, rest) = parts((a.0.min(b.0), a.1.max(b.1)));
            for (from, until) in std::iter::once(first).chain(rest) {
                self.ask_ahead(from * rate, until * rate);
            }
        }
        // Its laps are a little off until its length is known.
        if lap.is_some_and(|(_, exact)| !exact) { Read::Rough } else { read }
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
        key_of((&self.id.0, self.channels as u8, self.looped))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What each of `count` columns `step` wide covers of a recording a
    /// second long, the first at `from`.
    fn columns(from: f64, step: f64, count: usize) -> Vec<(Stretch, Option<Stretch>)> {
        (0..count)
            .map(|column| lapped((from + column as f64 * step, from + (column + 1) as f64 * step), 1.0))
            .collect()
    }

    #[test]
    fn a_looped_recordings_columns_start_again_at_its_end() {
        assert_eq!(
            columns(0.5, 0.25, 6),
            [
                ((0.5, 0.75), None),
                ((0.75, 1.0), None),
                ((0.0, 0.25), None),
                ((0.25, 0.5), None),
                ((0.5, 0.75), None),
                ((0.75, 1.0), None)
            ]
        );
        // Laps on, and before its start.
        assert_eq!(columns(7.25, 0.5, 1), [((0.25, 0.75), None)]);
        assert_eq!(columns(-0.25, 0.25, 2), [((0.75, 1.0), None), ((0.0, 0.25), None)]);
    }

    #[test]
    fn a_column_over_the_seam_is_its_end_and_its_start() {
        assert_eq!(
            columns(0.875, 0.25, 2),
            [((0.875, 1.0), Some((0.0, 0.125))), ((0.125, 0.375), None)]
        );
        assert_eq!(columns(2.75, 0.5, 1), [((0.75, 1.0), Some((0.0, 0.25)))]);
    }

    #[test]
    fn a_column_wider_than_the_recording_is_all_of_it() {
        assert_eq!(columns(0.25, 1.0, 1), [((0.0, 1.0), None)]);
        assert_eq!(columns(5.5, 40.0, 1), [((0.0, 1.0), None)]);
    }

    #[test]
    fn a_hair_before_the_start_is_the_start() {
        assert_eq!(lapped((-1e-18, 0.25), 1.0).0.0, 0.0);
    }
}
