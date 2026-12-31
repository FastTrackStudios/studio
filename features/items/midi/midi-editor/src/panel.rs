//! The editor's panels (#840, #836): quantise, humanise, strum, length,
//! velocity, transpose, scale and filter. A panel is its [`Dial`]s, each a
//! number with a name, a range and a start; what they come to is one
//! `midi-item` edit ([`MidiView::edit`]). The editor draws that edit as a
//! preview while a dial turns and sends it once, when Apply is pressed: a
//! script that sets the dials gets the same edit.
//!
//! The filter is the logical editor: which notes, and what then happens to
//! them (another panel's edit, a mute, a removal). Any panel's dials are
//! kept under a name as a [`MidiPreset`].

use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};

use item::ItemId;
use midi_item::filter::{BeatPositions, InScale, NoteFilter, Span, Target};
use midi_item::tools::{Direction, Grid, QuantizeWhat, Scale, StrumShape, Toward};
use midi_item::{CurveShape, MidiItem, MidiItemAction, NoteId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use spelling::{KeySignature, Spelling};

use crate::MidiView;

/// A panel under the tool bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
    /// The tools, where the bar is too narrow to hold them.
    Tools,
    /// The grid's divisions, likewise.
    Grids,
    /// The panels themselves, likewise.
    Edits,
    Quantize,
    Humanize,
    Strum,
    Length,
    Velocity,
    Transpose,
    Scale,
    /// Which notes: those it leaves out are dimmed.
    Filter,
    /// The lanes to show, and what a drag over one draws.
    Lanes,
    /// What the roll's rows are, and the chosen one's names.
    Rows,
    /// The note maps there are, and what taking one does.
    Maps,
    /// The items open: in front, hidden, locked, and what edits reach.
    Items,
    /// How the selected notes are written: voice, staff, length, marks.
    Marks,
}

impl Panel {
    /// The panels with dials, in the order the bar offers them.
    pub const EDITS: [Panel; 8] = [
        Panel::Quantize,
        Panel::Humanize,
        Panel::Strum,
        Panel::Length,
        Panel::Velocity,
        Panel::Transpose,
        Panel::Scale,
        Panel::Filter,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Panel::Tools => "Tool",
            Panel::Grids => "Grid",
            Panel::Edits => "Edit",
            Panel::Quantize => "Quantize",
            Panel::Humanize => "Humanize",
            Panel::Strum => "Strum",
            Panel::Length => "Length",
            Panel::Velocity => "Velocity",
            Panel::Transpose => "Transpose",
            Panel::Scale => "Scale",
            Panel::Filter => "Filter",
            Panel::Lanes => "Lanes",
            Panel::Rows => "Rows",
            Panel::Maps => "Names",
            Panel::Items => "Items",
            Panel::Marks => "Marks",
        }
    }

    /// Its dials, in order.
    pub fn dials(self) -> impl Iterator<Item = &'static DialSpec> {
        DIALS.iter().filter(move |spec| spec.panel == self)
    }
}

