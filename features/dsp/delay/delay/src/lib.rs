//! The delay's parameters, as `parameters` describes any processor's, and
//! the tables they're made from: the profiles (the delays a person picks,
//! [`profiles`]) and the engines behind them ([`DelayStyle`], [`Family`]),
//! moved here from `delay-dsp` so that a face needs no DSP.
//!
//! The ids, ranges, units, tapers and defaults are the plug-in's
//! (`plugin-core`'s `fx/delay.rs` at `740348db8`; `delay-view`'s
//! `tests/parameters.rs` holds the two equal). Like the reverb, the delay is
//! a stack of up to [`MAX_STAGES`]: [`parameters`] is one stage's, under
//! stage 1's ids, and [`stage_id`] names stage *n*'s.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod filters;
pub mod live;
pub mod profiles;
mod style;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Taper, Unit};

pub use self::style::{DelayStyle, Family};

/// How many stages the delay stack holds.
pub const MAX_STAGES: usize = 8;
/// The delay times' range, ms.
pub const MIN_TIME_MS: f64 = 1.0;
pub const MAX_TIME_MS: f64 = 4000.0;
/// How many note values a synced time picks from (`dsp_core::time::MusicalTime::COUNT`;
/// `delay-dsp`'s tests hold them equal).
pub const NOTE_VALUES: u32 = 21;
/// The note value both times start at: an eighth, as an index into
/// `dsp_core::time::MusicalTime::ALL`. A new delay plays it from the start
/// (`time_sync` is on).
///
/// Before, a new delay opened in milliseconds with a dotted eighth waiting
/// (10). A saved delay that leaves these values out is one of those:
/// `signal`'s `delay_times` keeps its times.
pub const DEFAULT_NOTE: u32 = 9;
/// The profile a new delay opens on.
pub const DEFAULT_PROFILE: &str = "digital";

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const PROFILE: &str = "profile";
    pub const TIME_LEFT: &str = "time_l";
    pub const TIME_RIGHT: &str = "time_r";
    pub const TIME_SYNC: &str = "time_sync";
    pub const NOTE_LEFT: &str = "div_l";
    pub const NOTE_RIGHT: &str = "div_r";
    pub const LINK: &str = "link";
    pub const FEEDBACK: &str = "feedback";
    pub const TONE: &str = "tone";
    pub const DRIVE: &str = "drive";
    pub const WOW: &str = "wow";
    pub const FLUTTER: &str = "flutter";
    pub const DUCK: &str = "duck";
    pub const MIX: &str = "mix";
    /// Fade in repeats before fading out the original at half travel.
    pub const UNITY_CENTER: &str = "unity_center";
    /// How far the repeats go down, dB, while something loud comes in
    /// ([`super::DUCK_OVER_DB`] over [`DUCK_FROM`] or more); 0: not at all.
    pub const DUCK_DEPTH: &str = "duck_depth";
    /// The input's level the repeats start to go down at, dBFS.
    pub const DUCK_FROM: &str = "duck_from";
    pub const CHARACTER_A: &str = "chara";
    pub const CHARACTER_B: &str = "charb";

    // The filters in the loop ([`crate::filters`]), each numbered from 1
    // by [`super::numbered`]: `fb_on_1` … `fb_pan_6`.
    pub const FILTER_ON: &str = "fb_on";
    pub const FILTER_SHAPE: &str = "fb_shape";
    pub const FILTER_FREQUENCY: &str = "fb_freq";
    pub const FILTER_GAIN: &str = "fb_gain";
    pub const FILTER_Q: &str = "fb_q";
    pub const FILTER_SLOPE: &str = "fb_slope";
    pub const FILTER_PAN: &str = "fb_pan";
    pub const FILTER_ROUTING: &str = "fb_routing";
    pub const FILTER_AUTO_MUTE: &str = "fb_automute";

    // The loop and the sides.
    pub const BOOST: &str = "fb_boost";
    pub const STEREO: &str = "stereo";
    pub const CROSS: &str = "fb_cross";
    pub const INVERT_LEFT: &str = "fb_inv_l";
    pub const INVERT_RIGHT: &str = "fb_inv_r";
    pub const PAN: &str = "pan";
    pub const WIDTH: &str = "width";

    // Holding, and colouring the repeats.
    pub const FREEZE: &str = "freeze";
    pub const DUCK_LOOP: &str = "fb_duck";
    pub const TIME_CHANGE: &str = "time_change";
    pub const DIFFUSION: &str = "diffusion";
    pub const DIFFUSION_SIZE: &str = "diff_size";
    pub const DIFFUSION_PLACE: &str = "diff_place";
    pub const PITCH: &str = "pitch";
    pub const PITCH_PLACE: &str = "pitch_place";

    // The placed taps, each numbered from 1 by [`super::numbered`]:
    // `tap_on_1` … `tap_pan_15`; the machine's own is `main_level`, `main_pan`.
    pub const TAPS: &str = "taps";
    pub const MAIN_LEVEL: &str = "main_level";
    pub const MAIN_PAN: &str = "main_pan";
    pub const TAP_ON: &str = "tap_on";
    pub const TAP_TIME: &str = "tap_time";
    pub const TAP_LEVEL: &str = "tap_level";
    pub const TAP_PAN: &str = "tap_pan";
}

