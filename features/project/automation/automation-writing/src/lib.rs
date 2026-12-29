//! What the automation modes **do while playing** (automation 07, #1103):
//! one state machine ([`next`]) that every hand goes through (the pointer,
//! a plug-in's own editor, a control surface, MIDI learn, an agent), and
//! the [`Writer`] service that runs it for each parameter being touched.
//!
//! A hand **begins** a touch, sends **values**, and **ends** it; the
//! transport **plays**, **stops**, **locates** and **wraps** a loop. For
//! each, [`next`] says what the parameter's touch becomes and what is to
//! be done ([`Effect`]): the engine holds the hand's value instead of the
//! envelope, glides back, a pass of values is recorded, and a finished
//! pass is written (thinned, as one undo step) by the writer.
//!
//! | Mode | Touched | Released | Stopped |
//! |---|---|---|---|
//! | read, off | heard, nothing written | back to the envelope | — |
//! | trim-read | an offset on the envelope, nothing written | the offset goes | — |
//! | touch | heard and written | glides back over `return` (written) | the pass ends |
//! | latch | heard and written | the last value goes on being written | the pass ends (then `write_on_stop`) |
//! | latch-preview | heard, nothing written | held until punched or the mode changes | still held |
//! | write | written all the time it plays, touched or not | the last value goes on | the pass ends |
//!
//! Writing needs the envelope **armed** and the transport **playing**; a
//! touch while stopped sets the control (and, with `record_when_stopped`,
//! a point at the playhead). A locate ends a pass; a loop's wrap ends one
//! and starts the next (latch goes on writing across it). Changing the
//! mode mid-pass ends the pass.
//!
//! The per-person override (REAPER's global automation override) is
//! **not** document state: it is the writer's, given with each context.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use automation::Mode;
use parameters::Address;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What the transport and the envelope are, for one step of [`next`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Context {
    /// The mode in force: the per-person override if there is one, else the
    /// envelope's track's.
    pub mode: Mode,
    /// The envelope is armed to be written.
    pub armed: bool,
    pub playing: bool,
}

impl Context {
    /// Whether a touch writes now: a writing mode, armed, playing.
    #[must_use]
    pub fn writes(&self) -> bool {
        self.armed && self.playing && matches!(self.mode, Mode::Touch | Mode::Latch | Mode::Write)
    }
}

/// Where one parameter's touch is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// No hand on it, nothing being written.
    #[default]
    Idle,
    /// A hand on it; `writing` while a pass is open; the last value it sent.
    Touched {
        writing: bool,
        #[serde(default)]
        last: Option<f64>,
    },
    /// Latch, released: the last value goes on being written until stop.
    Latched { last: f64 },
    /// Write mode, untouched, playing: the control's value is written.
    Writing,
    /// Latch-preview, released: `value` is heard, not written, until punched.
    Previewing { value: f64 },
}

/// What happens to a touch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", content = "value", rename_all = "snake_case")]
pub enum Event {
    /// A hand takes hold (a pointer down, a fader's touch sense).
    Begin,
    /// The hand's value (normalized or plain, as the envelope holds it).
    Value(f64),
    /// The hand lets go.
    End,
    Play,
    Stop,
    /// The playhead jumped.
    Locate,
    /// A loop went round.
    Wrap,
    /// Latch-preview: write what's previewed.
    Punch,
    /// The mode in force changed.
    ModeChanged,
}

/// What [`next`] says to do.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "effect", content = "value", rename_all = "snake_case")]
pub enum Effect {
    /// The engine plays this value instead of the envelope, from now.
    Hold(f64),
    /// The engine plays the envelope offset by this (trim-read).
    Trim(f64),
    /// The engine goes back to the envelope (a glide over `return`).
    Release,
    /// The control's own value is set (no envelope playing, or stopped).
    SetControl(f64),
    /// A pass begins: values from here are recorded.
    StartPass,
    /// This value is recorded at now.
    Record(f64),
    /// The value held goes on being recorded up to now (latch, write).
    RecordHeld,
    /// The glide back over `return` is recorded (touch's release).
    RecordReturn,
    /// The pass is finished: written, thinned, as one undo step;
    /// `on_stop`: and then `write_on_stop` is done.
    EndPass { on_stop: bool },
    /// Latch-preview: write this value from the playhead (or over the time
    /// selection) to the chosen extent.
    Punch(f64),
}

