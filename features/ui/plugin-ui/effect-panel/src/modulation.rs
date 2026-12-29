//! What a modulation effect's window draws (`Embed::register_curve`): the
//! engine's own picture of a circuit ([`Picture`]) as lines in a plot whose
//! width and height are 0 to 1.
//!
//! Both read the effect as it is set: `profile` and `added` (which together
//! pick the circuit), `rate`, `depth`, `mix`, the knobs `a` to `d`, `sync`,
//! `note` and the song's `tempo`; and `pane`, how wide the pane beside the
//! plot is, in points.
//!
//! `modulation.motion`, the movement over the window, drawn anew when a
//! control moves (or the circuit's slow second movement, `slow`, does):
//!
//! | series | |
//! |---|---|
//! | `line_1` … `line_8` | each of the picture's lines |
//! | `teeth_1` … | a flanger's: the comb's second and third tooth over the first, which is its line |
//! | `high_1` … | and the six over those |
//! | `veil_1` … `veil_4` | a chorus's: between a voice and the one across from it, closed; a phaser's, between a notch on the left and on the right |
//! | `under_1`, `under_2` | closed down to where nothing happens: silence, the note itself, the filter's foot |
//! | `band` | a wah's: as wide as its filter rings, closed |
//! | `reach_1` … | how far a line goes up and down, where it stands in the pane |
//! | `rest` | a wah's place with nothing played |
//!
//! `modulation.now`, what moves with every frame, from the feeds `light`,
//! `moment` and `heard` (`modulation-engine`'s `Readings`):
//!
//! | series | |
//! |---|---|
//! | `tail_1_1` … `tail_2_8` | behind light 1 or 2, line 1 to 8 as it just was, across a box `tail` of the window wide that ends at the light |
//! | `heard`, `heard_band`, `heard_under` | what a wah that follows the playing just did, the newest at `edge` of the window |
//! | `first`, `second` | what a flanger, a phaser or a wah does to each frequency now, across the pane; the right side, where it differs |
//! | `body`, `crowd` | the first closed to the pane's left, and where its teeth stand too close to draw |

use effect_face::{Held, Schema, tempo};
use frame::surface::runtime::{CurveInputs, Series};
use modulation::profiles::{self, Circuit};
use modulation::{EffectType, id};
use modulation_dsp::picture::{LINES, Moment, Picture, Scale, Side};
use modulation_dsp::profiles::{Clock, Controls};
use modulation_dsp::wah::filter::WahFilter;

/// Higher teeth than this aren't drawn over time.
const TEETH: usize = 9;
/// A comb's teeth closer than this share of the height are drawn as a crowd.
const CLOSE: f64 = 0.019;

type Points = Vec<(f64, f64)>;

/// The song's tempo until there is one.
const TEMPO: f64 = 120.0;

fn picture(inputs: &CurveInputs) -> Picture {
    let value = |id: &str| match id {
        id::RATE_NOTE => inputs.or("note", 0.0),
        id::KNOB_A => inputs.or("a", 0.5),
        id::KNOB_B => inputs.or("b", 0.5),
        id::KNOB_C => inputs.or("c", 0.5),
        id::KNOB_D => inputs.or("d", 0.5),
        id => inputs.or(id, 0.5),
    };
    let circuit = profiles::picked(inputs.or(id::PROFILE, 0.0), inputs.or("added", 0.0));
    pictured(circuit, value, inputs.or("sync", 0.0) >= 0.5, inputs.or("tempo", TEMPO))
}

/// The picture of circuit number `circuit` with its parameters at `value`, on the song's beat if `synced`.
fn pictured(circuit: usize, value: impl Fn(&str) -> f64, synced: bool, tempo: f64) -> Picture {
    let of = |id: &str| value(id) as f32;
    let controls = Controls {
        rate: of(id::RATE),
        depth: of(id::DEPTH),
        mix: of(id::MIX),
        knobs: [id::KNOB_A, id::KNOB_B, id::KNOB_C, id::KNOB_D].map(of),
        clock: if synced {
            Clock::to_note(value(id::RATE_NOTE))
        } else {
            Clock::Free
        },
    };
    Picture::of(profiles::circuit(circuit), &controls, tempo)
}

