//! The guitar starter: old Studio's Worship guitar profile, on the
//! rewrite's blocks.

use alloc::{borrow::ToOwned, format, string::String, vec, vec::Vec};

use signal::{Block, Chain, Layer};

use crate::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch, SwitchBank};

/// The amp captures' folders under `captures`.
const DELUXE: &str = "Fender Deluxe Reverb 1965";
const DUMBLE: &str = "Dumble ODS";

/// A choice's index in its engine's list (a block holds a choice as it).
mod profile {
    pub const DELAY_DIGITAL: f64 = 0.0;
    pub const DELAY_TAPE: f64 = 2.0;
    pub const DELAY_DIFFUSE: f64 = 13.0;
    pub const VERB_HALL: f64 = 1.0;
    pub const VERB_PLATE: f64 = 4.0;
    pub const VERB_ROOM: f64 = 7.0;
    pub const VERB_SPRING: f64 = 10.0;
    pub const VERB_CLOUD: f64 = 12.0;
    pub const VERB_BLOOM: f64 = 13.0;
    pub const MOD_CE2: f64 = 1.0;
    pub const MOD_OPTO: f64 = 16.0;
    pub const SAT_TRANSISTOR: f64 = 5.0;
    pub const PITCH_POLY_OCTAVE: f64 = 4.0;
}

/// The amp of a patch: a capture in `<captures>/<folder>/<file>`.
#[derive(Clone, Copy)]
struct Amp {
    folder: &'static str,
    file: &'static str,
    name: &'static str,
}

const CLEAN: Amp = Amp { folder: DELUXE, file: "CLEAN - Fender Deluxe Reverb 1965 _Hyper Accuracy_.nam", name: "Deluxe (Clean)" };
const EDGE: Amp = Amp { folder: DELUXE, file: "EDGY - Fender Deluxe Reverb 1965 _Hyper Accuracy_.nam", name: "Deluxe (Edge)" };
const CRANKED: Amp = Amp { folder: DELUXE, file: "CRANCKED - Fender Deluxe Reverb 1965 _Hyper Accuracy_.nam", name: "Deluxe (Cranked)" };
const LEAD: Amp = Amp { folder: DUMBLE, file: "Dumble ODS HiGain.nam", name: "Dumble ODS (Lead)" };

/// A delay or reverb: its engine profile, mix, and feedback or decay.
#[derive(Clone, Copy)]
struct Time {
    on: bool,
    profile: f64,
    mix: f64,
    /// Feedback for a delay, decay for a reverb.
    amount: f64,
    /// A delay's times, ms (dotted eighth and quarter at 120 BPM: 375, 500).
    ms: (f64, f64),
}

const fn time(profile: f64, mix: f64, amount: f64) -> Time {
    Time { on: true, profile, mix, amount, ms: (375.0, 375.0) }
}

const fn off(time: Time) -> Time {
    Time { on: false, ..time }
}

const fn at(time: Time, left: f64, right: f64) -> Time {
    Time { ms: (left, right), ..time }
}

/// One patch of the old profile, as its parts.
struct Scene {
    id: &'static str,
    name: &'static str,
    amp: Amp,
    /// The gate's threshold, dBFS.
    gate: f64,
    /// The pre-amp comp's threshold; `None`: there, off ("Comp Off").
    pre_comp: Option<f64>,
    /// The drive pedals' drive, 0..1; `None`: there, off.
    drive: Option<f64>,
    gain_db: f64,
    /// The post comp's threshold ("Live Glue", "Lead Sustain").
    comp: f64,
    /// The spring before the amp (old "Pre Verb", Fender Spring).
    spring: bool,
    /// The octaver: `Some(on)` where the patch has one.
    pitch: Option<bool>,
    /// The chorus's mix, and whether it's on.
    chorus: (bool, f64),
    /// The tremolo's depth, and whether it's on, where the patch has one.
    trem: Option<(bool, f64)>,
    /// A slow attack, for swells.
    swell: bool,
    delay: Time,
    verb: Time,
    /// The patch's level, dB (old `level_db`).
    level_db: f64,
}