/// One number a panel is set by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dial {
    /// How far notes go toward the grid, percent.
    QuantizeStrength,
    /// How late every second grid point is, percent of a shuffle.
    QuantizeSwing,
    /// 0 starts, 1 starts and ends, 2 starts and whole lengths.
    QuantizeWhat,
    /// With a groove: how much of its loudness and lengths, percent.
    QuantizeFeel,
    /// The most a start moves, ticks.
    HumanizeTiming,
    /// The most a velocity changes.
    HumanizeVelocity,
    /// Which of many outcomes.
    HumanizeVariation,
    /// First note to last, ticks.
    StrumSpread,
    /// 0 up, 1 down, 2 alternating.
    StrumDirection,
    /// Percent: 100 even, more slower at first.
    StrumCurve,
    /// How much louder the last note is.
    StrumTilt,
    /// Percent of what each length was.
    LengthScale,
    /// 0 no, 1 to the next note, 2 whole grid cells, 3 no overlaps.
    LengthFit,
    /// Percent of how far each is from the middle.
    VelocityScale,
    VelocityAdd,
    VelocityLow,
    VelocityHigh,
    /// 0 no, 1 from low to high, 2 from high to low.
    VelocityRamp,
    TransposeSemitones,
    TransposeOctaves,
    /// Steps of the scale.
    TransposeSteps,
    /// Notes off the scale onto it: 0 no, 1 nearest, 2 up, 3 down.
    TransposeSnap,
    /// 0 the item's key, else C (1) to B (12).
    ScaleRoot,
    /// Which of [`MODES`].
    ScaleMode,
    /// Whether the rows off the scale are dimmed.
    ScaleRows,
    /// Whether drawn notes go on the scale.
    ScaleLock,
    FilterPitchLow,
    FilterPitchHigh,
    FilterVelocityLow,
    FilterVelocityHigh,
    /// 0 anywhere, 1 on a beat, 2 off the beats, 3 on the grid, 4 every
    /// second grid cell.
    FilterPlace,
    /// 0 any, 1 in the scale, 2 off it.
    FilterScale,
    /// 0 any, else 1 to 16.
    FilterChannel,
    /// 0 any, 1 those playing, 2 those muted.
    FilterMuted,
    /// What then happens to them ([`THEN`]).
    FilterThen,
    /// What a drag over a lane draws ([`crate::LaneDraw::ALL`]).
    LaneDraw,
    /// How many times round a shape goes.
    LaneCycles,
    /// How a drawn point goes to the next: 0 as what's drawn has it, 1
    /// held, 2 straight, 3 smooth, 4 a fast start, 5 a fast end.
    LaneCurve,
    /// How many values a lane is drawn on, evenly over its range; under 2, all.
    LaneSteps,
    /// The controller the panel offers beside the usual ones.
    LaneController,
    /// What the rows are ([`crate::MidiRows::ALL`]).
    RowsShown,
    /// What a note map taken does: 0 names the rows, 1 rewrites the notes
    /// for it too.
    MapsThen,
    /// Whether every open item not locked is edited, or only the one in front.
    ItemsEdit,
    /// What a press on an item in the panel does ([`crate::ItemPress`]).
    ItemsPress,
    /// Whether an item's end moves to its last note's.
    ItemsEnd,
    /// What of the song is over the roll: its chords, its markers.
    Bands,
}

/// A dial's panel, name, range, step, where it starts, and its words when
/// its numbers are choices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialSpec {
    pub dial: Dial,
    pub panel: Panel,
    pub label: &'static str,
    pub low: f64,
    pub high: f64,
    pub step: f64,
    pub start: f64,
    pub unit: &'static str,
    pub words: &'static [&'static str],
}

const fn number(dial: Dial, panel: Panel, label: &'static str, (low, high): (f64, f64), start: f64, unit: &'static str) -> DialSpec {
    DialSpec {
        dial,
        panel,
        label,
        low,
        high,
        step: 1.0,
        start,
        unit,
        words: &[],
    }
}

