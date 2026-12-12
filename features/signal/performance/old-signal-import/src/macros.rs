//! Old Signal's macro bar for an imported patch: its sixteen knobs in its
//! order and names (old Studio's guitar `macros.rs`), two rows of eight —
//!
//!   Gate · Pre-Comp · Pitch · Drive · Gain · Tone · Comp · Mod
//!   Motion · Boost · Delay · Reverb · Space · Clarity · Width · Output
//!
//! each on the imported blocks that do its job (the ids `convert` gives
//! them), set where their parameters already are so the first touch
//! doesn't jump. A knob whose blocks the patch doesn't play is still on the
//! bar, with nothing to move (old Signal showed it "off").

use signal::{Block, Macro, MacroMode, MacroTarget};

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

/// Where a knob with nothing to move rests: a level knob at off, a
/// relative or wet one at its middle.
#[derive(Clone, Copy)]
enum Rest {
    Off,
    Middle,
}

type Knob = (&'static str, Rest, &'static [(&'static str, &'static str, f32, Range)]);

/// (knob, its rest with no targets, its targets: block, parameter, the
/// parameter's value when the block doesn't set it, range).
const KNOBS: [Knob; 16] = {
    use Range::{Around, Span, Wet};
    use Rest::{Middle, Off};
    [
        ("Gate", Off, &[("gate", "threshold", -50.0, Span(-70.0, -30.0))]),
        ("Pre-Comp", Off, &[("precomp", "threshold", -20.0, Span(0.0, -40.0))]),
        ("Pitch", Off, &[("pitch", "mix", 0.5, Span(0.0, 1.0)), ("harmonizer", "mix", 0.5, Span(0.0, 1.0))]),
        (
            "Drive",
            Off,
            &[
                ("boost-pedal", "input_db", 0.0, Around(-12.0, 12.0)),
                ("drive-1", "input_db", 0.0, Around(-12.0, 12.0)),
                ("drive-2", "input_db", 0.0, Around(-12.0, 12.0)),
                ("drive-3", "input_db", 0.0, Around(-12.0, 12.0)),
            ],
        ),
        ("Gain", Middle, &[("amp", "input_db", 0.0, Around(-12.0, 12.0))]),
        // Dark to bright: the top band up as the bottom one comes down.
        ("Tone", Middle, &[("ampeq", "gain_5", 0.0, Around(-6.0, 6.0)), ("ampeq", "gain_1", 0.0, Around(4.0, -4.0))]),
        ("Comp", Off, &[("comp", "threshold", -24.0, Span(0.0, -40.0))]),
        ("Mod", Off, &[("chorus", "mix", 0.5, Wet), ("flanger", "mix", 0.5, Wet), ("premod", "mix", 0.5, Wet)]),
        ("Motion", Off, &[("trem", "depth", 0.5, Span(0.0, 1.0)), ("vibrato", "depth", 0.5, Span(0.0, 1.0))]),
        ("Boost", Off, &[("boost", "output_gain", 4.0, Span(0.0, 10.0))]),
        ("Delay", Middle, &[("delay", "mix", 0.3, Wet), ("delay2", "mix", 0.3, Wet)]),
        ("Reverb", Middle, &[("verb", "mix", 0.3, Wet), ("verb2", "mix", 0.3, Wet)]),
        // The whole wash: a little more feedback and decay.
        (
            "Space",
            Middle,
            &[("delay", "feedback", 0.3, Around(-0.15, 0.15)), ("verb", "decay", 0.5, Around(-0.15, 0.15)), ("verb2", "decay", 0.5, Around(-0.15, 0.15))],
        ),
        // The wet ducking under the playing.
        ("Clarity", Off, &[("delay", "duck", 0.0, Span(0.0, 1.0)), ("delay2", "duck", 0.0, Span(0.0, 1.0))]),
        ("Width", Middle, &[("verb", "width", 1.0, Span(0.0, 2.0)), ("verb2", "width", 1.0, Span(0.0, 2.0))]),
        ("Output", Middle, &[("limit", "in_gain", 0.0, Around(-12.0, 12.0))]),
    ]
};

/// The macro bar for a chain of `blocks`.
#[must_use]
pub fn macros(blocks: &[Block]) -> Vec<Macro> {
    KNOBS
        .iter()
        .map(|&(name, rest, targets)| {
            let mut value = None;
            let targets = targets
                .iter()
                .filter_map(|&(block, param, default, range)| {
                    let found = blocks.iter().find(|b| b.id == block)?;
                    #[allow(clippy::cast_possible_truncation)]
                    let now = found.params.get(param).map_or(default, |v| *v as f32);
                    let (min, max) = match range {
                        Range::Span(min, max) => (min, max),
                        Range::Around(lo, hi) => (now + lo, now + hi),
                        Range::Wet => (0.0, 2.0 * now),
                    };
                    value.get_or_insert_with(|| if max == min { 0.5 } else { f64::from(((now - min) / (max - min)).clamp(0.0, 1.0)) });
                    Some(MacroTarget { lane: "Main".into(), block: block.into(), param: param.into(), mode: MacroMode::Set, min, max })
                })
                .collect();
            let rest = match rest {
                Rest::Off => 0.0,
                Rest::Middle => 0.5,
            };
            Macro { name: name.into(), targets, value: parameters::Normalized::new(value.unwrap_or(rest)) }
        })
        .collect()
}