/// The rule: what `event` does to a touch in `phase`, in `context`.
#[must_use]
pub fn next(phase: Phase, event: Event, context: Context) -> (Phase, Vec<Effect>) {
    use Effect::*;
    use alloc::vec;
    let mode = context.mode;
    match (phase, event) {
        // ── nothing touched ──
        (Phase::Idle, Event::Begin) => {
            let writing = context.writes();
            (
                Phase::Touched { writing, last: None },
                if writing { vec![StartPass] } else { vec![] },
            )
        }
        (Phase::Idle, Event::Value(value)) => match mode {
            // A control without touch, in write mode while playing armed: written as it plays.
            Mode::Write if context.writes() => (Phase::Writing, vec![StartPass, Hold(value), Record(value)]),
            Mode::TrimRead if context.playing => (Phase::Idle, vec![Trim(value)]),
            _ => (Phase::Idle, vec![SetControl(value)]),
        },
        (Phase::Idle, Event::Play) if mode == Mode::Write && context.armed => (Phase::Writing, vec![StartPass]),
        (Phase::Idle, _) => (Phase::Idle, vec![]),

        // ── a hand on it ──
        (Phase::Touched { writing, .. }, Event::Value(value)) => {
            let touched = Phase::Touched {
                writing,
                last: Some(value),
            };
            let effects = match mode {
                Mode::TrimRead => vec![Trim(value)],
                Mode::LatchPreview => vec![Hold(value)],
                _ if writing => vec![Hold(value), Record(value)],
                _ if context.playing => vec![Hold(value)],
                _ => vec![SetControl(value)],
            };
            (touched, effects)
        }
        (Phase::Touched { writing: true, last }, Event::End) => match mode {
            Mode::Touch => (Phase::Idle, vec![RecordReturn, Release, EndPass { on_stop: false }]),
            Mode::Latch => (
                last.map_or(Phase::Idle, |last| Phase::Latched { last }),
                match last {
                    Some(_) => vec![],
                    None => vec![Release, EndPass { on_stop: false }],
                },
            ),
            Mode::Write => (Phase::Writing, vec![]),
            Mode::TrimRead | Mode::Read | Mode::LatchPreview | Mode::Off => (Phase::Idle, vec![Release, EndPass { on_stop: false }]),
        },
        (Phase::Touched { writing: false, last }, Event::End) => match (mode, last) {
            (Mode::LatchPreview, Some(value)) => (Phase::Previewing { value }, vec![]),
            _ if context.playing || mode == Mode::TrimRead => (Phase::Idle, vec![Release]),
            // Stopped: the control keeps what it was set to.
            _ => (Phase::Idle, vec![]),
        },
        (Phase::Touched { writing: true, last }, Event::Stop) => {
            let on_stop = matches!(mode, Mode::Latch);
            // Still in the hand, but nothing plays for it to hold: let go of, or
            // the envelope just written would never be heard.
            (
                Phase::Touched { writing: false, last },
                vec![RecordHeld, Release, EndPass { on_stop }],
            )
        }
        (
            Phase::Touched {
                writing: false,
                last: Some(last),
            },
            Event::Stop,
        ) if mode != Mode::LatchPreview => (
            Phase::Touched {
                writing: false,
                last: Some(last),
            },
            vec![Release],
        ),
        (Phase::Touched { writing: true, last }, Event::Locate | Event::Wrap) if context.writes() => (
            Phase::Touched { writing: true, last },
            vec![RecordHeld, EndPass { on_stop: false }, StartPass],
        ),
        // No longer writing (disarmed, or the mode changed under it): the pass just ends.
        (Phase::Touched { writing: true, last }, Event::Locate | Event::Wrap) => (
            Phase::Touched { writing: false, last },
            vec![RecordHeld, EndPass { on_stop: false }],
        ),
        (Phase::Touched { writing: true, last }, Event::ModeChanged) => (
            Phase::Touched { writing: false, last },
            vec![RecordHeld, EndPass { on_stop: false }],
        ),
        (Phase::Touched { writing: false, last }, Event::Play) if context.writes() => {
            // Held as play starts: written from here.
            let mut effects = vec![StartPass];
            effects.extend(last.into_iter().flat_map(|last| [Hold(last), Record(last)]));
            (Phase::Touched { writing: true, last }, effects)
        }
        (
            Phase::Touched {
                writing: false,
                last: Some(value),
            },
            Event::Punch,
        ) if mode == Mode::LatchPreview => (
            Phase::Touched {
                writing: false,
                last: Some(value),
            },
            vec![Punch(value)],
        ),
        (
            Phase::Touched { .. },
            Event::Begin | Event::Play | Event::Stop | Event::Locate | Event::Wrap | Event::Punch | Event::ModeChanged,
        ) => (phase, vec![]),

        // ── latch, released ──
        (Phase::Latched { last }, Event::Begin) => (
            Phase::Touched {
                writing: true,
                last: Some(last),
            },
            vec![],
        ),
        (Phase::Latched { .. }, Event::Value(value)) => (Phase::Latched { last: value }, vec![Hold(value), Record(value)]),
        (Phase::Latched { .. }, Event::Stop) => (Phase::Idle, vec![RecordHeld, Release, EndPass { on_stop: true }]),
        (Phase::Latched { .. }, Event::Locate | Event::ModeChanged) => (Phase::Idle, vec![RecordHeld, Release, EndPass { on_stop: false }]),
        (Phase::Latched { .. }, Event::Wrap) if context.writes() => (phase, vec![RecordHeld, EndPass { on_stop: false }, StartPass]),
        (Phase::Latched { .. }, Event::Wrap) => (Phase::Idle, vec![RecordHeld, Release, EndPass { on_stop: false }]),
        (Phase::Latched { .. }, Event::End | Event::Play | Event::Punch) => (phase, vec![]),

        // ── write mode, untouched ──
        (Phase::Writing, Event::Begin) => (Phase::Touched { writing: true, last: None }, vec![]),
        (Phase::Writing, Event::Value(value)) => (Phase::Writing, vec![Hold(value), Record(value)]),
        (Phase::Writing, Event::Stop) => (Phase::Idle, vec![RecordHeld, Release, EndPass { on_stop: false }]),
        (Phase::Writing, Event::Locate | Event::Wrap) if context.writes() => {
            (Phase::Writing, vec![RecordHeld, EndPass { on_stop: false }, StartPass])
        }
        (Phase::Writing, Event::Locate | Event::Wrap) => (Phase::Idle, vec![RecordHeld, Release, EndPass { on_stop: false }]),
        (Phase::Writing, Event::ModeChanged) => (Phase::Idle, vec![RecordHeld, Release, EndPass { on_stop: false }]),
        (Phase::Writing, Event::End | Event::Play | Event::Punch) => (Phase::Writing, vec![]),

        // ── latch-preview, released ──
        (Phase::Previewing { value }, Event::Punch) => (Phase::Idle, vec![Punch(value), Release]),
        (Phase::Previewing { value }, Event::Begin) => (
            Phase::Touched {
                writing: false,
                last: Some(value),
            },
            vec![],
        ),
        (Phase::Previewing { .. }, Event::Value(value)) => (Phase::Previewing { value }, vec![Hold(value)]),
        (Phase::Previewing { .. }, Event::ModeChanged) => (Phase::Idle, vec![Release]),
        (Phase::Previewing { .. }, Event::End | Event::Play | Event::Stop | Event::Locate | Event::Wrap) => (phase, vec![]),
    }
}