/// How far over [`id::DUCK_FROM`] the input is when the repeats are down by
/// all of [`id::DUCK_DEPTH`], dB. In between they follow it evenly.
pub const DUCK_OVER_DB: f64 = 24.0;
/// How many taps are placed besides the machine's own.
pub const PLACED_TAPS: usize = 15;
/// How much feedback [`id::BOOST`] adds at its top: with the feedback at
/// its own top (1.1), 2.0 comes back.
pub const MAX_BOOST: f64 = 0.9;
/// How far [`id::PITCH`] shifts either way, semitones.
pub const MAX_PITCH: f64 = 24.0;
/// [`id::STEREO`]'s choices, by value (persisted: only append).
pub const STEREO_NAMES: [&str; 3] = ["Stereo", "Ping-Pong Left", "Ping-Pong Right"];
/// [`id::TIME_CHANGE`]'s: glide there, bending the pitch as a tape does,
/// or fade and be there.
pub const TIME_CHANGE_NAMES: [&str; 2] = ["Bend", "Keep Pitch"];
/// [`id::DIFFUSION_PLACE`]'s and [`id::PITCH_PLACE`]'s: again on every
/// trip round, or once on the way out.
pub const PLACE_NAMES: [&str; 2] = ["In the Loop", "After"];

/// One repeat, as each side plays it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Repeat {
    /// After the sound it repeats, ms, left and right: they differ only by
    /// the right side's lateness.
    pub time_ms: [f64; 2],
    /// Left and right, 1 as loud as the sound (before the output's level
    /// and the mix).
    pub level: [f64; 2],
    /// Whether it's upside down.
    pub inverted: [bool; 2],
    /// How many times it has been round the loop: 1 the first.
    pub trip: u32,
    /// A placed tap's number (from 1), or 0 for the machine's own.
    pub tap: u32,
}

/// The `n`th (from 1) of a numbered parameter: `fb_freq`, 2 is `fb_freq_2`.
#[must_use]
pub fn numbered(id: &str, n: usize) -> String {
    format!("{id}_{n}")
}

/// Stage `stage`'s (0 is the first) id for parameter `id`.
#[must_use]
pub fn stage_id(stage: usize, id: &str) -> String {
    if stage == 0 {
        String::from(id)
    } else {
        format!("s{}_{id}", stage + 1)
    }
}

/// nice-plug's `skew_factor(-1.6)`, 2^-1.6.
const SKEW_MINUS_1_6: f64 = 0.329_876_977_693_223_6;
/// nice-plug's `skew_factor(-2.0)` and `skew_factor(-1.5)`.
const SKEW_MINUS_2: f64 = 0.25;
const SKEW_MINUS_1_5: f64 = 0.353_553_390_593_273_8;

fn percent(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Percent, 0.0, 1.0, default)
}

fn time(id: &str, name: &str) -> Parameter {
    Parameter::new(id, name, Unit::Milliseconds, MIN_TIME_MS, MAX_TIME_MS, 375.0).with_taper(Taper::Skewed { factor: SKEW_MINUS_1_6 })
}

fn note(id: &str, name: &str) -> Parameter {
    Parameter::new(
        id,
        name,
        Unit::Number { decimals: 0 },
        0.0,
        f64::from(NOTE_VALUES - 1),
        f64::from(DEFAULT_NOTE),
    )
    .with_steps(NOTE_VALUES)
}

/// How many parameters one stage has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = place::DUCK_LEVEL + 2;

/// Where the groups of [`parameters`] start: a slot numbers a parameter by
/// its place, so a group is only ever added at the end.
pub mod place {
    /// The filters, one after the other, [`FILTER`] each.
    pub const FILTERS: usize = 16;
    pub const FILTER: usize = 7;
    /// How the filters are joined; the next is the auto mute.
    pub const FILTER_ROUTING: usize = FILTERS + crate::filters::BANDS * FILTER;
    /// The boost, the stereo mode, the cross, the two signs, pan and width.
    pub const SIDES: usize = FILTER_ROUTING + 2;
    /// Freeze, the loop's duck, how a time changes, the diffusion's three
    /// and the pitch's two.
    pub const COLOUR: usize = SIDES + 7;
    /// The taps' switch, the main one's level and pan, then the placed
    /// ones, [`TAP`] each.
    pub const TAPS: usize = COLOUR + 8;
    pub const TAP: usize = 4;
    pub const UNITY_CENTER: usize = TAPS + 3 + super::PLACED_TAPS * TAP;
    /// How far the input's level turns the repeats down, then from where.
    pub const DUCK_LEVEL: usize = UNITY_CENTER + 1;
}

