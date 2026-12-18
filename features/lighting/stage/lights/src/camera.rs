//! The 3D stage's camera by name: what a key bound in the keymap's
//! `stage` context asks of the stage shown (a preset picked, the view
//! saved, back to the preset, following the show's cuts), so the key,
//! `session do stage_camera.…` and MCP do the same thing. A drag, the
//! wheel and a double-click move the view by hand; these don't.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A camera action, as JSON `{"action": "recall_camera", "slot": 2}`.
/// Slots are the number keys, 0 to 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StageCameraAction {
    /// The view on slot `slot`'s preset, a cut (a number key).
    RecallCamera { slot: u8 },
    /// Back exactly to the preset the view was on, undoing what the hand
    /// did (Escape).
    CameraBack,
    /// The view saved as a preset of the venue's on `slot`'s key (Alt or
    /// Ctrl with a number), else on the first free one (Ctrl+S).
    SaveCamera {
        #[serde(default)]
        slot: Option<u8>,
    },
    /// "Follow cuts" turned over: on, a show's cut moves a view moved by
    /// hand; off (the default), it stays until a preset is picked (F).
    ToggleFollowCuts,
}

/// The highest slot a number key names.
pub const LAST_SLOT: u8 = 9;

impl StageCameraAction {
    /// Whether its slot, if it names one, is a number key's (0 to 9).
    #[must_use]
    pub fn is_valid(self) -> bool {
        match self {
            StageCameraAction::RecallCamera { slot } | StageCameraAction::SaveCamera { slot: Some(slot) } => slot <= LAST_SLOT,
            StageCameraAction::SaveCamera { slot: None } | StageCameraAction::CameraBack | StageCameraAction::ToggleFollowCuts => true,
        }
    }
}
