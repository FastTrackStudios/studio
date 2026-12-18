//! What one window's MIDI editor shows: the grid notes snap to and whether
//! they snap, which controller lane is under the roll, and where the roll
//! looks. **View state**, a window's own: never stored in the project, never
//! sent to anyone, never undone (as `timeline.set_zoom` is the arrangement's).
//!
//! Every change is a [`MidiEditorAction`], decided by one pure
//! [`MidiView::apply`]: the tool bar's grid and snap buttons, the lane's
//! name, the wheel, a key and `session do midi_editor.*` send the same
//! action.
#![no_std]
#![forbid(unsafe_code)]

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A sixteenth at 960 ticks a quarter: the grid an editor opens with.
pub const GRID: i64 = 240;

/// What a window's MIDI editor shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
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
    /// Where the roll looks, once someone moved it; none: fitted to the
    /// item's notes, whatever the editor's size.
    #[serde(default)]
    pub camera: Option<Camera>,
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
            camera: None,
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
    /// The content tick at the roll's left edge.
    pub left: f64,
    /// The pitch line at the roll's top edge: 128 puts 127's row first.
    pub top: f64,
}

impl Camera {
    /// Why this camera can't be looked through, if it can't.
    fn fault(&self) -> Option<MidiEditorError> {
        let finite = [self.zoom, self.row, self.left, self.top].iter().all(|n| n.is_finite());
        if !finite || self.zoom <= 0.0 || self.row <= 0.0 || self.left < 0.0 {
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
    /// The controller lane `index` shown (from 0, in the editor's order).
    ShowMidiLane { index: u32 },
    /// The next controller lane shown, the first after the last (a click
    /// on the lane's name).
    NextMidiLane,
    /// The roll looking where `camera` says; none: fitted to the notes.
    SetMidiCamera {
        #[serde(default)]
        camera: Option<Camera>,
    },
}

/// Why a MIDI editor action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MidiEditorError {
    #[error("a grid must be at least a tick")]
    NoGrid,
    #[error("a camera needs a finite zoom and row above 0, and a left edge at 0 or after")]
    NoSuchCamera,
}

impl MidiView {
    /// The view after `action`, or why it's refused.
    pub fn apply(&self, action: &MidiEditorAction) -> Result<MidiView, MidiEditorError> {
        let mut next = *self;
        match action {
            MidiEditorAction::SetMidiGrid { ticks } if *ticks < 1 => return Err(MidiEditorError::NoGrid),
            MidiEditorAction::SetMidiGrid { ticks } => next.grid = *ticks,
            MidiEditorAction::SetMidiSnap { on } => next.snap = *on,
            MidiEditorAction::ToggleMidiSnap => next.snap = !self.snap,
            MidiEditorAction::ShowMidiLane { index } => next.lane = *index,
            MidiEditorAction::NextMidiLane => next.lane = self.lane.wrapping_add(1),
            MidiEditorAction::SetMidiCamera { camera } => {
                if let Some(fault) = camera.as_ref().and_then(Camera::fault) {
                    return Err(fault);
                }
                next.camera = *camera;
            }
        }
        Ok(next)
    }

    /// The camera, if it was set on `item`: another item's is no use here.
    #[must_use]
    pub fn camera_on(&self, item: ItemId) -> Option<Camera> {
        self.camera.filter(|camera| camera.item == item)
    }
}

#[cfg(test)]
mod tests;
