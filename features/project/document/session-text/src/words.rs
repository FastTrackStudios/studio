//! Every enum the text names by a word, both ways. Writing is an
//! exhaustive `match`, so a new variant doesn't compile until it has a
//! word; reading looks the word up among every variant.

use automation::{EnvelopeTime, Mode, Placement};
use curve::Shape;
use group::{Family, Modifier, Role};
use item::FadeShape;
use mix_snapshot::Category;
use mixer::{Monitoring, PanMode, Record, SoloMode};
use recording::{LanePolicy, MidiMerge};
use routing::Tap;
use tempo_map::TempoShape;
use timebase::Timebase;

/// An enum written as one word.
pub trait Word: Sized + Copy + 'static {
    /// Every variant, for reading.
    const ALL: &'static [Self];
    /// What this kind of thing is called, in an error.
    const WHAT: &'static str;
    fn word(self) -> &'static str;

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|value| value.word() == word)
    }
}

impl Word for Record {
    const WHAT: &'static str = "a record mode (input or monitor-only)";
    const ALL: &'static [Self] = &[Record::Input, Record::MonitorOnly];

    fn word(self) -> &'static str {
        match self {
            Record::Input => "input",
            Record::MonitorOnly => "monitor-only",
        }
    }
}

impl Word for Monitoring {
    const ALL: &'static [Self] = &[Monitoring::Off, Monitoring::On, Monitoring::Auto];
    const WHAT: &'static str = "monitoring (off, on or auto)";
    fn word(self) -> &'static str {
        match self {
            Monitoring::Off => "off",
            Monitoring::On => "on",
            Monitoring::Auto => "auto",
        }
    }
}

impl Word for Tap {
    const ALL: &'static [Self] = &[Tap::PostFader, Tap::PreFader, Tap::PreFx];
    const WHAT: &'static str = "a tap (post-fader, pre-fader or pre-fx)";
    fn word(self) -> &'static str {
        match self {
            Tap::PostFader => "post-fader",
            Tap::PreFader => "pre-fader",
            Tap::PreFx => "pre-fx",
        }
    }
}

impl Word for TempoShape {
    const ALL: &'static [Self] = &[TempoShape::Hold, TempoShape::Linear, TempoShape::Bezier];
    const WHAT: &'static str = "a tempo shape (hold, linear or bezier)";
    fn word(self) -> &'static str {
        match self {
            TempoShape::Hold => "hold",
            TempoShape::Linear => "linear",
            TempoShape::Bezier => "bezier",
        }
    }
}

impl Word for curve::Scaling {
    const ALL: &'static [Self] = &[curve::Scaling::Amplitude, curve::Scaling::Fader];
    const WHAT: &'static str = "an envelope's scaling (amplitude or fader)";
    fn word(self) -> &'static str {
        match self {
            curve::Scaling::Amplitude => "amplitude",
            curve::Scaling::Fader => "fader",
        }
    }
}

impl Word for Shape {
    const ALL: &'static [Self] = &[
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ];
    const WHAT: &'static str = "a point shape (linear, square, slow-start-end, fast-start, fast-end or bezier)";
    fn word(self) -> &'static str {
        match self {
            Shape::Linear => "linear",
            Shape::Square => "square",
            Shape::SlowStartEnd => "slow-start-end",
            Shape::FastStart => "fast-start",
            Shape::FastEnd => "fast-end",
            Shape::Bezier => "bezier",
        }
    }
}

impl Word for Mode {
    const ALL: &'static [Self] = &[
        Mode::TrimRead,
        Mode::Read,
        Mode::Touch,
        Mode::Latch,
        Mode::LatchPreview,
        Mode::Write,
        Mode::Off,
    ];
    const WHAT: &'static str = "an automation mode (trim-read, read, touch, latch, latch-preview, write or off)";
    fn word(self) -> &'static str {
        match self {
            Mode::TrimRead => "trim-read",
            Mode::Read => "read",
            Mode::Touch => "touch",
            Mode::Latch => "latch",
            Mode::LatchPreview => "latch-preview",
            Mode::Write => "write",
            Mode::Off => "off",
        }
    }
}

impl Word for EnvelopeTime {
    const ALL: &'static [Self] = &[EnvelopeTime::Seconds, EnvelopeTime::Beats];
    const WHAT: &'static str = "what an envelope's times count (seconds or beats)";
    fn word(self) -> &'static str {
        match self {
            EnvelopeTime::Seconds => "seconds",
            EnvelopeTime::Beats => "beats",
        }
    }
}

impl Word for Placement {
    const ALL: &'static [Self] = &[Placement::Lane, Placement::OverMedia];
    const WHAT: &'static str = "where an envelope is drawn (lane or over-media)";
    fn word(self) -> &'static str {
        match self {
            Placement::Lane => "lane",
            Placement::OverMedia => "over-media",
        }
    }
}

impl Word for LanePolicy {
    const ALL: &'static [Self] = &[LanePolicy::LowestFree, LanePolicy::AlwaysNew];
    const WHAT: &'static str = "where takes go (lowest-free or always-new)";
    fn word(self) -> &'static str {
        match self {
            LanePolicy::LowestFree => "lowest-free",
            LanePolicy::AlwaysNew => "always-new",
        }
    }
}

impl Word for MidiMerge {
    const ALL: &'static [Self] = &[
        MidiMerge::NewTake,
        MidiMerge::Overdub,
        MidiMerge::Replace,
        MidiMerge::TouchReplace,
    ];
    const WHAT: &'static str = "where recorded MIDI goes (new-take, overdub, replace or touch-replace)";
    fn word(self) -> &'static str {
        match self {
            MidiMerge::NewTake => "new-take",
            MidiMerge::Overdub => "overdub",
            MidiMerge::Replace => "replace",
            MidiMerge::TouchReplace => "touch-replace",
        }
    }
}

