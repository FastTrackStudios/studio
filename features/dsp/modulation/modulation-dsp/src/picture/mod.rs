//! What a circuit moves, as a window draws it: each voice's delay, pitch,
//! comb, gain or filter over the cycles that fit the window, on the circuit's
//! own scale.
//!
//! Computed, not run: the shapes, swings and gains are the functions the
//! engines call themselves ([`crate::chorus::classic`]'s sweep and taps,
//! [`legacy_depth`], the tremolo's accent, the wah's curve), and the tests
//! hold the whole against engines that play. What the tape adds of its own
//! (wow and flutter, at most 0.45 ms) isn't drawn.

pub mod response;
pub mod voice;
pub mod window;

use dsp_core::modulation::modulator::groove_warp;
use modulation::profiles::{Circuit, Profile};
use modulation::{EffectType, TremMode, WahSource};

pub use self::voice::Voice;
pub use self::window::{Scale, Window};
pub use crate::chorus::engine::Moment;
use crate::phaser;
use crate::profiles::{Controls, Settings};
use crate::trem::chain::{FEEL_SECONDS, accent_scale};
use crate::wah::filter::WahFilter;

/// The most lines a picture has: four voices a side.
pub const LINES: usize = 8;

/// Which side of the sound a line is, which decides its place among
/// [`LINES`] and its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The left, the middle, or the lows of a harmonic tremolo.
    First,
    /// The right, or the highs.
    Second,
}

/// A profile with its controls, to be drawn.
#[derive(Debug, Clone)]
pub struct Picture {
    pub settings: Settings,
    /// How often the movement comes round, Hz.
    pub rate_hz: f64,
    /// What `settings.feel` puts the beat ahead by, in quarter notes.
    ahead: f64,
    voices: Vec<Voice>,
    pub window: Window,
    pub scale: Scale,
}

impl Picture {
    /// `profile` as `controls` have it, with the song at `bpm`.
    #[must_use]
    pub fn of(profile: &Profile, controls: &Controls, bpm: f64) -> Self {
        let settings = Settings::of(profile, controls);
        let beats = bpm.max(1.0) / 60.0;
        let quarters = settings.clock.quarters();
        let rate_hz = quarters.map_or(settings.rate_hz, |quarters| beats / quarters);
        let mut picture = Self {
            rate_hz,
            ahead: quarters.map_or(0.0, |_| settings.feel * FEEL_SECONDS * beats),
            voices: voice::of(&settings, rate_hz),
            window: Window::default(),
            scale: Scale::of(&settings),
            settings,
        };
        picture.window = Window::of(&picture, f64::from(controls.rate));
        picture
    }

    /// The delay line's voices; none on a tremolo or a wah.
    #[must_use]
    pub fn voices(&self) -> &[Voice] {
        &self.voices
    }

    /// Whether anything moves by itself: an envelope wah waits for playing.
    #[must_use]
    pub fn moves(&self) -> bool {
        !matches!(
            self.settings.circuit,
            Circuit::Wah {
                source: WahSource::Envelope,
                ..
            }
        )
    }

    /// Which side line `line` is, if there is such a line.
    ///
    /// A voice bank's voices keep their places when their number changes: the
    /// left ones first, the right ones from the fifth.
    #[must_use]
    pub fn lines(&self) -> [Option<Side>; LINES] {
        let mut lines = [None; LINES];
        match self.settings.circuit {
            Circuit::Delay { .. } => {
                for (_, place, side) in self.placed() {
                    lines[place] = Some(side);
                }
            }
            Circuit::Tremolo { mode } => {
                lines[0] = Some(Side::First);
                if mode != TremMode::Mono {
                    lines[LINES / 2] = Some(Side::Second);
                }
            }
            Circuit::Wah { .. } => lines[0] = Some(Side::First),
            Circuit::Phaser => {
                let notches = self.notches();
                lines[..notches].fill(Some(Side::First));
                if self.settings.width > 0.01 {
                    lines[LINES / 2..][..notches].fill(Some(Side::Second));
                }
            }
        }
        lines
    }

    /// Each voice with its place among the lines.
    pub fn placed(&self) -> impl Iterator<Item = (&Voice, usize, Side)> {
        let mut next = [0, LINES / 2];
        self.voices.iter().map(move |voice| {
            let (at, side) = if voice.pan() > 0.02 { (1, Side::Second) } else { (0, Side::First) };
            let place = next[at];
            next[at] += 1;
            (voice, place, side)
        })
    }

