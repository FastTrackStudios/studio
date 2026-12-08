//! The editing tools' values (a grid with swing, a groove, a scale, a
//! strum's shape, an axis to invert about) and the arithmetic each tool's
//! rule is made of: pure functions over plain numbers, so the rule in
//! [`crate::MidiItemAction`] stays one line a tool and a MIDI effect can
//! use the same functions.
//!
//! The algorithms live in the contract because they *are* the rule: what
//! `quantize_to` does to a note is decided here and nowhere else (a
//! contract may depend on contracts only, so the editing tools' audio
//! `quantize-dsp`, in seconds and `std`, isn't used; its groove is learnt
//! from hits in seconds, this one is in ticks).

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use spelling::{Interval, Letter, Spelling};

use crate::{CurveShape, rule::round};

/// A quantise grid: a point every `division` ticks from `offset`, every
/// second one `swing` late. Triplets are a division: an eighth-note
/// triplet is 320 ticks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Grid {
    /// Ticks between points, at least 1.
    pub division: i64,
    /// Where the first point is, ticks.
    #[serde(default)]
    pub offset: i64,
    /// 0 (straight) to 1 (a shuffle, 2:1): how late every second point
    /// is, as a third of a division at 1 (Logic's and Ableton's swing).
    #[serde(default)]
    pub swing: f64,
}

impl Grid {
    /// A straight grid.
    #[must_use]
    pub const fn straight(division: i64) -> Grid {
        Grid {
            division,
            offset: 0,
            swing: 0.0,
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.division >= 1 && self.swing.is_finite() && (0.0..=1.0).contains(&self.swing)
    }

    /// How late an odd point is.
    fn delay(&self) -> i64 {
        round(self.swing * self.division as f64 / 3.0)
    }

    /// The grid point nearest `at` (the earlier on a tie), and its number
    /// counted from `offset`.
    #[must_use]
    pub fn nearest(&self, at: i64) -> (i64, i64) {
        let pair = 2 * self.division;
        let k = (at - self.offset).div_euclid(pair);
        let base = k * pair + self.offset;
        let candidates = [
            (base, 2 * k),
            (base + self.division + self.delay(), 2 * k + 1),
            (base + pair, 2 * k + 2),
        ];
        candidates
            .into_iter()
            .min_by_key(|(point, _)| ((point - at).abs(), *point))
            .expect("three candidates")
    }

    /// Every grid point strictly between `from` and `to`.
    #[must_use]
    pub fn points_between(&self, from: i64, to: i64) -> Vec<i64> {
        let pair = 2 * self.division;
        let mut k = (from - self.offset).div_euclid(pair);
        let mut out = Vec::new();
        loop {
            let base = k * pair + self.offset;
            if base >= to {
                break;
            }
            for point in [base, base + self.division + self.delay()] {
                if point > from && point < to {
                    out.push(point);
                }
            }
            k += 1;
        }
        out
    }
}

/// What a quantise moves: starts (keeping ends where they were unless
/// `ends`), ends, or lengths (to whole divisions; not with `ends`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuantizeWhat {
    #[serde(default = "yes")]
    pub starts: bool,
    #[serde(default)]
    pub ends: bool,
    #[serde(default)]
    pub lengths: bool,
}

fn yes() -> bool {
    true
}

impl Default for QuantizeWhat {
    fn default() -> Self {
        QuantizeWhat {
            starts: true,
            ends: false,
            lengths: false,
        }
    }
}

/// Where a tick goes when pulled toward `target` by `strength`, unless it's
/// further than `within` (0: any distance) or nearer than `leave` (0:
/// none left): Cubase's and REAPER's quantise range.
#[must_use]
pub fn pulled(at: i64, target: i64, strength: f64, within: i64, leave: i64) -> i64 {
    let away = (target - at).abs();
    if (within > 0 && away > within) || (leave > 0 && away <= leave) {
        return at;
    }
    at + round((target - at) as f64 * strength)
}

/// A note as plain numbers: start, length, velocity.
pub type Timed = (i64, i64, u8);

