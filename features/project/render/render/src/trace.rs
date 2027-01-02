//! What a sound goes through on its way to the master ([`TraceSound`] to
//! [`SoundTraced`]): every gain and every EQ between a track's recording and
//! the master, added up, with each one's own share, and the ranges several
//! EQs move the same way ([`stacked`]).
//!
//! It's read off the song's settings at one time; nothing is rendered. What
//! can't be read off them (a compressor's gain, a plug-in's curve) is named
//! ([`NotAdded`]) and left out of the sums, never guessed.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::ListenError;

/// The most sounds one trace answers with.
pub const MAX_LAYERS: usize = 64;
/// The most ways to the master one sound is traced on: its main one, then
/// its sends', in order.
pub const MAX_WAYS: usize = 8;
/// An EQ moving a range by less than this, dB, isn't a part of a stack.
pub const MOVES_FROM_DB: f64 = 1.5;

/// Trace tracks' sounds to the master.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraceSound {
    /// The sounds. A folder is every sound inside it; a mic or sample of a
    /// drum brings the other tracks that play the same drum.
    pub tracks: Vec<TrackId>,
    /// When in the song, seconds: where automated faders, sends and EQs are
    /// read.
    #[serde(default)]
    pub at: f64,
    /// Without the other tracks of the same drum.
    #[serde(default)]
    pub alone: bool,
}

impl TraceSound {
    pub fn check(&self) -> Result<(), ListenError> {
        if self.tracks.is_empty() {
            return Err(ListenError::NothingToMeasure);
        }
        if !self.at.is_finite() || self.at < 0.0 {
            return Err(ListenError::NotATime { at: self.at });
        }
        Ok(())
    }
}

/// What one step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// The track's input trim.
    Trim,
    /// Volume or pan automation before the effects.
    PreFx,
    /// An EQ in a chain: its curve, and its output gain.
    Eq,
    /// A chain's own layer gain.
    Chain,
    /// A send's level.
    Send,
    /// A track's, a folder's or the master's fader, with its pan, its
    /// automation and its VCAs.
    Fader,
}

/// One thing on the way, in the order the sound meets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub kind: StepKind,
    /// Whose it is: a track, or none for the master.
    pub track: Option<TrackId>,
    /// That track's name, or `Master`.
    pub on: String,
    /// An EQ's own name, or a send's destination.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// An EQ's block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    /// What it does to the level, dB (an EQ: its output gain). None: silent.
    pub gain_db: Option<f64>,
    /// An EQ's curve, dB at each of [`SoundTraced::hz`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eq_db: Vec<f64>,
    /// Automation moves it: this is where it is at the time asked.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub automated: bool,
}

/// Why something on the way isn't in the sums.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeftOutWhy {
    /// Its gain follows the level: a compressor, a gate, a limiter, an EQ's
    /// dynamic band (whose still part is in the curve).
    FollowsLevel,
    /// A plug-in, whose settings don't say what it does to the sound.
    Plugin,
    /// It changes the sound in a way that's neither a level nor a curve: a
    /// reverb, saturation, an amp.
    Other,
    /// Mixed with the dry sound, so its curve isn't what's heard.
    PartlyMixed,
    /// A chain of parallel or keyed layers, which isn't one way through.
    ParallelLayers,
    /// An EQ listening to one band, or to what it changes.
    Listening,
    /// An EQ's automatic output gain.
    AutoGain,
}

impl LeftOutWhy {
    /// In words, after the effect's name.
    #[must_use]
    pub fn said(self) -> &'static str {
        match self {
            LeftOutWhy::FollowsLevel => "follows the level",
            LeftOutWhy::Plugin => "a plug-in, its settings don't say",
            LeftOutWhy::Other => "neither a level nor an EQ",
            LeftOutWhy::PartlyMixed => "partly mixed with the dry sound",
            LeftOutWhy::ParallelLayers => "a chain of parallel layers",
            LeftOutWhy::Listening => "listening to one band",
            LeftOutWhy::AutoGain => "automatic gain",
        }
    }
}

/// An effect on the way that isn't in the sums.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NotAdded {
    pub track: Option<TrackId>,
    pub on: String,
    pub name: String,
    pub block: Option<String>,
    pub why: LeftOutWhy,
}