/// One control being ridden, as it is now: what a view draws of it before
/// it's written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UnderWay {
    pub address: Address,
    /// Its pass, a new one after each wrap or locate. None: held, but not
    /// written (a preview, or read).
    pub pass: Option<u64>,
    /// The value heard instead of the envelope's.
    pub held: Option<f64>,
    /// What the pass has so far: (seconds, value), in order. The last is
    /// held from there to now.
    pub values: Vec<(f64, f64)>,
}

/// How the writer writes: how long a touch's release glides back, how
/// finely a pass is thinned, what happens at stop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Writing {
    /// A touch's glide back to the envelope on release, in seconds
    /// (REAPER's automation return speed).
    pub return_seconds: f64,
    /// How far a thinned pass may stray from what was played, in the
    /// parameter's space (dB on a strip's gain).
    pub thin_tolerance: f64,
    pub write_on_stop: OnStop,
    /// A touch while stopped also writes a point at the playhead.
    pub record_when_stopped: bool,
    /// How long after its last value a touch from a source with no touch
    /// sense (a MIDI controller, OSC, an encoder) ends, in seconds.
    #[serde(default = "half_a_second")]
    pub untouched_seconds: f64,
}

fn half_a_second() -> f64 {
    0.5
}

impl Default for Writing {
    fn default() -> Writing {
        Writing {
            return_seconds: 0.25,
            thin_tolerance: 0.1,
            write_on_stop: OnStop::Nothing,
            record_when_stopped: false,
            untouched_seconds: 0.5,
        }
    }
}