/// A guitar rig for a worship set: old Studio's Worship profile (rig
/// preset "Deluxe + AC30") on the rewrite's blocks. Five stacks on the
/// main switches, Clean (Clean, Clean Verb, Clean Dry), Crunch (and
/// Dotted), Drive (and Dotted), Lead (and Quarter) and Ambient (and
/// Swells); held, switch 1 toggles the boost, 2 opens the tuner, 3 the
/// octaver, 4 the delay, 5 taps the tempo (the old keymap's boost, tuner,
/// fx and tap).
///
/// Each patch is input trim, gate, pre comp, the spring, the octaver,
/// the drive pedals, the amp (a NAM capture, the old rig's file names, in
/// `<captures>/<amp>/`), the amp EQ, comp, chorus, tremolo, a +4 dB
/// boost, delay, reverb and a limiter. Values are starting points.
#[must_use]
pub fn worship_guitar(captures: &str) -> Profile {
    let dry_delay = off(time(profile::DELAY_DIGITAL, 0.2, 0.3));
    let dry_verb = off(time(profile::VERB_PLATE, 0.15, 0.4));
    let clean = |id, name, delay, verb, level_db| Scene {
        id,
        name,
        amp: CLEAN,
        gate: -70.0,
        pre_comp: Some(-30.0),
        drive: None,
        gain_db: 0.0,
        comp: -23.0,
        spring: false,
        pitch: None,
        chorus: (false, 0.5),
        trem: None,
        swell: false,
        delay,
        verb,
        level_db,
    };
    let scenes = [
        clean("clean", "Clean", time(profile::DELAY_TAPE, 0.15, 0.25), time(profile::VERB_PLATE, 0.2, 0.4), 0.0),
        clean("clean-verb", "Clean Verb", time(profile::DELAY_TAPE, 0.15, 0.25), time(profile::VERB_HALL, 0.3, 0.6), -0.6),
        clean("clean-dry", "Clean Dry", dry_delay, dry_verb, -0.1),
        Scene {
            amp: EDGE,
            gate: -54.0,
            pre_comp: Some(-36.7),
            drive: Some(0.45),
            gain_db: 0.0,
            comp: -24.5,
            ..clean("crunch", "Crunch", dry_delay, dry_verb, 0.2)
        },
        Scene {
            amp: EDGE,
            gate: -54.0,
            pre_comp: Some(-36.7),
            drive: Some(0.45),
            comp: -24.5,
            ..clean(
                "crunch-dotted",
                "Crunch Dotted",
                at(time(profile::DELAY_DIGITAL, 0.35, 0.35), 375.0, 500.0),
                time(profile::VERB_ROOM, 0.15, 0.4),
                -0.7,
            )
        },
        Scene {
            amp: CRANKED,
            gate: -60.0,
            pre_comp: None,
            drive: Some(0.65),
            comp: -24.5,
            ..clean(
                "drive",
                "Drive",
                at(time(profile::DELAY_DIGITAL, 0.12, 0.3), 375.0, 500.0),
                time(profile::VERB_PLATE, 0.18, 0.32),
                0.1,
            )
        },
        Scene {
            amp: CRANKED,
            gate: -60.0,
            pre_comp: None,
            drive: Some(0.65),
            comp: -24.5,
            ..clean(
                "drive-dotted",
                "Drive Dotted",
                at(time(profile::DELAY_DIGITAL, 0.45, 0.35), 375.0, 500.0),
                time(profile::VERB_PLATE, 0.2, 0.4),
                -0.9,
            )
        },
        Scene {
            amp: LEAD,
            gate: -50.0,
            pre_comp: None,
            drive: None,
            gain_db: 0.0,
            comp: -28.0,
            pitch: Some(false),
            ..clean(
                "lead",
                "Lead",
                at(time(profile::DELAY_TAPE, 0.25, 0.3), 500.0, 500.0),
                time(profile::VERB_HALL, 0.2, 0.5),
                -0.2,
            )
        },
        Scene {
            amp: CRANKED,
            gate: -50.0,
            pre_comp: None,
            drive: Some(0.75),
            comp: -28.0,
            pitch: Some(false),
            ..clean(
                "lead-quarter",
                "Lead Quarter",
                at(time(profile::DELAY_DIGITAL, 0.25, 0.35), 500.0, 500.0),
                time(profile::VERB_ROOM, 0.15, 0.4),
                0.0,
            )
        },
        Scene {
            spring: true,
            chorus: (true, 0.4),
            trem: Some((false, 0.5)),
            ..clean(
                "ambient",
                "Ambient",
                time(profile::DELAY_DIFFUSE, 0.35, 0.5),
                time(profile::VERB_CLOUD, 0.45, 0.8),
                -1.4,
            )
        },
        Scene {
            pre_comp: Some(-36.0),
            spring: true,
            pitch: Some(true),
            chorus: (true, 0.4),
            trem: Some((true, 0.35)),
            swell: true,
            ..clean(
                "swells",
                "Swells",
                at(time(profile::DELAY_DIFFUSE, 0.4, 0.55), 500.0, 500.0),
                time(profile::VERB_BLOOM, 0.5, 0.85),
                -1.9,
            )
        },
    ];
    let patch = |id: &str| {
        let scene = scenes.iter().find(|scene| scene.id == id).expect("a scene of the list");
        let blocks = blocks(captures, scene);
        Patch {
            id: PatchId(id.into()),
            name: scene.name.into(),
            chain: chain(scene.name, blocks),
        }
    };
    let stack = |id: &str, name: &str, colour: &str, patches: &[&str]| Stack {
        id: StackId(id.into()),
        name: name.into(),
        colour: colour.into(),
        patches: patches.iter().map(|id| patch(id)).collect(),
        playing_patch: 0,
    };
    let stacks = vec![
        stack("clean", "Clean", "#3b82f6", &["clean", "clean-verb", "clean-dry"]),
        stack("crunch", "Crunch", "#f59e0b", &["crunch", "crunch-dotted"]),
        stack("drive", "Drive", "#f97316", &["drive", "drive-dotted"]),
        stack("lead", "Lead", "#ef4444", &["lead", "lead-quarter"]),
        stack("ambient", "Ambient", "#8b5cf6", &["ambient", "swells"]),
    ];
    let on = |id: &str| Switch::Stack(StackId(id.into()));
    let toggle = |name: &str, block: &str| Switch::Toggle {
        name: name.into(),
        patch_block: block.into(),
    };
    Profile {
        name: "Worship Guitar".into(),
        stacks,
        switches: SwitchBank {
            main: [on("clean"), on("crunch"), on("drive"), on("lead"), on("ambient")],
            hold: [toggle("Boost", "boost"), Switch::Tuner, toggle("Octave", "pitch"), toggle("Delay", "delay"), Switch::TapTempo],
        },
        playing: Playing {
            stack: StackId("clean".into()),
            patch: PatchId("clean".into()),
        },
        tempo_bpm: 120.0,
        // Old Signal's guitar rig, on the grid.
        layout: crate::layout::guitar(),
    }
}