/// Points of a line, and back along another: what is between them.
fn closed(there: &[(f64, f64)], back: impl DoubleEndedIterator<Item = (f64, f64)>) -> Points {
    let mut all: Points = there.iter().copied().chain(back.rev()).collect();
    all.extend(there.first().copied());
    all
}

/// The two ends of `line`: all that a straight edge back along it needs.
fn ends(line: &[(f64, f64)]) -> impl DoubleEndedIterator<Item = (f64, f64)> {
    line.first().into_iter().chain(line.last()).copied()
}

/// Closed to the height `floor`.
fn down_to(line: &[(f64, f64)], floor: f64) -> Points {
    closed(line, ends(line).map(|(x, _)| (x, floor)))
}

/// How far over and under its middle a filter rings, as a ratio.
fn rings(resonance: f64) -> f64 {
    (0.5 / resonance.max(1.0) + 0.02).exp2()
}

/// Between a wah's edges, its middle along `line`.
fn band(line: &[(f64, f64)], scale: Scale, resonance: f64) -> Points {
    let half = scale.height(scale.at(0.0) * rings(resonance));
    let over: Points = line.iter().map(|(x, y)| (*x, y + half)).collect();
    closed(&over, line.iter().map(|(x, y)| (*x, y - half)))
}

pub fn motion(inputs: &CurveInputs) -> Vec<Series> {
    let picture = picture(inputs);
    let (scale, window) = (picture.scale, picture.window);
    let slow = inputs.or("slow", 0.0);
    let circuit = picture.settings.circuit;
    let still = matches!(circuit, Circuit::Wah { .. }) && !picture.moves();
    let steps = (window.cycles * 70.0).clamp(280.0, 900.0).round();
    let xs = || (0..=steps as u32).map(|i| f64::from(i) / steps);
    let phaser = circuit == Circuit::Phaser;
    let height = |line: usize, x: f64| {
        let height = picture.value(line, window.cycles_at(x), slow).map_or(f64::NAN, |v| scale.height(v));
        // A phaser's notches may leave the picture: the pen lifts there.
        if phaser && !(0.0..=1.0).contains(&height) {
            f64::NAN
        } else {
            height
        }
    };
    let lines: [Option<Points>; LINES] = std::array::from_fn(|line| {
        picture.lines()[line]
            .filter(|_| !still)
            .map(|_| xs().map(|x| (x, height(line, x))).collect())
    });

    let mut out = Vec::new();
    let mut say = |name: String, points: Points| out.push(Series::new(name, points));
    let flanger = matches!(
        circuit,
        Circuit::Delay {
            effect: EffectType::Flanger,
            ..
        }
    );
    let stands = picture.stands();
    let across = Pane::new(inputs);
    for (line, points) in lines.iter().enumerate() {
        let n = line + 1;
        let points = points.as_deref().unwrap_or_default();
        say(format!("line_{n}"), points.to_vec());
        if flanger {
            say(format!("teeth_{n}"), teeth(points, scale, 2..=3));
            say(format!("high_{n}"), teeth(points, scale, 4..=TEETH));
        }
        let mut heights = points.iter().map(|p| p.1).filter(|y| y.is_finite()).peekable();
        if heights.peek().is_some() {
            let (low, high) = heights.fold((f64::MAX, f64::MIN), |(low, high), y| (low.min(y), high.max(y)));
            let x = across.side(stands[line]);
            say(format!("reach_{n}"), vec![(x, low), (x, high)]);
        }
    }

    let chorus = matches!(
        circuit,
        Circuit::Delay {
            effect: EffectType::Chorus,
            ..
        }
    );
    if chorus || phaser {
        let (left, right) = lines.split_at(LINES / 2);
        let [left, right] = [left, right].map(|side| side.iter().flatten().collect::<Vec<_>>());
        if !left.is_empty() && !right.is_empty() {
            for i in 0..left.len().max(right.len()) {
                let (a, b) = (left[i % left.len()], right[i % right.len()]);
                // Where both are on the picture: a closed shape has no gaps.
                let (a, b): (Points, Points) = a.iter().zip(b).filter(|(a, b)| a.1.is_finite() && b.1.is_finite()).unzip();
                say(format!("veil_{}", i + 1), closed(&a, b.into_iter()));
            }
        }
    }
    let foot = match circuit {
        Circuit::Delay { effect, .. } => (effect == EffectType::Vibrato).then(|| scale.height(0.0)),
        Circuit::Phaser => None,
        Circuit::Tremolo { .. } | Circuit::Wah { .. } => Some(0.0),
    };
    if let Some(foot) = foot {
        for (n, line) in [(1, 0), (2, LINES / 2)] {
            if let Some(points) = &lines[line] {
                say(format!("under_{n}"), down_to(points, foot));
            }
        }
    }

    if let Circuit::Wah { .. } = circuit {
        if let Some(points) = &lines[0] {
            say("band".into(), band(points, scale, picture.settings.resonance));
        }
        say("rest".into(), flat(resting(&picture)));
    }
    out
}

