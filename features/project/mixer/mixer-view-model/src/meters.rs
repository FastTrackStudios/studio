//! How the screens' meters move: how often they are read ([`Pace`], at the
//! meter update rate, REAPER's "meter update frequency") and how a level
//! falls between readings ([`fall`], [`shown`]), so a meter read sixty
//! times a second rises at once and falls smoothly back to rest.
//!
//! The engine's meter gives each block's peak, which jumps from block to
//! block and drops to nothing the block the sound stops. What a meter shows
//! rises with the reading and falls at [`FALL_DB_PER_S`], and below
//! [`REST_DB`] it is silence: a meter that fell there is at rest, and
//! stops changing (nothing is drawn again for it).

use std::ops::RangeInclusive;

use mixer::{Levels, StripId};

/// The meter update rate a window starts at, Hz (REAPER's default is
/// lower; a meter at the display's rate looks continuous).
pub const DEFAULT_HZ: u32 = 60;

/// The rates Settings lets a window read its meters at, Hz.
pub const HZ: RangeInclusive<u32> = 15..=120;

/// The rates Settings offers, Hz.
pub const HZ_CHOICES: [u32; 5] = [15, 30, 60, 90, 120];

/// How fast a meter falls once its reading drops, dB a second: from full
/// scale to rest in about two and a half seconds.
pub const FALL_DB_PER_S: f32 = 24.0;

/// A level under this is shown as silence, dB: under the meters' scale
/// (`level-scale`, −56 dB at its foot), so falling past it shows no jump.
pub const REST_DB: f32 = -60.0;

/// How early a reading may come and still be on time, ms (a quarter of
/// the period, if that's less): frames come a little early or late, and a
/// reading put off for being a hair early would wait a whole frame more
/// (60 Hz on a 60 Hz window read at 30).
const EARLY_MS: f64 = 4.0;

/// `hz` as a rate Settings allows: the nearest of [`HZ`].
#[must_use]
pub fn rate(hz: u32) -> u32 {
    hz.clamp(*HZ.start(), *HZ.end())
}

/// When the meters are next read: once a period of the meter update rate,
/// on the frames the window ticks (never more than once a frame), keeping
/// to the rate's own grid so a rate the window's frames divide is met
/// exactly.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pace {
    /// When the next reading is due, ms on the window's clock; none before
    /// the first.
    next: Option<f64>,
}

impl Pace {
    /// Whether a reading is due at `now` (ms) at `hz`; when it is, the next
    /// is due a period later (or a period from now, after a pause longer
    /// than a period).
    pub fn due(&mut self, now: f64, hz: u32) -> bool {
        let period = 1_000.0 / f64::from(rate(hz));
        match self.next {
            Some(next) if now + EARLY_MS.min(period / 4.0) < next => false,
            Some(next) if now - next < period => {
                self.next = Some(next + period);
                true
            }
            _ => {
                self.next = Some(now + period);
                true
            }
        }
    }
}

/// A level shown `seconds` after it was `before`, when the meter now reads
/// `read`: the reading when it's as loud, else `before` fallen at
/// [`FALL_DB_PER_S`] (but never under the reading); silence under
/// [`REST_DB`]. Linear amplitude, as the engine measures it.
#[must_use]
pub fn fall(before: f32, read: f32, seconds: f64) -> f32 {
    let rest = db_to_gain(REST_DB);
    if read >= before {
        return if read < rest { 0.0 } else { read };
    }
    let fallen = before * db_to_gain(-FALL_DB_PER_S * seconds as f32);
    let shown = fallen.max(read);
    if shown < rest { 0.0 } else { shown }
}

/// A strip's levels as its meter shows them, `seconds` after `before` was
/// shown, when its meter now reads `read`: peaks and RMS [`fall`]; the
/// hold, the clips and loudness are as read (the engine keeps the hold's
/// own fall).
#[must_use]
pub fn shown(before: &Levels, read: &Levels, seconds: f64) -> Levels {
    Levels {
        peak_left: fall(before.peak_left, read.peak_left, seconds),
        peak_right: fall(before.peak_right, read.peak_right, seconds),
        rms_left: fall(before.rms_left, read.rms_left, seconds),
        rms_right: fall(before.rms_right, read.rms_right, seconds),
        ..*read
    }
}

/// Every strip's levels as shown, `seconds` after `before` was shown: each
/// strip from its own last shown levels (a strip new to the reading starts
/// from silence).
#[must_use]
pub fn shown_all(before: &[(StripId, Levels)], read: &[(StripId, Levels)], seconds: f64) -> Vec<(StripId, Levels)> {
    read.iter()
        .enumerate()
        .map(|(n, (id, now))| {
            // In the same order as last time, almost always: looked up only when not.
            let last = match before.get(n) {
                Some((same, last)) if same == id => Some(last),
                _ => before.iter().find(|(other, _)| other == id).map(|(_, last)| last),
            };
            (
                *id,
                last.map_or_else(|| shown(&Levels::default(), now, seconds), |last| shown(last, now, seconds)),
            )
        })
        .collect()
}

fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}