/// Block `id` of `kind`, named, its values plain (a choice its index).
fn block(id: &str, kind: &str, name: &str, values: &[(&str, f64)]) -> Block {
    Block {
        name: name.into(),
        params: values.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        ..Block::signal(id, kind)
    }
}

fn bypassed(block: Block, bypass: bool) -> Block {
    Block { bypass, ..block }
}

/// Scene `scene`'s chain, front to back.
fn blocks(captures: &str, scene: &Scene) -> Vec<Block> {
    let mut blocks = vec![
        block("input", "eq", "Input", &[("output_gain", 0.0)]),
        block("gate", "gate", "Gate", &[("threshold", scene.gate)]),
        bypassed(
            block("precomp", "comp", "Pre Comp", &[("threshold", scene.pre_comp.unwrap_or(-30.0)), ("ratio", 3.0), ("attack", 18.0)]),
            scene.pre_comp.is_none(),
        ),
    ];
    if scene.swell {
        blocks.push(block("swell", "transient", "Swell", &[("attack", -24.0), ("attack_time", 50.0)]));
    }
    blocks.push(bypassed(
        block("spring", "reverb", "Pre Verb", &[("profile", profile::VERB_SPRING), ("mix", 0.2), ("decay", 0.4)]),
        !scene.spring,
    ));
    if let Some(on) = scene.pitch {
        blocks.push(bypassed(
            block("pitch", "pitch", "Octave", &[("semitones", 12.0), ("algo", profile::PITCH_POLY_OCTAVE), ("mix", 0.4)]),
            !on,
        ));
    }
    blocks.push(bypassed(
        block("drive", "saturation", "Drive", &[("profile", profile::SAT_TRANSISTOR), ("drive", scene.drive.unwrap_or(0.45))]),
        scene.drive.is_none(),
    ));
    let amp = scene.amp;
    blocks.push(Block {
        state: Some(format!("{captures}/{}/{}", amp.folder, amp.file)),
        ..block("amp", "nam", amp.name, &[("input_db", scene.gain_db), ("output_db", 0.0)])
    });
    blocks.extend([
        // Band 1 a low shelf, band 2 a high shelf: Tone tilts them.
        block("ampeq", "eq", "Amp EQ", &[("gain_1", 0.0), ("gain_2", 0.0)]),
        block("comp", "comp", "Comp", &[("threshold", scene.comp), ("ratio", 3.0)]),
        bypassed(
            block("chorus", "modulation", "Chorus", &[("profile", profile::MOD_CE2), ("mix", scene.chorus.1)]),
            !scene.chorus.0,
        ),
    ]);
    if let Some((on, depth)) = scene.trem {
        blocks.push(bypassed(
            block("trem", "modulation", "Tremolo", &[("profile", profile::MOD_OPTO), ("depth", depth), ("rate", 0.4)]),
            !on,
        ));
    }
    let (delay, verb) = (scene.delay, scene.verb);
    blocks.extend([
        // A clean +4 dB, held on switch 1 (bypassed until).
        bypassed(block("boost", "eq", "Boost", &[("output_gain", 4.0)]), true),
        bypassed(
            block(
                "delay",
                "delay",
                "Delay",
                &[
                    ("profile", delay.profile),
                    ("mix", delay.mix),
                    ("feedback", delay.amount),
                    ("link", if delay.ms.0 == delay.ms.1 { 1.0 } else { 0.0 }),
                    ("time_l", delay.ms.0),
                    ("time_r", delay.ms.1),
                ],
            ),
            !delay.on,
        ),
        bypassed(
            block("verb", "reverb", "Reverb", &[("profile", verb.profile), ("mix", verb.mix), ("decay", verb.amount), ("width", 1.0)]),
            !verb.on,
        ),
        block("limit", "limiter", "Limit", &[("in_gain", scene.level_db)]),
    ]);
    blocks
}