/// How high a wah's filter is with nothing played.
fn resting(picture: &Picture) -> f64 {
    picture.scale.height(WahFilter::frequency(picture.settings.position))
}

/// A ring the hand takes, on the line it moves. Its height, 0 to 1 up the
/// plot, is a control of the window's own: it follows the effect
/// ([`Ring::height`]), and moved, it finds what puts its line there
/// ([`Ring::moved`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    /// Where the movement is widest.
    Crest,
    /// Where a wah's filter is with nothing played.
    Rest,
}

/// The effect as a ring's height depends on it.
#[derive(Debug, Clone, Copy)]
pub struct Set<'a> {
    pub schema: &'a Schema,
    pub held: &'a Held,
    /// Where the circuit's slow second movement is.
    pub slow: f64,
}

impl Ring {
    pub const ALL: [Self; 2] = [Self::Crest, Self::Rest];
    /// The feed that has the slow movement.
    pub const SLOW: &str = "motion_slow";

    #[must_use]
    pub const fn address(self) -> &'static str {
        match self {
            Self::Crest => "modulation/crest",
            Self::Rest => "modulation/rest",
        }
    }

    /// The ring whose height the control at `address` is.
    #[must_use]
    pub fn at(address: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ring| ring.address() == address)
    }

    /// The parameter it moves.
    fn moves(self, set: Set<'_>) -> &'static str {
        match (self, set.picture(None).settings.circuit) {
            (Self::Rest, _) => id::KNOB_A,
            // Its pattern's.
            (Self::Crest, Circuit::Wah { .. }) => id::KNOB_C,
            (Self::Crest, Circuit::Delay { .. } | Circuit::Tremolo { .. } | Circuit::Phaser) => id::DEPTH,
        }
    }

    fn on(self, picture: &Picture, slow: f64) -> f64 {
        match self {
            Self::Crest => {
                let crest = picture.window.cycles_at(picture.window.crest);
                picture.value(0, crest, slow).map_or(0.5, |at| picture.scale.height(at))
            }
            Self::Rest => resting(picture),
        }
    }

    #[must_use]
    pub fn height(self, set: Set<'_>) -> f64 {
        self.on(&set.picture(None), set.slow)
    }

    /// The parameter that has its line at `height` (or as near as it goes),
    /// and the value for it. Where a line stands still over a part of its
    /// knob, as a filter's does at its top, the knob keeps its place in it.
    #[must_use]
    pub fn moved(self, height: f64, set: Set<'_>) -> (&'static str, f64) {
        // A hundredth of a point on any screen, in twenty halvings.
        const NEAR: f64 = 1.0e-5;
        let id = self.moves(set);
        let at = |value: f64| self.on(&set.picture(Some((id, value))), set.slow);
        let (least, most) = (at(0.0), at(1.0));
        // Up is more, but on a tremolo: its quietest goes down.
        let up = if most >= least { 1.0 } else { -1.0 };
        let height = height.clamp(least.min(most), least.max(most)) * up;
        // Where the line comes past `height`.
        let passes = |height: f64| {
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..20 {
                let middle = f64::midpoint(low, high);
                if at(middle) * up < height {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            (low, high)
        };
        let now = set.schema.value(set.held, id);
        let (_, first) = passes(height - NEAR);
        let (last, _) = passes(height + NEAR);
        // A line that doesn't reach past `height` has it to the knob's end.
        let last = if most * up <= height + NEAR { 1.0 } else { last };
        let first = if least * up >= height - NEAR { 0.0 } else { first };
        (id, now.clamp(first.min(last), last))
    }

    /// The parameter it moves, back where it starts.
    #[must_use]
    pub fn reset(self, set: Set<'_>) -> Option<(&'static str, f64)> {
        let id = self.moves(set);
        set.schema.parameter(id).map(|parameter| (id, parameter.default))
    }
}

impl Set<'_> {
    /// The picture, with another value on one of the parameters.
    fn picture(self, but: Option<(&str, f64)>) -> Picture {
        let value = |id: &str| match but {
            Some((other, value)) if other == id => value,
            _ => self.schema.value(self.held, id),
        };
        pictured(self.circuit(), value, value(id::RATE_SYNC) >= 0.5, tempo(self.held))
    }

    /// The number of the circuit that plays, among every one there is.
    #[must_use]
    pub fn circuit(self) -> usize {
        let value = |id: &str| self.schema.value(self.held, id);
        profiles::picked(value(id::PROFILE), value(id::ADDED))
    }
}

/// The window's own control that has the circuit's number. Two parameters say
/// it, since songs hold the first to the 22 it began with.
pub const CIRCUIT: &str = "modulation/circuit";

/// What picking circuit number `circuit` writes.
#[must_use]
pub fn picking(circuit: f64) -> Vec<(String, f64)> {
    let (of_the_list, added) = profiles::picking(circuit.round().max(0.0) as usize);
    let of_the_list = of_the_list.map(|at| (id::PROFILE.to_owned(), at));
    of_the_list.into_iter().chain([(id::ADDED.to_owned(), added)]).collect()
}

/// The same height everywhere, and past both ends.
fn flat(height: f64) -> Points {
    vec![(-1.0, height), (2.0, height)]
}

/// The teeth `which` of a comb whose first is `line`, one after the other,
/// the pen lifted between them and where they leave the plot.
fn teeth(line: &[(f64, f64)], scale: Scale, which: std::ops::RangeInclusive<usize>) -> Points {
    let first = scale.at(0.0);
    which
        .flat_map(|tooth| {
            let up = scale.height(first * tooth as f64);
            let at = move |(x, y): &(f64, f64)| (*x, if y + up > 1.0 { f64::NAN } else { y + up });
            line.iter().map(at).chain([(1.0, f64::NAN)])
        })
        .collect()
}

/// The pane beside the plot, `width` points wide.
struct Pane {
    width: f64,
}

impl Pane {
    fn new(inputs: &CurveInputs) -> Self {
        Self {
            width: inputs.or("pane", 180.0).max(80.0),
        }
    }

    /// Where a place between the sides (-1 to 1) is, 0 to 1 across.
    fn side(&self, place: f64) -> f64 {
        place.mul_add(0.5 - PANE_MARGIN / self.width, 0.5)
    }

    /// Where `db` is on a scale from `low` to `high`. Both ends give way
    /// softly instead of cutting off.
    fn db(&self, db: f64, (low, high): (f64, f64)) -> f64 {
        let u = (db - low) / (high - low);
        let u = if u < 0.0 {
            -0.06 * (1.0 - (14.0 * u).exp())
        } else if u > 0.9 {
            0.12f64.mul_add(1.0 - (-8.0 * (u - 0.9)).exp(), 0.9)
        } else {
            u
        };
        u.mul_add(self.width - 50.0, 24.0) / self.width
    }
}

/// From the pane's edges to its sides, points.
pub const PANE_MARGIN: f64 = 34.0;
/// What a comb's and a wah's response span across the pane, dB.
pub const COMB_DB: (f64, f64) = (-14.0, 6.0);
pub const WAH_DB: (f64, f64) = (-42.0, 36.0);

pub fn now(inputs: &CurveInputs) -> Vec<Series> {
    let picture = picture(inputs);
    let feed = |name: &str| inputs.feeds.get(name).map(|feed| feed.values.as_slice()).unwrap_or_default();
    let moment = feed("moment");
    let of = |i: usize| moment.get(i).copied().unwrap_or_default();
    let mut out = Vec::new();
    tails(&picture, feed("light"), of(1), inputs.or("tail", 0.2), &mut out);
    match picture.settings.circuit {
        Circuit::Delay {
            effect: EffectType::Flanger,
            ..
        } => {
            let at = Moment { phase: of(0), slow: of(1) };
            comb(&picture, at, &Pane::new(inputs), &mut out);
        }
        Circuit::Wah { .. } => {
            heard(&picture, feed("heard"), inputs.or("edge", 1.0), &mut out);
            wah(&picture, of(2), &Pane::new(inputs), &mut out);
        }
        Circuit::Phaser => notches(&picture, of(0), &Pane::new(inputs), &mut out),
        Circuit::Delay { .. } | Circuit::Tremolo { .. } => {}
    }
    out
}

/// Behind each light that shines, every line as it just was. `light` is where
/// the two are across the window and how bright each is.
fn tails(picture: &Picture, light: &[f64], slow: f64, wide: f64, out: &mut Vec<Series>) {
    const STEPS: u32 = 24;
    let window = picture.window;
    // Not further back than a third of a cycle: a fast movement's tail would
    // go over its next crest.
    let from = (1.0 - 0.34 / (wide * window.cycles)).max(0.0);
    for (n, [x, bright]) in light.as_chunks::<2>().0.iter().copied().enumerate() {
        if bright <= 0.0 {
            continue;
        }
        for (line, _) in picture.lines().iter().enumerate().filter(|(_, side)| side.is_some()) {
            let points = (0..=STEPS).map(|i| {
                let u = (1.0 - from).mul_add(f64::from(i) / f64::from(STEPS), from);
                let place = wide.mul_add(u - 1.0, x);
                let value = picture.value(line, window.cycles_at(place), slow);
                let height = value.map_or(f64::NAN, |v| picture.scale.height(v));
                let gone = picture.settings.circuit == Circuit::Phaser && !(0.0..=1.0).contains(&height);
                (u, if gone { f64::NAN } else { height })
            });
            out.push(Series::new(format!("tail_{}_{}", n + 1, line + 1), points.collect()));
        }
    }
}

/// What was just heard: a height 60 times a second, the newest last.
fn heard(picture: &Picture, heights: &[f64], edge: f64, out: &mut Vec<Series>) {
    /// How many fill the window.
    const FULL: f64 = 239.0;
    if heights.len() < 2 {
        return;
    }
    let newest = heights.len() - 1;
    let line: Points = heights
        .iter()
        .enumerate()
        .map(|(i, y)| (edge * (1.0 - (newest - i) as f64 / FULL), *y))
        .collect();
    let rest = picture.scale.height(WahFilter::frequency(picture.settings.position));
    out.push(Series::new("heard_band", band(&line, picture.scale, picture.settings.resonance)));
    out.push(Series::new("heard_under", down_to(&line, rest)));
    out.push(Series::new("heard", line));
}

/// Closed to the pane's left edge.
fn to_the_left(line: &[(f64, f64)]) -> Points {
    closed(line, ends(line).map(|(_, y)| (0.0, y)))
}

fn wah(picture: &Picture, position: f64, pane: &Pane, out: &mut Vec<Series>) {
    const STEPS: u32 = 240;
    let line: Points = (0..=STEPS)
        .map(|i| {
            let y = f64::from(i) / f64::from(STEPS);
            (pane.db(picture.wah_db(picture.scale.at(y), position), WAH_DB), y)
        })
        .collect();
    out.push(Series::new("body", to_the_left(&line)));
    out.push(Series::new("first", line));
}

/// What a phaser does, `cycles` into its sweep.
fn notches(picture: &Picture, cycles: f64, pane: &Pane, out: &mut Vec<Series>) {
    const STEPS: u32 = 240;
    let scale = picture.scale;
    let response = |side: Side, first: usize| -> Points {
        // Even steps, and each notch where it is: between two of them its
        // foot would come and go as it moves.
        let mut heights: Vec<f64> = (0..=STEPS).map(|i| f64::from(i) / f64::from(STEPS)).collect();
        let notches = (first..first + picture.notches()).filter_map(|line| picture.value(line, cycles, 0.0));
        heights.extend(notches.map(|hz| scale.height(hz)).filter(|y| (0.0..=1.0).contains(y)));
        heights.sort_by(f64::total_cmp);
        let at = |y: f64| (pane.db(picture.phaser_db(side, scale.at(y), cycles), COMB_DB), y);
        heights.into_iter().map(at).collect()
    };
    let first = response(Side::First, 0);
    out.push(Series::new("body", to_the_left(&first)));
    if picture.lines()[LINES / 2].is_some() {
        out.push(Series::new("second", response(Side::Second, LINES / 2)));
    }
    out.push(Series::new("first", first));
}

fn comb(picture: &Picture, at: Moment, pane: &Pane, out: &mut Vec<Series>) {
    let scale = picture.scale;
    let Some(longest) = picture.voices().iter().map(|voice| voice.delay_ms(at)).max_by(f64::total_cmp) else {
        return;
    };
    // The teeth are evenly apart in Hz, so ever closer on this scale.
    let apart = 1000.0 / longest.max(0.02);
    let close = apart / ((scale.at(CLOSE) / scale.at(0.0)) - 1.0);
    let top = scale.height(close).clamp(0.0, 1.0);
    let heights: Points = {
        // Enough points a tooth to draw its notch, and no fewer than show
        // where there are none.
        let mut heights = vec![];
        let mut hz = scale.at(0.0);
        while scale.height(hz) < top {
            heights.push((hz, scale.height(hz)));
            hz += (apart / 14.0).min(hz * 0.03);
        }
        heights
    };
    let response = |side: Side| -> Points {
        heights
            .iter()
            .map(|(hz, y)| (pane.db(picture.comb_db(side, *hz, at), COMB_DB), *y))
            .collect()
    };
    let first = response(Side::First);
    if top < 1.0 && !first.is_empty() {
        // Between the least and the most it does just under there.
        let last = &first[first.len().saturating_sub(28)..];
        let (low, high) = last
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), (x, _)| (low.min(*x), high.max(*x)));
        out.push(Series::new(
            "crowd",
            vec![(low, top), (high, top), (high, 1.0), (low, 1.0), (low, top)],
        ));
    }
    out.push(Series::new("body", to_the_left(&first)));
    if picture.settings.width > 0.01 {
        out.push(Series::new("second", response(Side::Second)));
    }
    out.push(Series::new("first", first));
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;
    use frame::surface::runtime::FeedValues;
    use std::sync::Arc;

    fn set(profile: &str) -> CurveInputs {
        let (of_the_list, added) = profiles::picking(profiles::circuit_index(profile).expect("a circuit"));
        CurveInputs::new(Axis::Linear { min: 0.0, max: 1.0 })
            .with("profile", of_the_list.unwrap_or_default())
            .with("added", added)
            .with("rate", 0.4)
            .with("depth", 0.6)
            .with("mix", 0.5)
            .with("pane", 180.0)
    }

    fn fed(mut inputs: CurveInputs, name: &str, values: &[f64]) -> CurveInputs {
        let values = FeedValues {
            values: Arc::new(values.to_vec()),
            band: None,
        };
        inputs.feeds.insert(name.into(), values);
        inputs
    }

    fn series(all: &[Series], name: &str) -> Points {
        all.iter().find(|s| s.name == name).map(|s| s.points.clone()).unwrap_or_default()
    }

    /// The line's height at `x`.
    fn at(line: &[(f64, f64)], x: f64) -> f64 {
        let near = line.iter().min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()));
        near.expect("a line").1
    }

    #[test]
    fn a_chorus_hangs_a_veil_between_its_sides_and_a_vibrato_none() {
        let juno = motion(&set("juno"));
        assert!(!series(&juno, "veil_1").is_empty() && !series(&juno, "veil_2").is_empty());
        assert!(series(&juno, "veil_3").is_empty(), "two voices a side");
        let vibrato = motion(&set("vibrato"));
        assert!(series(&vibrato, "veil_1").is_empty());
        assert!(series(&vibrato, "under_1").iter().any(|p| p.1 == 0.5), "down to the note itself");
    }

    #[test]
    fn a_flangers_teeth_are_its_first_ones_multiples() {
        let all = motion(&set("flanger"));
        let (first, higher) = (series(&all, "line_1"), series(&all, "teeth_1"));
        let scale = Scale::Hertz(150.0, 18_000.0);
        let (one, two) = (scale.at(first[10].1), scale.at(higher[10].1));
        assert!((two / one - 2.0).abs() < 1.0e-6, "{one} and {two}");
        assert!(higher.iter().any(|p| p.1.is_nan()), "the pen lifts between them");
    }

    /// Each line of a phaser is one notch: its pane is silent there, or half
    /// as loud with half of it mixed in.
    #[test]
    fn a_phasers_lines_are_the_notches_of_its_pane() {
        for (mix, db) in [(1.0, -90.0), (0.5, 0.5f64.log10() * 20.0)] {
            notches_reach(db, &set("phaser_deep").with("mix", mix));
        }
    }

    fn notches_reach(db: f64, inputs: &CurveInputs) {
        let inputs = fed(inputs.clone(), "moment", &[0.2, 0.0, 0.0]);
        let (still, moving) = (motion(&inputs), now(&inputs));
        let picture = picture(&inputs);
        assert!((1..=4).all(|n| !series(&still, &format!("line_{n}")).is_empty()));
        assert!(!series(&still, "veil_1").is_empty(), "as far apart as its sides");
        let first = series(&moving, "first");
        let foot = Pane::new(&inputs).db(db, COMB_DB);
        let heights: Vec<f64> = (0..4)
            .map(|line| picture.scale.height(picture.value(line, 0.2, 0.0).expect("a notch")))
            .filter(|height| (0.0..=1.0).contains(height))
            .collect();
        assert!(heights.len() >= 3, "{heights:?}");
        for height in heights {
            let there = first.iter().find(|(_, y)| *y == height).expect("the notch itself");
            assert!((there.0 - foot).abs() < 1.0e-3, "{there:?}, and {db:.0} dB is at {foot}");
        }
        assert!(!series(&moving, "second").is_empty());
    }

    /// A frame costs by its points: a fill's straight edge is two.
    #[test]
    fn a_fills_straight_edge_is_two_points() {
        let line = [(0.0, 0.4), (0.5, 0.9), (1.0, 0.2)];
        assert_eq!(down_to(&line, 0.1)[3..], [(1.0, 0.1), (0.0, 0.1), (0.0, 0.4)]);
        assert_eq!(to_the_left(&line)[3..], [(0.0, 0.2), (0.0, 0.4), (0.0, 0.4)]);
        assert!(down_to(&[], 0.1).is_empty());
    }

    #[test]
    fn the_tail_ends_at_the_light() {
        let inputs = fed(set("ce2"), "light", &[0.5, 1.0, 0.0, 0.0]).with("tail", 0.2);
        let all = now(&inputs);
        let tail = series(&all, "tail_1_1");
        let line = series(&motion(&inputs), "line_1");
        assert_eq!(tail.last().expect("a tail").0, 1.0);
        assert!((tail.last().expect("a tail").1 - at(&line, 0.5)).abs() < 0.01);
        assert!(series(&all, "tail_2_1").is_empty(), "the other light is out");
    }

    /// The pane shows the comb that the picture's tests hold to the engine.
    #[test]
    fn a_flangers_pane_has_its_notches_and_what_is_too_close_as_a_crowd() {
        let all = now(&fed(set("flanger"), "moment", &[0.2, 0.0, 0.0]));
        let first = series(&all, "first");
        let least = first.iter().map(|p| p.0).fold(f64::MAX, f64::min);
        let most = first.iter().map(|p| p.0).fold(f64::MIN, f64::max);
        assert!(most - least > 0.3, "{least} to {most}");
        let crowd = series(&all, "crowd");
        assert!(!crowd.is_empty());
        assert!((crowd[0].1 - first.last().expect("a line").1).abs() < 0.02, "it goes on from there");
    }

    #[test]
    fn the_newest_heard_is_at_the_edge() {
        let inputs = fed(set("wah_auto"), "heard", &[0.2, 0.3, 0.6]).with("edge", 0.9);
        let heard = series(&now(&inputs), "heard");
        assert_eq!(heard.last(), Some(&(0.9, 0.6)));
        assert!(heard[0].0 < heard[1].0);
    }
}
