//! What one window's MIDI editor shows: the grid notes snap to and whether
//! they snap, the tool in hand, the panel open and how its dials are set
//! ([`panel`]), which lanes are under the roll ([`lanes`]), what its rows
//! are ([`rows`]), and where the
//! roll looks. **View state**, a window's own: never stored in the project, never
//! sent to anyone, never undone (as `timeline.set_zoom` is the arrangement's).
//!
//! Every change is a [`MidiEditorAction`], decided by one pure
//! [`MidiView::apply`]: the tool bar's grid and snap buttons, the lane's
//! name, the wheel, a key and `session do midi_editor.*` send the same
//! action.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cursor;
pub mod items;
pub mod lanes;
pub mod panel;
pub mod rows;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use item::ItemId;
use midi_item::tools::Groove;
use note_map::RowKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use cursor::EditCursor;
pub use items::{BandMark, Bands, ItemPress, ItemSet};
pub use lanes::{LANE_HEIGHT, LANE_HEIGHTS, LaneDraw, MidiLane, ShownLane};
pub use panel::{Asks, Dial, DialSpec, MidiPreset, Panel};
pub use rows::{MidiRows, NamedRows, RowText};

/// A sixteenth at 960 ticks a quarter: the grid an editor opens with.
pub const GRID: i64 = 240;

/// What the pointer does on the roll.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MidiTool {
    /// Selects, moves, resizes; keys held make it draw or copy.
    #[default]
    Pointer,
    /// Draws a note as long as the drag; on a note, the pointer.
    Draw,
    /// A note in every grid cell it goes over.
    Paint,
    /// The notes it goes over, gone.
    Erase,
    /// Cuts the notes it goes over at the grid line it was pressed by.
    Split,
    /// Joins the notes it goes over; one note, with the next on its pitch.
    Glue,
    /// Mutes the notes it goes over, or unmutes them.
    Mute,
    /// A note dragged up is louder, the selected ones with it.
    Loudness,
    /// Selects what a line drawn round holds.
    Lasso,
}

impl MidiTool {
    pub const ALL: [MidiTool; 9] = [
        MidiTool::Pointer,
        MidiTool::Draw,
        MidiTool::Paint,
        MidiTool::Erase,
        MidiTool::Split,
        MidiTool::Glue,
        MidiTool::Mute,
        MidiTool::Loudness,
        MidiTool::Lasso,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            MidiTool::Pointer => "Point",
            MidiTool::Draw => "Draw",
            MidiTool::Paint => "Paint",
            MidiTool::Erase => "Erase",
            MidiTool::Split => "Split",
            MidiTool::Glue => "Glue",
            MidiTool::Mute => "Mute",
            MidiTool::Loudness => "Louder",
            MidiTool::Lasso => "Lasso",
        }
    }
}

/// What a window's MIDI editor shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MidiView {
    /// The grid, in ticks (960 a quarter).
    #[serde(default = "grid")]
    pub grid: i64,
    /// Whether gestures snap to the grid.
    #[serde(default = "on")]
    pub snap: bool,
    /// Which of the item's controller lanes is shown, counted from 0 in
    /// the order the editor lists them; past the last, it wraps.
    #[serde(default)]
    pub lane: u32,
    /// The lanes shown, top first; none chosen: the one [`Self::lane`] says.
    #[serde(default)]
    pub lanes: Option<Vec<ShownLane>>,
    /// Where the roll looks, once someone moved it; none: fitted to the
    /// item's notes, whatever the editor's size.
    #[serde(default)]
    pub camera: Option<Camera>,
    /// The tool in hand, and the one held over it while its key is down.
    #[serde(default)]
    pub tool: MidiTool,
    #[serde(default)]
    pub held_tool: Option<MidiTool>,
    /// The panel open under the tool bar.
    #[serde(default)]
    pub panel: Option<Panel>,
    /// The dials not where they start.
    #[serde(default)]
    pub dials: BTreeMap<Dial, f64>,
    /// The feel quantise goes by instead of the grid.
    #[serde(default)]
    pub groove: Option<Groove>,
    /// The panels' settings kept by name.
    #[serde(default)]
    pub presets: Vec<MidiPreset>,
    /// The named rows' groups folded, and the one being changed.
    #[serde(default)]
    pub named: NamedRows,
    /// Which of the items open is in front, and those hidden and locked.
    #[serde(default)]
    pub items: ItemSet,
    /// Where the keys write and select from; none: the item's start.
    #[serde(default)]
    pub cursor: Option<EditCursor>,
    /// Whether what's edited is heard as it is.
    #[serde(default = "on")]
    pub hears: bool,
    /// Whether the items open are heard without the rest of the song.
    #[serde(default)]
    pub solo: bool,
    /// Whether a MIDI keyboard writes at the cursor, a grid cell a step.
    #[serde(default)]
    pub step: bool,
    /// Whether the notes are shown written too, on a staff over the roll.
    #[serde(default)]
    pub staff: bool,
    /// The item edited where it lies in the arrangement.
    #[serde(default)]
    pub inline: Option<Inline>,
}