    /// Where each line stands between the sides, -1 to 1: its voice's place,
    /// voices in the same place beside each other, and a tremolo's two gains
    /// (or bands) at either side.
    #[must_use]
    pub fn stands(&self) -> [f64; LINES] {
        const APART: f64 = 0.14;
        let mut stands = [0.0; LINES];
        for (voice, line, _) in self.placed() {
            let beside = |other: &&Voice| (other.pan() - voice.pan()).abs() < 0.02;
            let all = self.voices.iter().filter(beside).count();
            let before = self.voices.iter().take_while(|other| *other != voice).filter(beside).count();
            stands[line] = (all as f64 - 1.0).mul_add(-0.5, before as f64).mul_add(APART, voice.pan());
        }
        if let Circuit::Tremolo {
            mode: TremMode::Stereo | TremMode::Harmonic,
        } = self.settings.circuit
        {
            (stands[0], stands[LINES / 2]) = (-1.0, 1.0);
        }
        stands
    }

    /// Line `line`, in the scale's units, `cycles` into the movement and (when
    /// a note value times it) that far into the song's first bars.
    ///
    /// A flanger's line is its comb's first tooth ([`Voice::tooth`]), and
    /// each of a phaser's is one of its notches, the lowest first.
    #[must_use]
    pub fn value(&self, line: usize, cycles: f64, slow: f64) -> Option<f64> {
        let moment = Moment { phase: cycles, slow };
        match self.settings.circuit {
            Circuit::Delay { effect, .. } => {
                let (voice, _, _) = self.placed().find(|(_, place, _)| *place == line)?;
                Some(match effect {
                    EffectType::Chorus => voice.delay_ms(moment),
                    EffectType::Flanger => voice.tooth(1, moment),
                    EffectType::Vibrato => voice.cents(moment),
                })
            }
            Circuit::Tremolo { mode } => {
                let [first, second] = self.gains(cycles);
                match (line, mode) {
                    (0, _) => Some(first),
                    (l, TremMode::Stereo | TremMode::Harmonic) if l == LINES / 2 => Some(second),
                    _ => None,
                }
            }
            Circuit::Wah { .. } => (line == 0).then(|| WahFilter::frequency(self.wah_position(cycles))),
            Circuit::Phaser => self.lines().get(line).copied().flatten().map(|side| {
                let filters = self.filters_hz(side, cycles);
                phaser::notch(line % (LINES / 2), self.notches(), filters, response::RATE)
            }),
        }
    }

    /// How many notches a phaser has a side.
    #[must_use]
    pub fn notches(&self) -> usize {
        self.settings.stages.clamp(1, phaser::NOTCHES)
    }

    /// Where one side of a phaser's filters stand `cycles` in, Hz.
    #[must_use]
    pub fn filters_hz(&self, side: Side, cycles: f64) -> f64 {
        let s = &self.settings;
        let ahead = match side {
            Side::First => 0.0,
            Side::Second => phaser::apart(s.width),
        };
        phaser::swept(s.centre_hz, s.depth, cycles + ahead)
    }

    /// A tremolo's gain `cycles` in: left and right, or lows and highs.
    #[must_use]
    pub fn gains(&self, cycles: f64) -> [f64; 2] {
        let s = &self.settings;
        let beat = s.clock.quarters().map(|quarters| cycles * quarters);
        let accent = beat.map_or(1.0, |beat| accent_scale((beat - self.ahead).rem_euclid(4.0), s.accent));
        let modulator = |offset: f64| {
            let swell = swell(groove_warp((cycles + offset).rem_euclid(1.0), s.groove));
            (swell - 0.5).mul_add(accent, 0.5).clamp(0.0, 1.0)
        };
        let gain = |modulator: f64| 1.0 - s.mix * s.depth * (1.0 - modulator);
        let first = modulator(0.0);
        match s.circuit {
            Circuit::Tremolo { mode: TremMode::Stereo } => [gain(first), gain(modulator(0.25))],
            Circuit::Tremolo { mode: TremMode::Harmonic } => [gain(first), gain(1.0 - first)],
            Circuit::Tremolo { mode: TremMode::Mono } | Circuit::Delay { .. } | Circuit::Wah { .. } | Circuit::Phaser => [gain(first); 2],
        }
    }

    /// Where a wah's pattern puts it `cycles` in, 0 to 1, with nothing played.
    #[must_use]
    pub fn wah_position(&self, cycles: f64) -> f64 {
        let s = &self.settings;
        let pattern = if self.moves() {
            s.pattern * swell(cycles.rem_euclid(1.0))
        } else {
            0.0
        };
        (s.position + pattern).clamp(0.0, 1.0)
    }

    /// How many cycles the engine is into its movement when the song is
    /// `beat` quarter notes in, when a note value times it.
    #[must_use]
    pub fn cycles_at(&self, beat: f64) -> Option<f64> {
        self.settings.clock.quarters().map(|quarters| (beat + self.ahead) / quarters)
    }
}

/// The tremolo's and the wah's pattern: up from 0 and back over a cycle.
fn swell(phase: f64) -> f64 {
    0.5f64.mul_add(-(phase * std::f64::consts::TAU).cos(), 0.5)
}

#[cfg(test)]
mod tests;