impl Word for PanMode {
    const ALL: &'static [Self] = &[PanMode::Balance, PanMode::Classic, PanMode::StereoPan, PanMode::DualPan];
    const WHAT: &'static str = "a pan mode (balance, classic, stereo-pan or dual-pan)";
    fn word(self) -> &'static str {
        match self {
            PanMode::Balance => "balance",
            PanMode::Classic => "classic",
            PanMode::StereoPan => "stereo-pan",
            PanMode::DualPan => "dual-pan",
        }
    }
}

impl Word for SoloMode {
    const ALL: &'static [Self] = &[SoloMode::InPlace, SoloMode::IgnoreRouting, SoloMode::Pfl, SoloMode::Afl];
    const WHAT: &'static str = "a solo mode (in-place, ignore-routing, pfl or afl)";
    fn word(self) -> &'static str {
        match self {
            SoloMode::InPlace => "in-place",
            SoloMode::IgnoreRouting => "ignore-routing",
            SoloMode::Pfl => "pfl",
            SoloMode::Afl => "afl",
        }
    }
}

impl Word for Family {
    const ALL: &'static [Self] = &Family::ALL;
    const WHAT: &'static str = "a family (volume, vca, pan, width, mute, solo, record-arm, polarity, automation-mode or media-edit)";
    fn word(self) -> &'static str {
        match self {
            Family::Volume => "volume",
            Family::Vca => "vca",
            Family::Pan => "pan",
            Family::Width => "width",
            Family::Mute => "mute",
            Family::Solo => "solo",
            Family::RecordArm => "record-arm",
            Family::Polarity => "polarity",
            Family::AutomationMode => "automation-mode",
            Family::MediaEdit => "media-edit",
        }
    }
}

impl Word for Role {
    const ALL: &'static [Self] = &[Role::Lead, Role::Follow, Role::Both];
    const WHAT: &'static str = "a role (lead, follow or both)";
    fn word(self) -> &'static str {
        match self {
            Role::Lead => "lead",
            Role::Follow => "follow",
            Role::Both => "both",
        }
    }
}

impl Word for Modifier {
    const ALL: &'static [Self] = &[
        Modifier::VolumeReverse,
        Modifier::PanReverse,
        Modifier::WidthReverse,
        Modifier::NoLeadWhenFollow,
        Modifier::VcaPreFx,
        Modifier::VolumeBalance,
    ];
    const WHAT: &'static str = "a modifier (volume-reverse, pan-reverse, width-reverse, no-lead-when-follow, vca-pre-fx or volume-balance)";
    fn word(self) -> &'static str {
        match self {
            Modifier::VolumeReverse => "volume-reverse",
            Modifier::PanReverse => "pan-reverse",
            Modifier::WidthReverse => "width-reverse",
            Modifier::NoLeadWhenFollow => "no-lead-when-follow",
            Modifier::VcaPreFx => "vca-pre-fx",
            Modifier::VolumeBalance => "volume-balance",
        }
    }
}

impl Word for Category {
    const ALL: &'static [Self] = &[
        Category::Volume,
        Category::Pan,
        Category::Width,
        Category::Mute,
        Category::Solo,
        Category::Polarity,
        Category::Sends,
        Category::FxEnabled,
        Category::FxParams,
        Category::FxState,
        Category::Automation,
    ];
    const WHAT: &'static str =
        "a category (volume, pan, width, mute, solo, polarity, sends, fx-enabled, fx-params, fx-state or automation)";
    fn word(self) -> &'static str {
        match self {
            Category::Volume => "volume",
            Category::Pan => "pan",
            Category::Width => "width",
            Category::Mute => "mute",
            Category::Solo => "solo",
            Category::Polarity => "polarity",
            Category::Sends => "sends",
            Category::FxEnabled => "fx-enabled",
            Category::FxParams => "fx-params",
            Category::Automation => "automation",
            Category::FxState => "fx-state",
        }
    }
}

impl Word for Timebase {
    const ALL: &'static [Self] = &[Timebase::Time, Timebase::Beats, Timebase::BeatsPosition, Timebase::BeatsStretch];
    const WHAT: &'static str = "a timebase (time, beats, beats-position or beats-stretch)";
    fn word(self) -> &'static str {
        match self {
            Timebase::Time => "time",
            Timebase::Beats => "beats",
            Timebase::BeatsPosition => "beats-position",
            Timebase::BeatsStretch => "beats-stretch",
        }
    }
}

impl Word for FadeShape {
    const ALL: &'static [Self] = &[
        FadeShape::Linear,
        FadeShape::FastStart,
        FadeShape::FastEnd,
        FadeShape::FastStartSteep,
        FadeShape::FastEndSteep,
        FadeShape::SlowStartEnd,
        FadeShape::SlowStartEndSteep,
        FadeShape::EqualPower,
    ];
    const WHAT: &'static str = "a fade shape (linear, fast-start, fast-end, fast-start-steep, fast-end-steep, slow-start-end, slow-start-end-steep or equal-power)";
    fn word(self) -> &'static str {
        match self {
            FadeShape::Linear => "linear",
            FadeShape::FastStart => "fast-start",
            FadeShape::FastEnd => "fast-end",
            FadeShape::FastStartSteep => "fast-start-steep",
            FadeShape::FastEndSteep => "fast-end-steep",
            FadeShape::SlowStartEnd => "slow-start-end",
            FadeShape::SlowStartEndSteep => "slow-start-end-steep",
            FadeShape::EqualPower => "equal-power",
        }
    }
}