/// An item edited where it lies in the arrangement, with the editor's
/// selection, grid and tools. One at a time, as there's one selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Inline {
    pub item: ItemId,
    /// The pitches its height shows; none: those of its notes, and a few
    /// more either side.
    #[serde(default)]
    pub rows: Option<PitchRange>,
}

/// Pitches from `low` up to `high`, both shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PitchRange {
    pub low: u8,
    pub high: u8,
}

impl PitchRange {
    /// The fewest rows an item is edited on.
    pub const LEAST: u8 = 5;

    /// How many rows it is.
    #[must_use]
    pub fn rows(self) -> u8 {
        self.high.saturating_sub(self.low).saturating_add(1)
    }

    /// The nearest range of as many rows with its lowest at `low`.
    #[must_use]
    pub fn from_low(self, low: i32) -> PitchRange {
        let rows = self.rows().min(128);
        let low = low.clamp(0, 128 - i32::from(rows)) as u8;
        PitchRange {
            low,
            high: low + (rows - 1),
        }
    }

    /// `rows` rows round the same middle, as near as the pitches there are.
    #[must_use]
    pub fn resized(self, rows: i32) -> PitchRange {
        let rows = rows.clamp(i32::from(Self::LEAST), 128);
        let low = (i32::from(self.low) + i32::from(self.high) + 1 - rows).div_euclid(2);
        PitchRange {
            low: 0,
            high: (rows - 1) as u8,
        }
        .from_low(low)
    }
}

fn grid() -> i64 {
    GRID
}

fn on() -> bool {
    true
}

impl Default for MidiView {
    fn default() -> MidiView {
        MidiView {
            grid: GRID,
            snap: true,
            lane: 0,
            lanes: None,
            camera: None,
            tool: MidiTool::Pointer,
            held_tool: None,
            panel: None,
            dials: BTreeMap::new(),
            groove: None,
            presets: Vec::new(),
            named: NamedRows::default(),
            items: ItemSet::default(),
            cursor: None,
            hears: true,
            solo: false,
            step: false,
            staff: false,
            inline: None,
        }
    }
}

/// Where the roll looks, on one item: another item opens fitted.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Camera {
    pub item: ItemId,
    /// Pixels a quarter note.
    pub zoom: f64,
    /// Pixels a key's row is tall.
    pub row: f64,
    /// The content tick at the roll's left edge: before 0 only where
    /// another open item plays earlier.
    pub left: f64,
    /// The pitch line at the roll's top edge: 128 puts 127's row first.
    pub top: f64,
}

impl Camera {
    /// Why this camera can't be looked through, if it can't.
    fn fault(&self) -> Option<MidiEditorError> {
        let finite = [self.zoom, self.row, self.left, self.top].iter().all(|n| n.is_finite());
        if !finite || self.zoom <= 0.0 || self.row <= 0.0 {
            return Some(MidiEditorError::NoSuchCamera);
        }
        None
    }
}