const fn choice(dial: Dial, panel: Panel, label: &'static str, words: &'static [&'static str], start: f64) -> DialSpec {
    DialSpec {
        dial,
        panel,
        label,
        low: 0.0,
        high: words.len() as f64 - 1.0,
        step: 1.0,
        start,
        unit: "",
        words,
    }
}

const ROOTS: &[&str] = &["Item's key", "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

/// The scales a panel offers: a name, and its steps in semitones.
pub const MODES: [(&str, &[u8]); 10] = [
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Blues", &[0, 3, 5, 6, 7, 10]),
];
const MODE_NAMES: &[&str] = &[
    MODES[0].0, MODES[1].0, MODES[2].0, MODES[3].0, MODES[4].0, MODES[5].0, MODES[6].0, MODES[7].0, MODES[8].0, MODES[9].0,
];

/// What a filter does with the notes it finds.
pub const THEN: &[&str] = &[
    "Select",
    "Quantize",
    "Humanize",
    "Strum",
    "Length",
    "Velocity",
    "Transpose",
    "Mute",
    "Unmute",
    "Delete",
];

/// Every dial of every panel.
pub const DIALS: [DialSpec; 46] = {
    use Dial as D;
    use Panel as P;
    const PERCENT: (f64, f64) = (0.0, 100.0);
    const VELOCITY: (f64, f64) = (1.0, 127.0);
    const PITCH: (f64, f64) = (0.0, 127.0);
    [
        number(D::QuantizeStrength, P::Quantize, "Strength", PERCENT, 100.0, "%"),
        number(D::QuantizeSwing, P::Quantize, "Swing", PERCENT, 0.0, "%"),
        choice(
            D::QuantizeWhat,
            P::Quantize,
            "Move",
            &["Starts", "Starts, ends", "Starts, lengths"],
            0.0,
        ),
        number(D::QuantizeFeel, P::Quantize, "Feel", PERCENT, 100.0, "%"),
        number(D::HumanizeTiming, P::Humanize, "Timing", (0.0, 120.0), 20.0, ""),
        number(D::HumanizeVelocity, P::Humanize, "Velocity", (0.0, 64.0), 8.0, ""),
        number(D::HumanizeVariation, P::Humanize, "Variation", (1.0, 99.0), 1.0, ""),
        number(D::StrumSpread, P::Strum, "Spread", (0.0, 480.0), 60.0, ""),
        choice(D::StrumDirection, P::Strum, "Way", &["Up", "Down", "Both"], 0.0),
        number(D::StrumCurve, P::Strum, "Curve", (25.0, 400.0), 100.0, "%"),
        number(D::StrumTilt, P::Strum, "Tilt", (-64.0, 64.0), 0.0, ""),
        number(D::LengthScale, P::Length, "Scale", (5.0, 400.0), 100.0, "%"),
        choice(
            D::LengthFit,
            P::Length,
            "Fit",
            &["Off", "To the next", "Whole cells", "No overlap"],
            0.0,
        ),
        number(D::VelocityScale, P::Velocity, "Spread", (0.0, 200.0), 100.0, "%"),
        number(D::VelocityAdd, P::Velocity, "Add", (-127.0, 127.0), 0.0, ""),
        number(D::VelocityLow, P::Velocity, "Least", VELOCITY, 1.0, ""),
        number(D::VelocityHigh, P::Velocity, "Most", VELOCITY, 127.0, ""),
        choice(D::VelocityRamp, P::Velocity, "Ramp", &["Off", "Up", "Down"], 0.0),
        number(D::TransposeSemitones, P::Transpose, "Semitones", (-24.0, 24.0), 0.0, ""),
        number(D::TransposeOctaves, P::Transpose, "Octaves", (-5.0, 5.0), 0.0, ""),
        number(D::TransposeSteps, P::Transpose, "Scale steps", (-14.0, 14.0), 0.0, ""),
        choice(D::TransposeSnap, P::Transpose, "Onto scale", &["Off", "Nearest", "Up", "Down"], 0.0),
        choice(D::ScaleRoot, P::Scale, "Root", ROOTS, 0.0),
        choice(D::ScaleMode, P::Scale, "Scale", MODE_NAMES, 0.0),
        choice(
            D::ScaleRows,
            P::Scale,
            "Other rows",
            &["As they are", "Dimmed", "By the chord"],
            0.0,
        ),
        choice(D::ScaleLock, P::Scale, "Draw", &["Any note", "In the scale"], 0.0),
        number(D::FilterPitchLow, P::Filter, "Lowest", PITCH, 0.0, ""),
        number(D::FilterPitchHigh, P::Filter, "Highest", PITCH, 127.0, ""),
        number(D::FilterVelocityLow, P::Filter, "Softest", VELOCITY, 1.0, ""),
        number(D::FilterVelocityHigh, P::Filter, "Loudest", VELOCITY, 127.0, ""),
        choice(
            D::FilterPlace,
            P::Filter,
            "Where",
            &["Anywhere", "On beats", "Off beats", "On the grid", "Every 2nd cell"],
            0.0,
        ),
        choice(D::FilterScale, P::Filter, "Scale", &["Any", "In it", "Off it"], 0.0),
        number(D::FilterChannel, P::Filter, "Channel", (0.0, 16.0), 0.0, ""),
        choice(D::FilterMuted, P::Filter, "Muted", &["Any", "Playing", "Muted"], 0.0),
        choice(D::FilterThen, P::Filter, "Then", THEN, 0.0),
        choice(D::LaneDraw, P::Lanes, "Drag draws", crate::lanes::DRAWS, 0.0),
        number(D::LaneCycles, P::Lanes, "Cycles", (1.0, 64.0), 2.0, ""),
        choice(D::LaneCurve, P::Lanes, "Between", crate::lanes::CURVES, 0.0),
        number(D::LaneSteps, P::Lanes, "Steps", (0.0, 32.0), 0.0, ""),
        number(D::LaneController, P::Lanes, "Controller", PITCH, 74.0, ""),
        choice(D::RowsShown, P::Rows, "Rows", crate::rows::ROWS, 0.0),
        choice(D::MapsThen, P::Maps, "Taken", &["Names only", "Notes too"], 0.0),
        choice(D::ItemsEdit, P::Items, "Edit", crate::items::EDITS, 0.0),
        choice(D::ItemsPress, P::Items, "Press", crate::items::PRESSES, 0.0),
        choice(D::ItemsEnd, P::Items, "Item's end", crate::items::ENDS, 0.0),
        choice(D::Bands, P::Scale, "Song band", crate::items::BANDS, 0.0),
    ]
};

impl Dial {
    #[must_use]
    pub fn spec(self) -> &'static DialSpec {
        DIALS.iter().find(|spec| spec.dial == self).expect("every dial has its line")
    }
}

impl DialSpec {
    /// `value` as this dial can hold it: in its range, on its step.
    #[must_use]
    pub fn held(&self, value: f64) -> f64 {
        let steps = (value - self.low) / self.step;
        // `round` isn't in `core`: a cast cuts toward zero, and `steps` is
        // made positive first.
        let whole = (steps.max(0.0) + 0.5) as i64 as f64;
        (self.low + whole * self.step).clamp(self.low, self.high)
    }

    /// What it says at `value`.
    #[must_use]
    pub fn says(&self, value: f64) -> String {
        match self.words.get(value as usize) {
            Some(word) => (*word).into(),
            None if self.panel == Panel::Filter && self.dial == Dial::FilterChannel && value < 1.0 => "Any".into(),
            None => format!("{}{}", value as i64, self.unit),
        }
    }
}

/// A panel's dials kept under a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MidiPreset {
    pub name: String,
    pub panel: Panel,
    /// Only those not at their start.
    #[serde(default)]
    pub dials: BTreeMap<Dial, f64>,
}