/// Where parameter `id` (stage 1's) is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// One stage's parameters, under stage 1's ids, in the plug-in's order: a
/// parameter's place here is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    let names: Vec<&str> = profiles::PROFILES.iter().map(|p| p.name).collect();
    let default_profile = profiles::profile_index(DEFAULT_PROFILE).unwrap_or(0);
    let mut all = alloc::vec![
        Parameter {
            default: default_profile as f64,
            ..Parameter::choice(id::PROFILE, "Space", &names)
        },
        time(id::TIME_LEFT, "Time L"),
        time(id::TIME_RIGHT, "Time R"),
        Parameter::toggle(id::TIME_SYNC, "Time Sync", true),
        note(id::NOTE_LEFT, "Time L Div"),
        note(id::NOTE_RIGHT, "Time R Div"),
        Parameter::toggle(id::LINK, "Link", true),
        Parameter::new(id::FEEDBACK, "Feedback", Unit::Percent, 0.0, 1.1, 0.35),
        percent(id::TONE, "Tone", 0.5),
        percent(id::DRIVE, "Drive", 0.0),
        percent(id::WOW, "Wow", 0.0),
        percent(id::FLUTTER, "Flutter", 0.0),
        percent(id::DUCK, "Duck", 0.0),
        percent(id::MIX, "Mix", 0.35),
        percent(id::CHARACTER_A, "Character A", 0.5),
        percent(id::CHARACTER_B, "Character B", 0.5),
    ];
    for band in 0..filters::BANDS {
        all.extend(filter(band));
    }
    all.push(Parameter::choice(id::FILTER_ROUTING, "Filter Routing", &filters::Routing::NAMES));
    all.push(Parameter::toggle(id::FILTER_AUTO_MUTE, "Filter Auto Mute", false));
    all.extend([
        Parameter::new(id::BOOST, "Feedback Boost", Unit::Percent, 0.0, MAX_BOOST, 0.0),
        Parameter::choice(id::STEREO, "Stereo Mode", &STEREO_NAMES),
        percent(id::CROSS, "Cross Feedback", 0.0),
        Parameter::toggle(id::INVERT_LEFT, "Invert L", false),
        Parameter::toggle(id::INVERT_RIGHT, "Invert R", false),
        balance(id::PAN, "Wet Pan"),
        Parameter::new(id::WIDTH, "Width", Unit::Percent, 0.0, 2.0, 1.0),
        Parameter::toggle(id::FREEZE, "Freeze", false),
        Parameter::toggle(id::DUCK_LOOP, "Duck Loop", false),
        Parameter::choice(id::TIME_CHANGE, "Time Change", &TIME_CHANGE_NAMES),
        percent(id::DIFFUSION, "Diffusion", 0.0),
        percent(id::DIFFUSION_SIZE, "Diffusion Size", 0.5),
        Parameter::choice(id::DIFFUSION_PLACE, "Diffusion Place", &PLACE_NAMES),
        Parameter::new(id::PITCH, "Pitch", Unit::Semitones, -MAX_PITCH, MAX_PITCH, 0.0),
        Parameter::choice(id::PITCH_PLACE, "Pitch Place", &PLACE_NAMES),
        Parameter::toggle(id::TAPS, "Taps", false),
        percent(id::MAIN_LEVEL, "Main Level", 1.0),
        balance(id::MAIN_PAN, "Main Pan"),
    ]);
    for n in 1..=PLACED_TAPS {
        all.extend([
            Parameter::toggle(ParameterId::name(numbered(id::TAP_ON, n)), format!("Tap {n} On"), false),
            percent(
                &numbered(id::TAP_TIME, n),
                &format!("Tap {n} Time"),
                n as f64 / (PLACED_TAPS + 1) as f64,
            ),
            percent(&numbered(id::TAP_LEVEL, n), &format!("Tap {n} Level"), 0.5),
            balance(&numbered(id::TAP_PAN, n), &format!("Tap {n} Pan")),
        ]);
    }
    all.push(Parameter::toggle(id::UNITY_CENTER, "Unity at Center", false));
    all.push(Parameter::new(id::DUCK_DEPTH, "Duck Depth", Unit::Decibels, 0.0, 36.0, 0.0));
    all.push(Parameter::new(id::DUCK_FROM, "Duck From", Unit::Decibels, -72.0, 0.0, -48.0));
    all
}

fn balance(id: &str, name: &str) -> Parameter {
    Parameter::new(id, name, Unit::Balance, -1.0, 1.0, 0.0)
}