/// As JSON `{"action": "set_midi_grid", "ticks": 480}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MidiEditorAction {
    /// The grid, in ticks (the tool bar's divisions: 3840 a bar of 4/4,
    /// 240 a sixteenth, 320 an eighth-note triplet).
    SetMidiGrid { ticks: i64 },
    /// Snapping on or off.
    SetMidiSnap { on: bool },
    /// Snapping on when off, off when on (the tool bar's Snap button).
    ToggleMidiSnap,
    /// The controller lane `index` shown (from 0, in the editor's order), alone.
    ShowMidiLane { index: u32 },
    /// The next controller lane shown, the first after the last; with lanes
    /// chosen, the top one put under the others.
    NextMidiLane,
    /// These lanes shown under the velocities, top first, each as tall as
    /// it says; none: the item's first.
    SetMidiLanes {
        #[serde(default)]
        lanes: Option<Vec<ShownLane>>,
    },
    /// The roll looking where `camera` says; none: fitted to the notes.
    SetMidiCamera {
        #[serde(default)]
        camera: Option<Camera>,
    },
    /// The tool in hand.
    SetMidiTool { tool: MidiTool },
    /// A tool over the one in hand while its key is down; none: let go.
    HoldMidiTool {
        #[serde(default)]
        tool: Option<MidiTool>,
    },
    /// The panel open under the tool bar; none: closed, its preview gone.
    SetMidiPanel {
        #[serde(default)]
        panel: Option<Panel>,
    },
    /// A dial turned to `value`, on its step; none: where it starts.
    SetMidiDial {
        dial: Dial,
        #[serde(default)]
        value: Option<f64>,
    },
    /// The feel quantise goes by; none: the grid.
    SetMidiGroove {
        #[serde(default)]
        groove: Option<Groove>,
    },
    /// The panel's dials as they are, kept under `name` (over one of that
    /// name there); no name: what they say.
    KeepMidiPreset {
        panel: Panel,
        #[serde(default)]
        name: Option<String>,
    },
    /// A kept panel opened, its dials as they were kept.
    RecallMidiPreset { panel: Panel, name: String },
    /// A kept panel's settings gone; the panel's dials stay as they are.
    ForgetMidiPreset { panel: Panel, name: String },
    /// A group of named rows put away under its header, or opened; neither
    /// said: the other way.
    FoldMidiRows {
        group: String,
        #[serde(default)]
        folded: Option<bool>,
    },
    /// The row the panel's names are for; none: no row.
    ChooseMidiRow {
        #[serde(default)]
        row: Option<RowKey>,
    },
    /// Which of the chosen row's names is being typed; none: done.
    TypeMidiRow {
        #[serde(default)]
        text: Option<RowText>,
    },
    /// The open item in front, the one edited; none: the first open.
    FocusMidiItem {
        #[serde(default)]
        item: Option<ItemId>,
    },
    /// The edit cursor put somewhere: where a key writes, and selects
    /// from; none: back at the item's start.
    SetMidiCursor {
        #[serde(default)]
        cursor: Option<EditCursor>,
    },
    /// An open item drawn behind the one in front, or not; neither said:
    /// the other way.
    ShowMidiItem {
        item: ItemId,
        #[serde(default)]
        shown: Option<bool>,
    },
    /// An open item kept from being edited with the others, or by a press
    /// on its notes; neither said: the other way.
    LockMidiItem {
        item: ItemId,
        #[serde(default)]
        locked: Option<bool>,
    },
    /// Notes heard as they're pressed, drawn, moved and stepped, or not;
    /// not said: the other way.
    HearMidiEdits {
        #[serde(default)]
        on: Option<bool>,
    },
    /// The items open in the editor heard alone, or with the song; not
    /// said: the other way.
    SoloMidiItems {
        #[serde(default)]
        on: Option<bool>,
    },
    /// Step input: a chord played on a MIDI keyboard written at the
    /// cursor, a grid cell long, and the cursor after it; not said: the
    /// other way.
    SetMidiStep {
        #[serde(default)]
        on: Option<bool>,
    },
    /// The notes shown written too, on a staff over the roll, and edited
    /// there; not said: the other way.
    SetMidiStaff {
        #[serde(default)]
        on: Option<bool>,
    },
    /// An item edited where it lies in the arrangement, in place of the one
    /// that was; none: no item is.
    EditMidiInline {
        #[serde(default)]
        item: Option<ItemId>,
    },
    /// The pitches the item edited in the arrangement shows; none: those of
    /// its notes.
    SetMidiInlineRows {
        #[serde(default)]
        rows: Option<PitchRange>,
    },
}

/// Why a MIDI editor action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MidiEditorError {
    #[error("a grid must be at least a tick")]
    NoGrid,
    #[error("a camera needs a finite zoom and row above 0, and a finite left edge")]
    NoSuchCamera,
    #[error("{dial:?} goes from {low} to {high}")]
    OutOfRange { dial: Dial, low: i32, high: i32 },
    #[error("a groove needs a step and a length")]
    EmptyGroove,
    #[error("a lane is on channels 0 to 15, once, and {} to {} pixels tall", LANE_HEIGHTS.0, LANE_HEIGHTS.1)]
    BadLanes,
    #[error("nothing is kept under the name {name}")]
    NoSuchPreset { name: String },
    #[error("a cursor is on a pitch from 0 to 127, at or after the item's first tick")]
    NoSuchCursor,
    #[error("choose a row before typing its name")]
    NoRowChosen,
    #[error("no item is edited in the arrangement")]
    NotInline,
    #[error("an item in the arrangement shows at least {} pitches, from 0 to 127", PitchRange::LEAST)]
    BadInlineRows,
}