/// One way to the master.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Way {
    /// The tracks it goes through, the sound's own first.
    pub through: Vec<String>,
    pub steps: Vec<Step>,
    /// Every step's gain added up, dB. None: silent on this way.
    pub gain_db: Option<f64>,
    /// Every EQ's curve added up, dB at each of [`SoundTraced::hz`].
    pub eq_db: Vec<f64>,
    #[serde(default)]
    pub left_out: Vec<NotAdded>,
}

impl Way {
    /// The way `steps` are, added up at `bands` frequencies.
    #[must_use]
    pub fn of(through: Vec<String>, steps: Vec<Step>, left_out: Vec<NotAdded>, bands: usize) -> Way {
        let mut eq_db = alloc::vec![0.0; bands];
        for step in &steps {
            for (sum, db) in eq_db.iter_mut().zip(&step.eq_db) {
                *sum += db;
            }
        }
        Way {
            through,
            gain_db: steps.iter().map(|step| step.gain_db).sum(),
            eq_db,
            steps,
            left_out,
        }
    }
}

/// One sound's ways.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerTraced {
    pub track: TrackId,
    pub name: String,
    /// The drum it plays, by its name and its folders' (`Snare`, `Tom 1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plays: Option<String>,
    /// Its main way first (its folders, or its output), then its sends'.
    /// Empty: it doesn't reach the master.
    pub ways: Vec<Way>,
}

/// One EQ's part in a [`Stack`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Share {
    pub track: Option<TrackId>,
    pub on: String,
    pub name: String,
    pub block: Option<String>,
    /// The most it moves that range, dB.
    pub db: f64,
}

/// A range several EQs move the same way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stack {
    /// The drum, or the one sound, it's on.
    pub of: String,
    /// The middle of its lowest and its highest third of an octave, Hz.
    pub from_hz: f64,
    pub to_hz: f64,
    /// The most any one sound of it is moved there, all its EQs together, dB.
    pub most_db: f64,
    /// Each EQ once, however many of the sounds go through it, most first.
    pub shares: Vec<Share>,
}

/// What's between some sounds and the master.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundTraced {
    /// What stands out, in plain words.
    pub findings: Vec<String>,
    pub at: f64,
    /// The middle of each third of an octave the curves are at, 20 Hz to
    /// 20 kHz.
    pub hz: Vec<f64>,
    /// The sounds, those of one drum beside each other.
    pub layers: Vec<LayerTraced>,
    pub stacks: Vec<Stack>,
    /// Sounds over the most one trace answers with.
    #[serde(default)]
    pub not_shown: usize,
}

impl SoundTraced {
    /// `layers` with their stacks and findings. Those of one drum are put
    /// beside each other, where the first of them is.
    #[must_use]
    pub fn of(at: f64, hz: Vec<f64>, layers: Vec<LayerTraced>) -> SoundTraced {
        let not_shown = layers.len().saturating_sub(MAX_LAYERS);
        let mut groups: Vec<(String, Vec<LayerTraced>)> = Vec::new();
        for layer in layers.into_iter().take(MAX_LAYERS) {
            let same = groups
                .iter_mut()
                .find(|(_, of)| layer.plays.is_some() && of[0].plays == layer.plays);
            match same {
                Some((_, of)) => of.push(layer),
                None => groups.push((layer.plays.clone().unwrap_or_else(|| layer.name.clone()), alloc::vec![layer])),
            }
        }
        let stacks: Vec<Stack> = groups.iter().flat_map(|(name, layers)| stacked(name, layers, &hz)).collect();
        let layers: Vec<LayerTraced> = groups.into_iter().flat_map(|(_, layers)| layers).collect();
        SoundTraced {
            findings: findings(&layers, &stacks),
            at,
            hz,
            layers,
            stacks,
            not_shown,
        }
    }
}

/// The EQs on `layers`' main ways, each once.
fn eqs(layers: &[LayerTraced]) -> Vec<&Step> {
    let mut out: Vec<&Step> = Vec::new();
    for step in layers.iter().filter_map(|layer| layer.ways.first()).flat_map(|way| &way.steps) {
        if !step.eq_db.is_empty() && !out.iter().any(|known| known.block == step.block && known.track == step.track) {
            out.push(step);
        }
    }
    out
}