/// What a panel does with its notes, before they're named.
#[derive(Debug, Clone, PartialEq)]
pub enum Asks {
    /// Nothing: its dials are where they start.
    Nothing,
    /// Only which notes: they'd be selected.
    Select(NoteFilter),
    Edit(MidiItemAction),
}

impl MidiView {
    /// Where `dial` is.
    #[must_use]
    pub fn dial(&self, dial: Dial) -> f64 {
        self.dials.get(&dial).copied().unwrap_or(dial.spec().start)
    }

    fn whole(&self, dial: Dial) -> i64 {
        self.dial(dial) as i64
    }

    fn part(&self, dial: Dial) -> f64 {
        self.dial(dial) / 100.0
    }

    /// The scale the panels, the rows and the drawn notes go by: the one
    /// chosen, else the item's key's.
    #[must_use]
    pub fn scale(&self, content: &MidiItem) -> Scale {
        let root = self.whole(Dial::ScaleRoot);
        let steps = MODES[self.whole(Dial::ScaleMode).clamp(0, MODES.len() as i64 - 1) as usize]
            .1
            .to_vec();
        if root > 0 {
            let minor = steps.contains(&3) && !steps.contains(&4);
            let key = KeySignature::fewest((root - 1) as u8, minor);
            return Scale { root: key.tonic, steps };
        }
        let key = content
            .events
            .values()
            .filter_map(|event| match event.body {
                midi_item::Body::Key { sharps, minor } => Some((event.at, KeySignature::from_sharps(i32::from(sharps), minor))),
                _ => None,
            })
            .min_by_key(|(at, _)| *at)
            .map_or(KeySignature::C_MAJOR, |(_, key)| key);
        let root: Spelling = key.tonic;
        match (self.whole(Dial::ScaleMode), key.minor) {
            (0, true) => Scale::minor(root),
            _ => Scale { root, steps },
        }
    }

    /// The notes the filter's dials mean.
    #[must_use]
    pub fn filter(&self, content: &MidiItem) -> NoteFilter {
        use Dial as D;
        let within = |low: Dial, high: Dial| {
            let (a, b) = (self.dial(low) as u8, self.dial(high) as u8);
            (a > low.spec().low as u8 || b < high.spec().high as u8).then(|| Span {
                low: a.min(b),
                high: a.max(b),
            })
        };
        let on = |division: i64, cycle: u32, steps: Vec<u32>| {
            Some(BeatPositions {
                grid: Grid::straight(division),
                cycle,
                steps,
            })
        };
        let beat = midi_item::TICKS_PER_QUARTER;
        NoteFilter {
            pitches: within(D::FilterPitchLow, D::FilterPitchHigh).map(|span| (span.low..=span.high).collect()),
            velocity: within(D::FilterVelocityLow, D::FilterVelocityHigh),
            channels: (self.whole(D::FilterChannel) > 0).then(|| vec![self.whole(D::FilterChannel) as u8 - 1]),
            beat_positions: match self.whole(D::FilterPlace) {
                1 => on(beat, 1, vec![0]),
                2 => {
                    // The grid's points inside a beat, the beat itself left out.
                    let inside = (beat / self.grid.max(1)).max(2);
                    on(beat / inside, inside as u32, (1..inside as u32).collect())
                }
                3 => on(self.grid, 1, vec![0]),
                4 => on(self.grid, 2, vec![1]),
                _ => None,
            },
            in_scale: match self.whole(D::FilterScale) {
                0 => None,
                which => Some(InScale {
                    scale: self.scale(content),
                    inside: which == 1,
                }),
            },
            muted: match self.whole(D::FilterMuted) {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            },
            ..NoteFilter::default()
        }
    }