/// `item` in `set`, or out of it.
fn put(set: &mut BTreeSet<ItemId>, item: ItemId, there: bool) {
    if there {
        set.insert(item);
    } else {
        set.remove(&item);
    }
}

impl MidiView {
    /// The view after `action`, or why it's refused.
    pub fn apply(&self, action: &MidiEditorAction) -> Result<MidiView, MidiEditorError> {
        let mut next = self.clone();
        match action {
            MidiEditorAction::SetMidiGrid { ticks } if *ticks < 1 => return Err(MidiEditorError::NoGrid),
            MidiEditorAction::SetMidiGrid { ticks } => next.grid = *ticks,
            MidiEditorAction::SetMidiSnap { on } => next.snap = *on,
            MidiEditorAction::ToggleMidiSnap => next.snap = !self.snap,
            MidiEditorAction::ShowMidiLane { index } => {
                next.lane = *index;
                next.lanes = None;
            }
            MidiEditorAction::NextMidiLane => match &mut next.lanes {
                Some(lanes) if !lanes.is_empty() => lanes.rotate_left(1),
                _ => next.lane = self.lane.wrapping_add(1),
            },
            MidiEditorAction::SetMidiLanes { lanes } => {
                let stack = lanes.as_deref().unwrap_or_default();
                let good = |(n, shown): (usize, &ShownLane)| {
                    let there = !matches!(shown.lane, MidiLane::Channel { channel, .. } if channel > 15);
                    there
                        && (LANE_HEIGHTS.0..=LANE_HEIGHTS.1).contains(&shown.height)
                        && stack[..n].iter().all(|other| other.lane != shown.lane)
                };
                if !stack.iter().enumerate().all(good) {
                    return Err(MidiEditorError::BadLanes);
                }
                next.lanes = lanes.clone();
            }
            MidiEditorAction::SetMidiCamera { camera } => {
                if let Some(fault) = camera.as_ref().and_then(Camera::fault) {
                    return Err(fault);
                }
                next.camera = *camera;
            }
            MidiEditorAction::SetMidiTool { tool } => next.tool = *tool,
            MidiEditorAction::HoldMidiTool { tool } => next.held_tool = *tool,
            MidiEditorAction::SetMidiPanel { panel } => next.panel = *panel,
            MidiEditorAction::SetMidiDial { dial, value } => {
                let spec = dial.spec();
                match value {
                    Some(value) if !(spec.low..=spec.high).contains(value) => {
                        return Err(MidiEditorError::OutOfRange {
                            dial: *dial,
                            low: spec.low as i32,
                            high: spec.high as i32,
                        });
                    }
                    Some(value) => next.turn(*dial, *value),
                    None => next.turn(*dial, spec.start),
                }
            }
            MidiEditorAction::SetMidiGroove { groove } => {
                if groove.as_ref().is_some_and(|groove| groove.steps.is_empty() || groove.length < 1) {
                    return Err(MidiEditorError::EmptyGroove);
                }
                next.groove = groove.clone();
            }
            MidiEditorAction::KeepMidiPreset { panel, name } => {
                let kept = MidiPreset {
                    name: name.clone().unwrap_or_else(|| self.preset_name(*panel)),
                    panel: *panel,
                    dials: self.set_dials(*panel),
                };
                next.forget(*panel, &kept.name);
                next.presets.push(kept);
            }
            MidiEditorAction::RecallMidiPreset { panel, name } => {
                let kept = self
                    .preset(*panel, name)
                    .ok_or_else(|| MidiEditorError::NoSuchPreset { name: name.clone() })?;
                next.dials.retain(|dial, _| dial.spec().panel != *panel);
                next.dials.extend(kept.dials.clone());
                next.panel = Some(*panel);
            }
            MidiEditorAction::ForgetMidiPreset { panel, name } => {
                if self.preset(*panel, name).is_none() {
                    return Err(MidiEditorError::NoSuchPreset { name: name.clone() });
                }
                next.forget(*panel, name);
            }
            MidiEditorAction::FoldMidiRows { group, folded } => {
                let folds = folded.unwrap_or_else(|| !self.named.folded.contains(group));
                if folds {
                    next.named.folded.insert(group.clone());
                } else {
                    next.named.folded.remove(group);
                }
            }
            MidiEditorAction::ChooseMidiRow { row } => {
                (next.named.chosen, next.named.typing) = (*row, None);
            }
            MidiEditorAction::TypeMidiRow { text } => {
                if text.is_some() && self.named.chosen.is_none() {
                    return Err(MidiEditorError::NoRowChosen);
                }
                next.named.typing = *text;
            }
            MidiEditorAction::FocusMidiItem { item } => next.items.focus = *item,
            MidiEditorAction::SetMidiCursor { cursor } => {
                if cursor.is_some_and(|cursor| !cursor.is_somewhere()) {
                    return Err(MidiEditorError::NoSuchCursor);
                }
                next.cursor = *cursor;
            }
            MidiEditorAction::ShowMidiItem { item, shown } => {
                let hides = !shown.unwrap_or_else(|| self.items.hidden.contains(item));
                put(&mut next.items.hidden, *item, hides);
            }
            MidiEditorAction::LockMidiItem { item, locked } => {
                let locks = locked.unwrap_or_else(|| !self.items.locked.contains(item));
                put(&mut next.items.locked, *item, locks);
            }
            MidiEditorAction::HearMidiEdits { on } => next.hears = on.unwrap_or(!self.hears),
            MidiEditorAction::SoloMidiItems { on } => next.solo = on.unwrap_or(!self.solo),
            MidiEditorAction::SetMidiStep { on } => next.step = on.unwrap_or(!self.step),
            MidiEditorAction::SetMidiStaff { on } => {
                next.staff = on.unwrap_or(!self.staff);
                // What it's written with goes with it.
                if !next.staff && next.panel == Some(Panel::Marks) {
                    next.panel = None;
                }
            }
            // The one it is keeps its rows. A panel's preview isn't seen there.
            MidiEditorAction::EditMidiInline { item } => {
                if self.inlined() != *item {
                    next.inline = item.map(|item| Inline { item, rows: None });
                    next.panel = None;
                }
            }
            MidiEditorAction::SetMidiInlineRows { rows } => {
                if rows.is_some_and(|rows| rows.high > 127 || rows.low > rows.high || rows.rows() < PitchRange::LEAST) {
                    return Err(MidiEditorError::BadInlineRows);
                }
                next.inline.as_mut().ok_or(MidiEditorError::NotInline)?.rows = *rows;
            }
        }
        Ok(next)
    }