/// The ranges two or more of the EQs on `layers`' main ways boost, or cut,
/// together: neighbouring thirds of an octave where at least two move by
/// [`MOVES_FROM_DB`] or more the same way.
#[must_use]
pub fn stacked(of: &str, layers: &[LayerTraced], hz: &[f64]) -> Vec<Stack> {
    let layers: Vec<LayerTraced> = layers
        .iter()
        .filter(|layer| layer.ways.first().is_some_and(|way| way.gain_db.is_some()))
        .cloned()
        .collect();
    let eqs = eqs(&layers);
    let mut out = Vec::new();
    for sign in [1.0, -1.0] {
        let moves = |step: &Step, band: usize| step.eq_db[band] * sign >= MOVES_FROM_DB;
        let many = |band: usize| eqs.iter().filter(|step| moves(step, band)).count() >= 2;
        let mut band = 0;
        while band < hz.len() {
            if !many(band) {
                band += 1;
                continue;
            }
            let from = band;
            while band < hz.len() && many(band) {
                band += 1;
            }
            let bands = from..band;
            let most = |db: &[f64]| db[bands.clone()].iter().map(|db| db * sign).fold(f64::MIN, f64::max) * sign;
            let mut shares: Vec<Share> = eqs
                .iter()
                .filter(|step| bands.clone().any(|band| moves(step, band)))
                .map(|step| Share {
                    track: step.track,
                    on: step.on.clone(),
                    name: step.name.clone(),
                    block: step.block.clone(),
                    db: most(&step.eq_db),
                })
                .collect();
            shares.sort_by(|a, b| (b.db * sign).total_cmp(&(a.db * sign)));
            let together = layers
                .iter()
                .filter_map(|layer| layer.ways.first())
                .map(|way| most(&way.eq_db) * sign);
            out.push(Stack {
                of: of.to_string(),
                from_hz: hz[from],
                to_hz: hz[band - 1],
                most_db: together.fold(f64::MIN, f64::max) * sign,
                shares,
            });
        }
    }
    out
}

fn said_hz(hz: f64) -> String {
    if hz < 1_000.0 {
        format!("{hz:.0} Hz")
    } else {
        format!("{:.1} kHz", hz / 1_000.0)
    }
}