/// `note` quantised: see [`QuantizeWhat`].
#[must_use]
pub fn quantized((start, length, velocity): Timed, grid: &Grid, what: QuantizeWhat, strength: f64, (within, leave): (i64, i64)) -> Timed {
    let end = start + length;
    let start2 = if what.starts {
        pulled(start, grid.nearest(start).0, strength, within, leave)
    } else {
        start
    };
    let end2 = if what.ends {
        pulled(end, grid.nearest(end).0, strength, within, leave)
    } else if what.lengths {
        let whole = (round(length as f64 / grid.division as f64)).max(1) * grid.division;
        start2 + length + round((whole - length) as f64 * strength)
    } else {
        end
    };
    (start2, (end2 - start2).max(1), velocity)
}

/// One step of a groove: where its point lands in the groove's length,
/// and how loud and long a note on it is made (1: as it was).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GrooveStep {
    pub at: i64,
    #[serde(default = "one")]
    pub velocity: f64,
    #[serde(default = "one")]
    pub length: f64,
}

fn one() -> f64 {
    1.0
}

/// A groove template: a feel, as data (Ableton's groove pool, Logic's
/// groove templates, MPC swing). Its steps repeat every `length` ticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Groove {
    pub name: String,
    /// Ticks it repeats after (a bar of 4/4 is 3840), at least 1.
    pub length: i64,
    pub steps: Vec<GrooveStep>,
}

impl Groove {
    pub(crate) fn is_valid(&self) -> bool {
        self.length >= 1
            && self.steps.iter().all(|step| {
                (0..self.length).contains(&step.at)
                    && step.velocity.is_finite()
                    && step.velocity >= 0.0
                    && step.length.is_finite()
                    && step.length > 0.0
            })
    }

    /// The step nearest `at`, and where it lands near `at`.
    #[must_use]
    pub fn nearest(&self, at: i64) -> Option<(GrooveStep, i64)> {
        let cycle = at.div_euclid(self.length);
        (cycle - 1..=cycle + 1)
            .flat_map(|c| self.steps.iter().map(move |step| (*step, c * self.length + step.at)))
            .min_by_key(|(_, point)| ((point - at).abs(), *point))
    }

    /// A groove learnt from notes (start, length, velocity): a step a
    /// grid point of `division` ticks across `length`, each where the
    /// notes nearest it were on average, as loud and as long relative to
    /// all of them. A point no note is near stays on the grid at 1.
    #[must_use]
    pub fn extract(name: &str, notes: &[Timed], length: i64, division: i64) -> Groove {
        let division = division.max(1);
        let length = length.max(division);
        let points = (length / division).max(1);
        // Per point: sum of offsets, of velocities, of lengths, and a count.
        let mut sums: Vec<(i64, i64, i64, i64)> = alloc::vec![(0, 0, 0, 0); points as usize];
        for (start, len, velocity) in notes {
            let k = round(*start as f64 / division as f64);
            let at = (k * division).rem_euclid(length);
            let slot = (at / division) as usize % sums.len();
            let s = &mut sums[slot];
            *s = (s.0 + (start - k * division), s.1 + i64::from(*velocity), s.2 + len, s.3 + 1);
        }
        let count: i64 = sums.iter().map(|s| s.3).sum();
        let mean = |total: i64| if count > 0 { total as f64 / count as f64 } else { 1.0 };
        let (all_velocity, all_length) = (mean(sums.iter().map(|s| s.1).sum()), mean(sums.iter().map(|s| s.2).sum()));
        let steps = sums
            .iter()
            .enumerate()
            .map(|(n, (offset, velocity, len, many))| {
                let at = n as i64 * division;
                if *many == 0 {
                    return GrooveStep {
                        at,
                        velocity: 1.0,
                        length: 1.0,
                    };
                }
                let many = *many as f64;
                GrooveStep {
                    at: (at + round(*offset as f64 / many)).clamp(0, length - 1),
                    velocity: (*velocity as f64 / many) / all_velocity.max(1.0),
                    length: (*len as f64 / many) / all_length.max(1.0),
                }
            })
            .collect();
        Groove {
            name: name.into(),
            length,
            steps,
        }
    }
}