    /// The item edited where it lies in the arrangement.
    #[must_use]
    pub fn inlined(&self) -> Option<ItemId> {
        self.inline.map(|inline| inline.item)
    }

    /// `dial` at `value`, as it can hold it.
    pub fn turn(&mut self, dial: Dial, value: f64) {
        let spec = dial.spec();
        let value = spec.held(value);
        // Other rows are looked at from elsewhere.
        if dial == Dial::RowsShown && value != self.dial(dial) {
            self.camera = None;
        }
        if value == spec.start {
            self.dials.remove(&dial);
        } else {
            self.dials.insert(dial, value);
        }
    }

    /// The lanes under the roll, of an item with events in `has` (in the
    /// editor's order).
    #[must_use]
    pub fn shown_lanes(&self, has: &[(u8, midi_item::Lane)]) -> Vec<ShownLane> {
        match &self.lanes {
            Some(lanes) => lanes.clone(),
            None => has
                .get(self.lane as usize % has.len().max(1))
                .map(|(channel, what)| {
                    ShownLane::new(MidiLane::Channel {
                        channel: *channel,
                        what: *what,
                    })
                })
                .into_iter()
                .collect(),
        }
    }

    /// What the roll's rows are.
    #[must_use]
    pub fn rows(&self) -> MidiRows {
        MidiRows::ALL[(self.dial(Dial::RowsShown) as usize).min(MidiRows::ALL.len() - 1)]
    }

    /// The tool a press takes up now.
    #[must_use]
    pub fn tool_now(&self) -> MidiTool {
        self.held_tool.unwrap_or(self.tool)
    }

    /// `panel`'s dials kept as `name`.
    #[must_use]
    pub fn preset(&self, panel: Panel, name: &str) -> Option<&MidiPreset> {
        self.presets.iter().find(|kept| kept.panel == panel && kept.name == name)
    }

    fn forget(&mut self, panel: Panel, name: &str) {
        self.presets.retain(|kept| kept.panel != panel || kept.name != name);
    }

    /// The camera, if it was set on `item`: another item's is no use here.
    #[must_use]
    pub fn camera_on(&self, item: ItemId) -> Option<Camera> {
        self.camera.filter(|camera| camera.item == item)
    }
}

#[cfg(test)]
mod tests;