    /// What the panel open asks of `content` (`item`'s): its edit of
    /// `notes` (every note when that's empty), or what it would select.
    #[must_use]
    pub fn asks(&self, item: ItemId, content: &MidiItem, notes: &[NoteId]) -> Asks {
        let Some(panel) = self.panel else { return Asks::Nothing };
        let (does, target) = if panel == Panel::Filter {
            let filter = self.filter(content);
            let then = self.whole(Dial::FilterThen);
            let target = Target::Where { filter: filter.clone() };
            let every = |action: MidiItemAction| (vec![action], target.clone());
            match THEN.get(then as usize).copied() {
                Some("Mute" | "Unmute") => every(MidiItemAction::SetNotesMuted {
                    id: item,
                    notes: Target::default(),
                    muted: THEN[then as usize] == "Mute",
                }),
                Some("Delete") => every(MidiItemAction::RemoveNotes {
                    id: item,
                    notes: Target::default(),
                }),
                Some(name) if then > 0 => {
                    let panel = Panel::EDITS.into_iter().find(|panel| panel.name() == name);
                    (panel.map_or_else(Vec::new, |panel| self.steps(panel, item, content)), target)
                }
                _ => return Asks::Select(filter),
            }
        } else {
            let target = if notes.is_empty() {
                Target::Where {
                    filter: NoteFilter::default(),
                }
            } else {
                Target::Notes(notes.to_vec())
            };
            (self.steps(panel, item, content), target)
        };
        if does.is_empty() || content.resolve(&target).is_empty() {
            return Asks::Nothing;
        }
        Asks::Edit(MidiItemAction::Transform {
            id: item,
            target,
            steps: does,
        })
    }