/// Filter `band`'s (from 0) parameters, as [`filters::Band::new`] has them.
fn filter(band: usize) -> [Parameter; place::FILTER] {
    let start = filters::Band::new(band);
    let n = band + 1;
    let id = |id: &str| ParameterId::name(numbered(id, n));
    [
        Parameter::toggle(id(id::FILTER_ON), format!("Filter {n} On"), start.on),
        Parameter {
            default: start.shape.to_index() as f64,
            ..Parameter::choice(id(id::FILTER_SHAPE), format!("Filter {n} Shape"), &filters::Shape::NAMES)
        },
        Parameter::new(
            id(id::FILTER_FREQUENCY),
            format!("Filter {n} Freq"),
            Unit::Hertz,
            filters::MIN_HZ,
            filters::MAX_HZ,
            start.hz,
        )
        .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::new(
            id(id::FILTER_GAIN),
            format!("Filter {n} Gain"),
            Unit::Decibels,
            -filters::MAX_GAIN_DB,
            filters::MAX_GAIN_DB,
            start.gain_db,
        ),
        Parameter::new(
            id(id::FILTER_Q),
            format!("Filter {n} Q"),
            Unit::Number { decimals: 2 },
            filters::MIN_Q,
            filters::MAX_Q,
            start.q,
        )
        .with_taper(Taper::Skewed { factor: SKEW_MINUS_1_5 }),
        Parameter {
            default: start.slope as f64,
            ..Parameter::choice(id(id::FILTER_SLOPE), format!("Filter {n} Slope"), &filters::SLOPE_NAMES)
        },
        balance(&numbered(id::FILTER_PAN, n), &format!("Filter {n} Pan")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
        let all = parameters();
        for p in &all {
            assert_eq!(p.check(), Ok(()), "{:?}", p.id);
        }
        let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        assert_eq!(all.len(), PARAMETER_COUNT);
        assert_eq!(position(id::PROFILE), Some(0));
        assert_eq!(position(id::MIX), Some(13));
        assert_eq!(position(id::CHARACTER_B), Some(place::FILTERS - 1));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn the_space_is_a_choice_of_every_profile_opening_on_digital() {
        let space = &parameters()[0];
        assert_eq!(space.step_count(), Some(profiles::PROFILES.len() as u32));
        assert_eq!(profiles::PROFILES[space.default as usize].id, DEFAULT_PROFILE);
    }

    /// A slot numbers a parameter by its place: these never move.
    #[test]
    fn every_group_starts_where_it_says() {
        for (id, at) in [
            (numbered(id::FILTER_ON, 1), 16),
            (numbered(id::FILTER_PAN, 1), 22),
            (numbered(id::FILTER_ON, 2), 23),
            (numbered(id::FILTER_PAN, 6), 57),
            (id::FILTER_ROUTING.into(), 58),
            (id::FILTER_AUTO_MUTE.into(), 59),
            (id::BOOST.into(), 60),
            (id::WIDTH.into(), 66),
            (id::FREEZE.into(), 67),
            (id::PITCH_PLACE.into(), 74),
            (id::TAPS.into(), 75),
            (id::MAIN_PAN.into(), 77),
            (numbered(id::TAP_ON, 1), 78),
            (numbered(id::TAP_PAN, 15), 137),
        ] {
            assert_eq!(position(&id), Some(at), "{id}");
        }
        assert_eq!((place::FILTER_ROUTING, place::SIDES, place::COLOUR, place::TAPS), (58, 60, 67, 75));
        assert_eq!(position(id::UNITY_CENTER), Some(138));
        assert_eq!(parameters()[138].default, 0.);
        assert_eq!(PARAMETER_COUNT, 141);
    }

    /// What was added since does nothing until it's turned: a delay saved
    /// without it plays as it did.
    #[test]
    fn everything_added_starts_out_of_the_way() {
        for p in &parameters()[place::FILTERS..] {
            let ParameterId::Name(id) = &p.id else { panic!("named ids only") };
            let off = [id::FILTER_ON, id::TAP_ON].iter().any(|on| id.starts_with(on)) || id == id::TAPS || id == id::PITCH;
            if off {
                assert_eq!(p.default, 0.0, "{id}");
            }
        }
    }

    #[test]
    fn stages_are_named_as_the_plugin_names_them() {
        assert_eq!(
            (stage_id(0, id::MIX), stage_id(2, id::MIX)),
            (String::from("mix"), String::from("s3_mix"))
        );
    }

    #[test]
    fn every_style_has_a_family_and_back() {
        for family in Family::ALL {
            assert!(family.styles().all(|style| style.family() == family));
        }
        for i in 0..DelayStyle::COUNT {
            assert_eq!(DelayStyle::from_index(i).to_index(), i);
        }
    }
}
