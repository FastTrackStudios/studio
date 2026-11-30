//! A tempo-mapped song played to a static click: the original tempo map's
//! beats, heard at one tempo.
//!
//! A song recorded live drifts (a tempo point a bar, the map following the
//! band); a set played to a click wants every song at the setlist's BPM.
//! Conforming moves nothing in the song: the playhead stays in the song's
//! own time — its items, markers, regions and lyrics where they were — and
//! runs through it at the speed that makes each of its beats last `60 / bpm`
//! seconds: `bpm / tempo_here` (times the practice speed). Each item keeps
//! its pitch through the warp voices; the click, counted off the song's
//! beats, falls on the static grid. Switched off, the song plays at its own
//! tempo again.
//!
//! [`Conform::block_rate`] is the one place the speed is worked out: the
//! transport takes a block's from it (`TransportShared::begin_block`), and
//! the render ahead its chunks' (`ahead::Course`), so the two agree on where
//! every block lands.
//!
//! A map is [`register`]ed once and named by a small id ever after
//! ([`get`]): the audio thread looks it up with no lock and no reference
//! count, and none is ever freed under it (maps are never dropped; there
//! are at most [`MAX_MAPS`] in a run of the engine — a switch makes one).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The most maps one run of the engine registers.
pub const MAX_MAPS: usize = 4096;

static MAPS: [OnceLock<Conform>; MAX_MAPS] = [const { OnceLock::new() }; MAX_MAPS];
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Keeps `conform` for good and names it: an id from 1 (`None` once
/// [`MAX_MAPS`] are taken).
pub fn register(conform: Conform) -> Option<u32> {
    let slot = NEXT.fetch_add(1, Ordering::AcqRel);
    let cell = MAPS.get(slot)?;
    cell.set(conform).ok()?;
    u32::try_from(slot + 1).ok()
}

/// The map named `id` (0: none). Lock-free: for the audio thread.
#[must_use]
pub fn get(id: u32) -> Option<&'static Conform> {
    let slot = usize::try_from(id).ok()?.checked_sub(1)?;
    MAPS.get(slot)?.get()
}

/// One stretch of the song at one tempo: from `start` (output-rate
/// samples, the song's time) and `start_beat` on, `bpm`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub start_beat: f64,
    pub bpm: f64,
}

/// The song's tempo map, and the click it is played to.
#[derive(Clone, Debug, PartialEq)]
pub struct Conform {
    /// The click: beats per minute of real time.
    pub bpm: f64,
    /// In order, the first at sample 0.
    segments: Vec<Segment>,
    sample_rate: f64,
}

impl Conform {
    /// The map from its segments `(start_seconds, start_beat, bpm)` (the
    /// render snapshot's `TempoMap::segments`), played at `bpm`. `None`
    /// without a positive click, a sample rate or a segment.
    #[must_use]
    pub fn new(
        bpm: f64,
        segments: impl IntoIterator<Item = (f64, f64, f64)>,
        sample_rate: u32,
    ) -> Option<Self> {
        let sr = f64::from(sample_rate);
        let mut segments: Vec<Segment> = segments
            .into_iter()
            .filter(|(_, _, tempo)| *tempo > 0.0)
            .map(|(seconds, beat, tempo)| Segment {
                start: seconds * sr,
                start_beat: beat,
                bpm: tempo,
            })
            .collect();
        segments.sort_by(|a, b| a.start.total_cmp(&b.start));
        let first = segments.first()?;
        if first.start > 0.0 {
            let seed = Segment {
                start: 0.0,
                start_beat: first.start_beat - first.start / sr * first.bpm / 60.0,
                bpm: first.bpm,
            };
            segments.insert(0, seed);
        }
        (bpm > 0.0 && sr > 0.0).then_some(Self {
            bpm,
            segments,
            sample_rate: sr,
        })
    }

    /// The song's tempo at sample `at`.
    #[must_use]
    pub fn tempo_at(&self, at: f64) -> f64 {
        self.segment_at(at).bpm
    }