/// `note` moved toward a groove: its start to the nearest step by
/// `timing`, its velocity and length scaled by the step's by `velocity`
/// and `length` (each 0 to 1).
#[must_use]
pub fn grooved((start, len, velocity): Timed, groove: &Groove, (timing, loud, long): (f64, f64, f64)) -> Timed {
    let Some((step, point)) = groove.nearest(start) else {
        return (start, len, velocity);
    };
    let start2 = start + round((point - start) as f64 * timing);
    let scaled = |x: f64, by: f64, strength: f64| x * (1.0 + (by - 1.0) * strength);
    let v = round(scaled(f64::from(velocity), step.velocity, loud)).clamp(1, 127) as u8;
    let l = round(scaled(len as f64, step.length, long)).max(1);
    (start2, l, v)
}

/// Which way a chord is strummed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Lowest note first (a downstroke on a guitar).
    Up,
    /// Highest note first.
    Down,
    /// Up, then down, then up, chord by chord.
    Alternate,
}

/// How a chord is strummed: its notes spread over `spread` ticks in
/// `direction`, the gaps shaped by `curve` (1 even, above 1 slower at the
/// start), the last note `velocity_tilt` louder than the first, each
/// note's start moved by up to ±`jitter` ticks more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StrumShape {
    pub spread: i64,
    pub direction: Direction,
    #[serde(default = "one")]
    pub curve: f64,
    #[serde(default)]
    pub velocity_tilt: i32,
    #[serde(default)]
    pub jitter: i64,
}

impl StrumShape {
    pub(crate) fn is_valid(&self) -> bool {
        self.spread >= 0 && self.jitter >= 0 && self.curve.is_finite() && self.curve > 0.0
    }

    /// The offset of the `k`th of `n` notes in strum order.
    #[must_use]
    pub fn offset(&self, k: usize, n: usize) -> i64 {
        if n < 2 {
            return 0;
        }
        let along = k as f64 / (n - 1) as f64;
        round(self.spread as f64 * powf(along, self.curve))
    }
}

/// `x` to the power `p`, for `0 <= x <= 1` (no `powf` in `core`): by
/// `exp(p·ln x)` with series good to a part in a million there.
pub(crate) fn powf(x: f64, p: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if (p - 1.0).abs() < f64::EPSILON {
        return x;
    }
    exp(p * ln(x))
}

fn ln(x: f64) -> f64 {
    // ln x = 2·atanh((x-1)/(x+1)), x scaled into [0.5, 1] by powers of 2.
    let mut x = x;
    let mut twos = 0i32;
    while x < 0.5 {
        x *= 2.0;
        twos -= 1;
    }
    while x > 1.0 {
        x /= 2.0;
        twos += 1;
    }
    let y = (x - 1.0) / (x + 1.0);
    let (mut term, mut sum) = (y, 0.0);
    for n in 0..40 {
        sum += term / f64::from(2 * n + 1);
        term *= y * y;
    }
    2.0 * sum + f64::from(twos) * core::f64::consts::LN_2
}

fn exp(x: f64) -> f64 {
    // e^x = (e^(x/2^k))^(2^k), the series on the small part.
    let mut k = 0;
    let mut y = x;
    while y.abs() > 0.5 {
        y /= 2.0;
        k += 1;
    }
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..30 {
        term *= y / f64::from(n);
        sum += term;
    }
    for _ in 0..k {
        sum *= sum;
    }
    sum
}

/// A scale: its tonic, spelt, and its steps in semitones above it, the
/// first 0, rising, under 12 (major is 0 2 4 5 7 9 11). A seven-note
/// scale spells each degree on its own letter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Scale {
    pub root: Spelling,
    pub steps: Vec<u8>,
}

/// Why a scale isn't one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadScale {
    Empty,
    Malformed,
}

impl Scale {
    /// The major scale on `root`.
    #[must_use]
    pub fn major(root: Spelling) -> Scale {
        Scale {
            root,
            steps: alloc::vec![0, 2, 4, 5, 7, 9, 11],
        }
    }