/// A stereo chain of `blocks` in one layer, its macro bar.
fn chain(name: &str, blocks: Vec<Block>) -> Chain {
    let macros = guitar_macros(&blocks);
    Chain {
        name: name.into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![Layer {
            name: "Main".into(),
            input: vec![0, 1],
            output: 0,
            blocks,
            ..Layer::default()
        }],
        macros,
        bypass: false,
    }
}

/// How a target's range sits on where its parameter is now.
#[derive(Clone, Copy)]
enum Range {
    /// From one plain value to another.
    Span(f32, f32),
    /// Around where it is: `now + lo` to `now + hi`.
    Around(f32, f32),
    /// A wet level: none to twice where it is (the bar's middle is now).
    Wet,
}

/// The guitar macro bar, old Studio's order and names: one knob for each
/// part the chain has, set where its parameters already are.
fn guitar_macros(blocks: &[Block]) -> Vec<signal::Macro> {
    use Range::{Around, Span, Wet};
    // (knob, its targets: block, parameter, range)
    let knobs: [(&str, &[(&str, &str, Range)]); 15] = [
        ("Input", &[("input", "output_gain", Around(-12.0, 12.0))]),
        ("Gate", &[("gate", "threshold", Span(-70.0, -30.0))]),
        ("Pre-Comp", &[("precomp", "threshold", Span(0.0, -40.0))]),
        ("Pitch", &[("pitch", "mix", Span(0.0, 1.0))]),
        ("Drive", &[("drive", "drive", Span(0.0, 1.0))]),
        ("Gain", &[("amp", "input_db", Around(-12.0, 12.0))]),
        // Dark to bright: the low shelf down as the high shelf comes up.
        ("Tone", &[("ampeq", "gain_2", Around(-6.0, 6.0)), ("ampeq", "gain_1", Around(4.0, -4.0))]),
        ("Comp", &[("comp", "threshold", Span(0.0, -40.0))]),
        ("Mod", &[("chorus", "mix", Wet)]),
        ("Motion", &[("trem", "depth", Span(0.0, 1.0))]),
        ("Boost", &[("boost", "output_gain", Span(0.0, 10.0))]),
        ("Delay", &[("delay", "mix", Wet)]),
        // The whole wash: the reverb's level, and a little of its decay.
        ("Space", &[("verb", "mix", Wet), ("verb", "decay", Around(-0.15, 0.15))]),
        ("Width", &[("verb", "width", Span(0.0, 2.0))]),
        ("Output", &[("limit", "in_gain", Around(-12.0, 12.0))]),
    ];
    knobs
        .iter()
        .filter_map(|&(name, targets)| {
            let mut value = None;
            let targets = targets
                .iter()
                .map(|&(block, param, range)| {
                    let found = blocks.iter().find(|b| b.id == block)?;
                    #[allow(clippy::cast_possible_truncation)]
                    let now = found.params.get(param).copied()? as f32;
                    let (min, max) = match range {
                        Span(min, max) => (min, max),
                        Around(lo, hi) => (now + lo, now + hi),
                        Wet => (0.0, 2.0 * now),
                    };
                    value.get_or_insert_with(|| if max == min { 0.5 } else { f64::from(((now - min) / (max - min)).clamp(0.0, 1.0)) });
                    Some(signal::MacroTarget {
                        lane: "Main".into(),
                        block: block.into(),
                        param: param.into(),
                        mode: signal::MacroMode::Set,
                        min,
                        max,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(signal::Macro {
                name: String::from(name),
                targets,
                value: parameters::Normalized::new(value?),
            })
        })
        .collect()
}