    fn segment_at(&self, at: f64) -> Segment {
        let i = self.segments.partition_point(|s| s.start <= at);
        self.segments[i.saturating_sub(1)]
    }

    fn segment_of_beat(&self, beat: f64) -> Segment {
        let i = self.segments.partition_point(|s| s.start_beat <= beat);
        self.segments[i.saturating_sub(1)]
    }

    /// The beat at sample `at`.
    #[must_use]
    pub fn beat_at(&self, at: f64) -> f64 {
        let s = self.segment_at(at);
        s.start_beat + (at - s.start) / self.sample_rate * s.bpm / 60.0
    }

    /// The sample beat `beat` falls on.
    #[must_use]
    pub fn sample_of(&self, beat: f64) -> f64 {
        let s = self.segment_of_beat(beat);
        s.start + (beat - s.start_beat) * 60.0 / s.bpm * self.sample_rate
    }

    /// The speed (song samples per output frame) of a block of `frames`
    /// from sample `at`, at practice speed `playrate`: whatever lands the
    /// block's end on the beat the click has reached by then. Within one
    /// tempo it is `playrate × bpm / tempo`; a block across a tempo point
    /// takes the blend that ends it exactly.
    #[must_use]
    pub fn block_rate(&self, at: f64, frames: usize, playrate: f64) -> f64 {
        if frames == 0 {
            return playrate * self.bpm / self.tempo_at(at);
        }
        let n = frames as f64;
        let beats = n / self.sample_rate * playrate * self.bpm / 60.0;
        let i = self.segments.partition_point(|s| s.start <= at);
        let start = self.segments[i.saturating_sub(1)];
        let end_beat = self.beat_at(at) + beats;
        // Within the segment: the closed form, so a run of blocks at one
        // tempo has one speed to the last bit.
        let next_beat = self.segments.get(i).map_or(f64::INFINITY, |s| s.start_beat);
        if end_beat <= next_beat {
            return playrate * self.bpm / start.bpm;
        }
        (self.sample_of(end_beat) - at) / n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    /// 120 BPM for 4 s (8 beats), then 100.
    fn map() -> Conform {
        Conform::new(110.0, [(0.0, 0.0, 120.0), (4.0, 8.0, 100.0)], SR).expect("a map")
    }

    #[test]
    fn each_tempo_plays_at_the_click_over_it() {
        let c = map();
        assert!((c.block_rate(0.0, 128, 1.0) - 110.0 / 120.0).abs() < 1e-12);
        assert!((c.block_rate(5.0 * 48_000.0, 128, 1.0) - 1.1).abs() < 1e-12);
        // And the practice speed on top.
        assert!((c.block_rate(0.0, 128, 0.5) - 0.5 * 110.0 / 120.0).abs() < 1e-12);
    }

    #[test]
    fn the_click_lands_on_every_beat_block_after_block() {
        // Play it block by block as the transport does: beat k is heard
        // k × 60/110 s after the start, to a fraction of a sample, across
        // the tempo point too.
        let c = map();
        let (mut at, mut frames) = (0.0_f64, 0_usize);
        let mut worst = 0.0_f64;
        while at < 8.0 * 48_000.0 {
            let rate = c.block_rate(at, 128, 1.0);
            at += 128.0 * rate;
            frames += 128;
            let heard = frames as f64 / 48_000.0 * 110.0 / 60.0;
            worst = worst.max((c.beat_at(at) - heard).abs());
        }
        assert!(
            worst * 60.0 / 110.0 * 48_000.0 < 1e-6,
            "off by {worst} beats"
        );
    }

    #[test]
    fn a_map_that_starts_late_is_seeded_from_zero() {
        let c = Conform::new(90.0, [(2.0, 4.0, 120.0)], SR).expect("a map");
        assert!(c.beat_at(0.0).abs() < 1e-12);
        assert!((c.sample_of(4.0) - 2.0 * 48_000.0).abs() < 1e-6);
    }
}