    /// The natural minor scale on `root`.
    #[must_use]
    pub fn minor(root: Spelling) -> Scale {
        Scale {
            root,
            steps: alloc::vec![0, 2, 3, 5, 7, 8, 10],
        }
    }

    pub(crate) fn check(&self) -> Result<(), BadScale> {
        if self.steps.is_empty() {
            return Err(BadScale::Empty);
        }
        let rising = self.steps.windows(2).all(|w| w[0] < w[1]);
        if self.steps[0] != 0 || !rising || self.steps.iter().any(|s| *s >= 12) || !self.root.is_valid() {
            return Err(BadScale::Malformed);
        }
        Ok(())
    }

    fn root_pc(&self) -> i32 {
        i32::from(self.root.pitch_class())
    }

    fn n(&self) -> i32 {
        self.steps.len() as i32
    }

    /// The pitch of degree `degree` (0 the tonic in the octave of MIDI
    /// note 0's tonic, 7 the next octave's in a seven-note scale).
    #[must_use]
    pub fn pitch_of(&self, degree: i32) -> i32 {
        let (octave, index) = (degree.div_euclid(self.n()), degree.rem_euclid(self.n()));
        self.root_pc() + 12 * octave + i32::from(self.steps[index as usize])
    }

    /// The degree at or below `pitch`, and how many semitones above it
    /// `pitch` is (0: in the scale).
    #[must_use]
    pub fn below(&self, pitch: i32) -> (i32, i32) {
        let rel = pitch - self.root_pc();
        let octave = rel.div_euclid(12);
        let within = rel.rem_euclid(12);
        let index = self
            .steps
            .iter()
            .rposition(|s| i32::from(*s) <= within)
            .expect("the first step is 0") as i32;
        let degree = octave * self.n() + index;
        (degree, pitch - self.pitch_of(degree))
    }

    /// Whether `pitch` is in the scale.
    #[must_use]
    pub fn contains(&self, pitch: i32) -> bool {
        self.below(pitch).1 == 0
    }

    /// How degree `degree` is written, in a seven-note scale (on its own
    /// letter); none in any other.
    #[must_use]
    pub fn spelling_of(&self, degree: i32) -> Option<Spelling> {
        if self.n() != 7 {
            return None;
        }
        let pitch = self.pitch_of(degree).rem_euclid(12) as u8;
        let letter = Letter::at(self.root.letter.index() + degree.rem_euclid(7));
        Some(Spelling::on_letter(letter, pitch).simplified())
    }
}

/// Which way a note off the scale goes to join it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Toward {
    Up,
    Down,
    /// The nearer; down on a tie.
    Nearest,
}

/// What an inversion mirrors pitches about: a pitch (chromatic), or a
/// pitch of a scale (by its degrees: a diatonic inversion; a note off the
/// scale is mirrored chromatically about the same pitch).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "axis", rename_all = "snake_case")]
pub enum Axis {
    Pitch { pitch: u8 },
    Degree { scale: Scale, pitch: u8 },
}

/// A velocity at `along` (0 to 1) of a ramp from `from` to `to` shaped
/// like a lane's segment: square holds `from`, linear goes straight, slow
/// start and end eases both ends, fast start rises first, fast end last,
/// bezier as slow start and end.
#[must_use]
pub fn curved(from: u8, to: u8, along: f64, shape: CurveShape) -> u8 {
    let x = along.clamp(0.0, 1.0);
    let y = match shape {
        CurveShape::Square => {
            if x >= 1.0 {
                1.0
            } else {
                0.0
            }
        }
        CurveShape::Linear => x,
        CurveShape::SlowStartEnd | CurveShape::Bezier => x * x * (3.0 - 2.0 * x),
        CurveShape::FastStart => 1.0 - (1.0 - x) * (1.0 - x),
        CurveShape::FastEnd => x * x,
    };
    round(f64::from(from) + (f64::from(to) - f64::from(from)) * y).clamp(1, 127) as u8
}

/// The interval a spelt note's spelling moves by when a tool moves it
/// `semitones` (as a transposition does).
pub(crate) fn by_semitones(semitones: i32) -> Interval {
    Interval::for_semitones(semitones)
}
