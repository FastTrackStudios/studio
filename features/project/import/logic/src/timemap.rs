//! Ticks to seconds and to bars, through the song's tempo and meter maps.
//!
//! Ported from LogicProFormatWriter's `TimeMap` (see the crate's `NOTICE`),
//! with its conventions: bar 1, beat 1 is tick 0; a beat is one denominator
//! note (a 3/4 bar holds three quarter notes, a 6/8 bar six eighths); meter
//! changes fall on bar lines.

use std::collections::BTreeMap;

use crate::timeline::{MeterPoint, PPQ, TempoPoint};

/// Ticks in a whole note.
const WHOLE: f64 = 4.0 * PPQ as f64;

/// A tempo segment: where it starts, its tempo, and the seconds elapsed by then.
#[derive(Debug, Clone, Copy)]
struct TempoSegment {
    tick: i64,
    bpm: f64,
    seconds: f64,
}

/// A meter segment: where it starts, its signature, and the bar number it starts at.
#[derive(Debug, Clone, Copy)]
struct MeterSegment {
    tick: i64,
    numerator: u8,
    denominator: u32,
    bar: f64,
}

/// The song's clock: tempo and meter maps, normalised the way Logic holds
/// them (sorted, the last of two at one tick wins, a point at tick 0).
#[derive(Debug, Clone)]
pub struct TimeMap {
    tempos: Vec<TempoSegment>,
    meters: Vec<MeterSegment>,
}

impl TimeMap {
    /// The clock of these maps. An empty tempo map is 120 bpm, an empty meter map 4/4.
    #[must_use]
    pub fn new(tempo_map: &[TempoPoint], meter_map: &[MeterPoint]) -> Self {
        let mut tempo: BTreeMap<i64, f64> = tempo_map.iter().map(|p| (p.tick, p.bpm)).collect();
        let first = tempo.values().next().copied().unwrap_or(120.0);
        tempo.entry(0).or_insert(first);
        let mut tempos = Vec::with_capacity(tempo.len());
        let mut seconds = 0.0;
        let mut previous: Option<(i64, f64)> = None;
        for (&tick, &bpm) in &tempo {
            if let Some((prev_tick, prev_bpm)) = previous {
                seconds += ((tick - prev_tick) as f64 / f64::from(PPQ)) * (60.0 / prev_bpm);
            }
            tempos.push(TempoSegment { tick, bpm, seconds });
            previous = Some((tick, bpm));
        }

        let mut meter: BTreeMap<i64, (u8, u32)> = meter_map.iter().map(|p| (p.tick, (p.numerator, p.denominator))).collect();
        let first = meter.values().next().copied().unwrap_or((4, 4));
        meter.entry(0).or_insert(first);
        let mut meters: Vec<MeterSegment> = Vec::with_capacity(meter.len());
        let mut bar = 1.0;
        for (&tick, &(numerator, denominator)) in &meter {
            if let Some(prev) = meters.last() {
                bar += (tick - prev.tick) as f64 / (f64::from(prev.numerator) * WHOLE / f64::from(prev.denominator));
            }
            meters.push(MeterSegment {
                tick,
                numerator,
                denominator,
                bar,
            });
        }
        Self { tempos, meters }
    }

    /// Seconds from bar 1 to `tick`, honouring the tempo map.
    #[must_use]
    pub fn tick_to_seconds(&self, tick: i64) -> f64 {
        if tick <= 0 {
            return 0.0;
        }
        let seg = self.tempos.iter().rev().find(|s| s.tick <= tick).unwrap_or(&self.tempos[0]);
        seg.seconds + ((tick - seg.tick) as f64 / f64::from(PPQ)) * (60.0 / seg.bpm)
    }

    /// The bar (1-based) and beat (1-based, fractional) `tick` falls on.
    #[must_use]
    pub fn tick_to_bar_beat(&self, tick: i64) -> (i64, f64) {
        if tick <= 0 {
            return (1, 1.0);
        }
        let seg = self.meters.iter().rev().find(|s| s.tick <= tick).unwrap_or(&self.meters[0]);
        let per_bar = f64::from(seg.numerator) * WHOLE / f64::from(seg.denominator);
        let per_beat = WHOLE / f64::from(seg.denominator);
        let off = (tick - seg.tick) as f64;
        let bars = (off / per_bar).floor();
        (seg.bar.round() as i64 + bars as i64, 1.0 + (off - bars * per_bar) / per_beat)
    }
}