    /// `panel`'s edit as steps, those its dials leave alone left out.
    fn steps(&self, panel: Panel, id: ItemId, content: &MidiItem) -> Vec<MidiItemAction> {
        use Dial as D;
        use MidiItemAction as A;
        let notes = Target::default;
        let mut steps = Vec::new();
        match panel {
            Panel::Quantize => match &self.groove {
                Some(groove) => steps.push(A::QuantizeToGroove {
                    id,
                    notes: notes(),
                    groove: groove.clone(),
                    timing: self.part(D::QuantizeStrength),
                    velocity: self.part(D::QuantizeFeel),
                    length: self.part(D::QuantizeFeel),
                }),
                None => steps.push(A::QuantizeTo {
                    id,
                    notes: notes(),
                    grid: Grid {
                        division: self.grid,
                        offset: 0,
                        swing: self.part(D::QuantizeSwing),
                    },
                    strength: self.part(D::QuantizeStrength),
                    what: QuantizeWhat {
                        starts: true,
                        ends: self.whole(D::QuantizeWhat) == 1,
                        lengths: self.whole(D::QuantizeWhat) == 2,
                    },
                    within: 0,
                    leave: 0,
                }),
            },
            Panel::Humanize => steps.push(A::Humanize {
                id,
                notes: notes(),
                timing: self.whole(D::HumanizeTiming),
                velocity: self.whole(D::HumanizeVelocity) as u8,
                seed: self.whole(D::HumanizeVariation) as u64,
            }),
            Panel::Strum => steps.push(A::StrumChords {
                id,
                notes: notes(),
                shape: StrumShape {
                    spread: self.whole(D::StrumSpread),
                    direction: match self.whole(D::StrumDirection) {
                        1 => Direction::Down,
                        2 => Direction::Alternate,
                        _ => Direction::Up,
                    },
                    curve: self.part(D::StrumCurve),
                    velocity_tilt: self.whole(D::StrumTilt) as i32,
                    jitter: 0,
                },
                seed: 0,
            }),
            Panel::Length => {
                if self.whole(D::LengthScale) != 100 {
                    steps.push(A::ScaleNoteLength {
                        id,
                        notes: notes(),
                        factor: self.part(D::LengthScale),
                    });
                }
                match self.whole(D::LengthFit) {
                    1 => steps.push(A::Legato {
                        id,
                        notes: notes(),
                        gap: 0,
                    }),
                    2 => steps.push(A::FixLengthsToGrid {
                        id,
                        notes: notes(),
                        grid: self.grid,
                    }),
                    3 => steps.push(A::TrimOverlaps { id, notes: notes() }),
                    _ => {}
                }
            }
            Panel::Velocity => {
                let (a, b) = (self.whole(D::VelocityLow) as u8, self.whole(D::VelocityHigh) as u8);
                let (low, high) = (a.min(b), a.max(b));
                if self.whole(D::VelocityScale) != 100 {
                    steps.push(A::ScaleVelocity {
                        id,
                        notes: notes(),
                        pivot: 64,
                        factor: self.part(D::VelocityScale),
                    });
                }
                if self.whole(D::VelocityAdd) != 0 {
                    steps.push(A::NudgeVelocity {
                        id,
                        notes: notes(),
                        by: self.whole(D::VelocityAdd) as i32,
                    });
                }
                let ramp = |from: u8, to: u8| A::CurveVelocity {
                    id,
                    notes: notes(),
                    from,
                    to,
                    shape: CurveShape::Linear,
                };
                match self.whole(D::VelocityRamp) {
                    1 => steps.push(ramp(low, high)),
                    2 => steps.push(ramp(high, low)),
                    _ if (low, high) != (1, 127) => steps.push(A::LimitVelocity {
                        id,
                        notes: notes(),
                        low,
                        high,
                    }),
                    _ => {}
                }
            }
            Panel::Transpose => {
                let semitones = (self.whole(D::TransposeSemitones) + 12 * self.whole(D::TransposeOctaves)) as i32;
                if semitones != 0 {
                    steps.push(A::TransposeNotes {
                        id,
                        notes: notes(),
                        semitones,
                    });
                }
                if self.whole(D::TransposeSteps) != 0 {
                    steps.push(A::TransposeInKey {
                        id,
                        notes: notes(),
                        scale: self.scale(content),
                        steps: self.whole(D::TransposeSteps) as i32,
                    });
                }
                let toward = match self.whole(D::TransposeSnap) {
                    1 => Some(Toward::Nearest),
                    2 => Some(Toward::Up),
                    3 => Some(Toward::Down),
                    _ => None,
                };
                if let Some(toward) = toward {
                    steps.push(A::SnapToScale {
                        id,
                        notes: notes(),
                        scale: self.scale(content),
                        toward,
                    });
                }
            }
            Panel::Scale
            | Panel::Filter
            | Panel::Lanes
            | Panel::Tools
            | Panel::Grids
            | Panel::Edits
            | Panel::Rows
            | Panel::Maps
            | Panel::Items
            | Panel::Marks => {}
        }
        steps
    }

    /// The dials of `panel` (and, for a filter, of what it then does) that
    /// aren't where they start: what a preset keeps.
    #[must_use]
    pub fn set_dials(&self, panel: Panel) -> BTreeMap<Dial, f64> {
        let then = (panel == Panel::Filter)
            .then(|| THEN.get(self.whole(Dial::FilterThen) as usize))
            .flatten()
            .and_then(|name| Panel::EDITS.into_iter().find(|panel| panel.name() == *name));
        let scale = matches!(panel, Panel::Filter | Panel::Transpose).then_some(Panel::Scale);
        self.dials
            .iter()
            .filter(|(dial, _)| {
                let of = dial.spec().panel;
                of == panel || Some(of) == then || Some(of) == scale
            })
            .map(|(dial, value)| (*dial, *value))
            .collect()
    }

    /// A name for the panel's dials as they are: what they say, the dials
    /// where they start left out.
    #[must_use]
    pub fn preset_name(&self, panel: Panel) -> String {
        let says: Vec<String> = self
            .set_dials(panel)
            .iter()
            .map(|(dial, value)| {
                let spec = dial.spec();
                if spec.words.is_empty() {
                    format!("{} {}", spec.label, spec.says(*value))
                } else {
                    spec.says(*value)
                }
            })
            .collect();
        if says.is_empty() { panel.name().into() } else { says.join(", ") }
    }
}