/// What latch does when the transport stops (the epic's recommendation:
/// stop writing; the others as choices).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnStop {
    #[default]
    Nothing,
    /// The last value written on to the envelope's end.
    ToEnd,
    /// The last value written on to the envelope's next point.
    ToNextPoint,
}

/// A hand on one parameter, from [`Writer::begin`] to [`Writer::end`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Touch(pub u64);

/// What the transport did, as the writer hears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Play,
    Stop,
    Locate,
    Wrap,
}

/// Why a touch was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Refused {
    #[error("nothing answers for that parameter")]
    Unresolved,
    #[error("someone else holds that parameter")]
    Held,
    #[error("there's no touch {}", touch.0)]
    NoSuchTouch { touch: Touch },
}

/// The writer: every hand's touches go through it. Values carry the time
/// they were heard at (the engine's, latency compensated), in seconds on
/// the timeline.
#[architect::service(fake)]
pub trait Writer {
    /// A hand takes hold of the parameter at `address`.
    fn begin(&self, address: Address, at: f64) -> Result<Touch, Refused>;

    /// The hand's value at `at`.
    fn value(&self, touch: Touch, value: f64, at: f64) -> Result<(), Refused>;

    /// The hand lets go at `at`.
    fn end(&self, touch: Touch, at: f64) -> Result<(), Refused>;

    /// Latch-preview: write what's previewed on `address`, from `at`.
    fn punch(&self, address: Address, at: f64) -> Result<(), Refused>;

    /// What the transport did, at `at`.
    fn transport(&self, event: Transport, at: f64);

    /// A value from a source with no touch sense (a MIDI controller, OSC,
    /// an encoder): it begins a touch on `address` when none of its own is
    /// open, and that touch ends `untouched_seconds` after its last value
    /// ([`expire`](Writer::expire)). `heard` is when, in seconds on a clock
    /// that always runs: the playhead stands still, and jumps. Refused
    /// `Held` while a hand holds it.
    fn untouched(&self, address: Address, value: f64, at: f64, heard: f64) -> Result<(), Refused>;

    /// End, the playhead at `at`, the touches of sources with no touch
    /// sense that have been quiet for their timeout by `now`, on the clock
    /// their values were `heard` on.
    fn expire(&self, at: f64, now: f64);

    /// The touches open now, by parameter (what a view lights).
    #[traced(skip)]
    fn writing(&self) -> Vec<Address>;
}

/// Everything anyone can do to a touch, as an action: what the pointer, a
/// surface, MIDI learn and an agent all send. `at`: when it was heard, in
/// seconds on the timeline (the playhead now when not given). As JSON
/// `{"action": "begin_touch", "address": {"holder": {"track": 1}, "parameter": "volume"}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WritingAction {
    /// A hand takes hold of a parameter: answers the touch.
    BeginTouch {
        address: Address,
        #[serde(default)]
        at: Option<f64>,
    },
    /// The hand's value.
    TouchValue {
        touch: Touch,
        value: f64,
        #[serde(default)]
        at: Option<f64>,
    },
    /// A value from a controller with no touch sense: a touch begins on
    /// its first and ends a moment after its last.
    UntouchedValue {
        address: Address,
        value: f64,
        #[serde(default)]
        at: Option<f64>,
    },
    /// The hand lets go.
    EndTouch {
        touch: Touch,
        #[serde(default)]
        at: Option<f64>,
    },
    /// Latch-preview: write what's previewed on a parameter, from `at`.
    PunchPreview {
        address: Address,
        #[serde(default)]
        at: Option<f64>,
    },
    /// This person's override of every track's mode (REAPER's global
    /// override), or none: not saved with the song.
    SetModeOverride {
        #[serde(default)]
        mode: Option<Mode>,
    },
}

#[cfg(test)]
mod tests;