/// What stands out, in plain words: the stacks, the largest first, then
/// what's silent and what's left out.
fn findings(layers: &[LayerTraced], stacks: &[Stack]) -> Vec<String> {
    let mut largest: Vec<&Stack> = stacks.iter().collect();
    let size = |stack: &Stack| stack.shares.iter().map(|share| share.db).sum::<f64>();
    let size = |stack: &Stack| if size(stack) < 0.0 { -size(stack) } else { size(stack) };
    largest.sort_by(|a, b| size(b).total_cmp(&size(a)));
    let mut out: Vec<String> = largest
        .into_iter()
        .map(|stack| {
            let each: Vec<String> = stack
                .shares
                .iter()
                .map(|share| format!("{} on {} {:+.1} dB", share.name, share.on, share.db))
                .collect();
            let how = if stack.most_db > 0.0 { "boosted" } else { "cut" };
            let range = if stack.from_hz == stack.to_hz {
                format!("around {}", said_hz(stack.from_hz))
            } else {
                format!("{} to {}", said_hz(stack.from_hz), said_hz(stack.to_hz))
            };
            format!("{}: {range} {how} by {} EQs: {}", stack.of, each.len(), each.join(", "))
        })
        .collect();
    for layer in layers {
        match layer.ways.first() {
            None => out.push(format!("{} doesn't reach the master", layer.name)),
            Some(way) if way.gain_db.is_none() => {
                let silent = way.steps.iter().find(|step| step.gain_db.is_none());
                let by = silent.map_or("", |step| step.on.as_str());
                out.push(format!("{} isn't heard: {by} is silent there", layer.name));
            }
            Some(_) => {}
        }
    }
    let mut left: Vec<String> = Vec::new();
    for one in layers.iter().filter_map(|layer| layer.ways.first()).flat_map(|way| &way.left_out) {
        let said = format!("{} on {} ({})", one.name, one.on, one.why.said());
        if !left.contains(&said) {
            left.push(said);
        }
    }
    if !left.is_empty() {
        out.push(format!("Not in the sums: {}", left.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const HZ: [f64; 4] = [50.0, 63.0, 80.0, 1_000.0];

    fn eq(track: u64, on: &str, block: &str, db: [f64; 4]) -> Step {
        Step {
            kind: StepKind::Eq,
            track: Some(TrackId(track)),
            on: on.into(),
            name: "EQ".into(),
            block: Some(block.into()),
            gain_db: Some(0.0),
            eq_db: db.to_vec(),
            automated: false,
        }
    }

    fn fader(gain_db: Option<f64>) -> Step {
        Step {
            kind: StepKind::Fader,
            eq_db: vec![],
            block: None,
            gain_db,
            ..eq(1, "Toms", "", [0.0; 4])
        }
    }

    fn layer(track: u64, name: &str, steps: Vec<Step>) -> LayerTraced {
        LayerTraced {
            track: TrackId(track),
            name: name.into(),
            plays: Some("Tom 1".into()),
            ways: vec![Way::of(vec![name.into()], steps, vec![], HZ.len())],
        }
    }

    /// A mic at +6, its sample at +4 and their folder at +3 on the same low
    /// note: three EQs, the folder's counted once, 9 dB at most on one.
    #[test]
    fn layers_of_one_drum_stack_their_boosts() {
        let folder = eq(9, "Toms", "30", [3.0, 3.0, 0.0, -2.0]);
        let layers = vec![
            layer(
                1,
                "Mic",
                vec![eq(1, "Mic", "10", [6.0, 2.0, 0.0, -3.0]), fader(Some(-5.0)), folder.clone()],
            ),
            layer(
                2,
                "Sample",
                vec![eq(2, "Sample", "20", [4.0, 0.0, 0.0, 0.0]), fader(Some(1.0)), folder],
            ),
        ];
        let traced = SoundTraced::of(0.0, HZ.to_vec(), layers);
        assert_eq!(traced.layers[0].ways[0].gain_db, Some(-5.0));
        assert_eq!(traced.layers[0].ways[0].eq_db, [9.0, 5.0, 0.0, -5.0]);
        let [low, mid] = traced.stacks.as_slice() else {
            panic!("{:?}", traced.stacks)
        };
        assert_eq!((low.from_hz, low.to_hz, low.most_db), (50.0, 63.0, 9.0));
        assert_eq!(low.shares.iter().map(|share| share.db).collect::<Vec<_>>(), [6.0, 4.0, 3.0]);
        assert_eq!((mid.from_hz, mid.most_db, mid.shares.len()), (1_000.0, -5.0, 2));
        assert_eq!(
            traced.findings[0],
            "Tom 1: 50 Hz to 63 Hz boosted by 3 EQs: EQ on Mic +6.0 dB, EQ on Sample +4.0 dB, EQ on Toms +3.0 dB"
        );
    }

    #[test]
    fn one_eq_is_no_stack_and_nor_are_two_against_each_other() {
        let against = layer(
            1,
            "Mic",
            vec![eq(1, "Mic", "1", [6.0, 0.0, 0.0, 0.0]), eq(1, "Mic", "2", [-6.0, 0.0, 0.0, 0.0])],
        );
        assert!(SoundTraced::of(0.0, HZ.to_vec(), vec![against]).stacks.is_empty());
    }

    /// A silent layer has no sum, says so, and is in no stack.
    #[test]
    fn a_silent_layer_stacks_with_nothing() {
        let boost = |track, name, block| eq(track, name, block, [6.0, 0.0, 0.0, 0.0]);
        let layers = vec![
            layer(1, "Mic", vec![boost(1, "Mic", "1")]),
            layer(2, "Sample", vec![boost(2, "Sample", "2"), fader(None)]),
        ];
        let traced = SoundTraced::of(0.0, HZ.to_vec(), layers);
        assert_eq!(traced.layers[1].ways[0].gain_db, None);
        assert!(traced.stacks.is_empty());
        assert_eq!(traced.findings, ["Sample isn't heard: Toms is silent there"]);
    }

    #[test]
    fn what_cannot_be_traced_is_refused() {
        let ask = |tracks, at| TraceSound { tracks, at, alone: false }.check();
        assert_eq!(ask(vec![], 0.0), Err(ListenError::NothingToMeasure));
        assert_eq!(ask(vec![TrackId(1)], -1.0), Err(ListenError::NotATime { at: -1.0 }));
        assert_eq!(ask(vec![TrackId(1)], 2.0), Ok(()));
    }
}
