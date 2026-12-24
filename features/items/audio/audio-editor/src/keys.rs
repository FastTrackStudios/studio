//! What a key does in the editor: one named action each, sent alike by a
//! key, a button, an agent or a script to the editor shown.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::EditTool;

/// One thing a key does. As JSON `{"action": "zoom_in"}`; in a keymap
/// `audio_editor.zoom_in`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AudioKey {
    /// Closer, about the playhead or the middle.
    ZoomIn,
    /// Further out.
    ZoomOut,
    /// Every mic's lane taller.
    LanesTaller,
    /// Every mic's lane shorter.
    LanesShorter,
    /// The waves drawn taller in their lanes.
    WavesTaller,
    /// The waves drawn shorter in their lanes.
    WavesShorter,
    /// All of it on show.
    FitAll,
    /// The picked slices on show.
    FitSelection,
    /// The edit heard and shown, or the recording under it.
    SwitchSides,
    /// The hits of every drum, found.
    FindHits,
    /// The hit after picked, and gone to.
    NextHit,
    /// The hit before picked, and gone to.
    PreviousHit,
    /// Every hit picked.
    PickAllHits,
    /// Nothing picked.
    PickNone,
    /// The picked hits' markers taken away; their sound stays.
    DeleteHits,
    /// Kept by every search from now on; or, all of them kept already, not.
    LockHits,
    /// The picked hits' markers 1 ms earlier.
    NudgeEarlier,
    /// The picked hits' markers 1 ms later.
    NudgeLater,
    /// The picked hits' markers 10 ms earlier.
    NudgeFarEarlier,
    /// The picked hits' markers 10 ms later.
    NudgeFarLater,
    /// The pointer in hand: picks, and moves hits, edges and fades.
    ToolPointer,
    /// The slicing tool in hand.
    ToolSlice,
    /// The slipping tool in hand.
    ToolSlip,
    /// The trimming tool in hand.
    ToolTrim,
    /// The fading tool in hand.
    ToolFade,
    /// Every mic cut at the picked hits, else at the playhead.
    SliceHere,
    /// The gaps between the shown slices filled.
    FillShownGaps,
    /// The quantise bar, opened or put away.
    QuantiseBar,
    /// What the quantise bar says, done.
    Quantise,
    /// The list of places worth a listen, opened or put away.
    JudgeList,
    /// The next of those places, heard.
    NextPlace,
    /// The one before, heard.
    PreviousPlace,
    /// The place heard kept as it is.
    AcceptPlace,
    /// The place heard put back as recorded.
    PutBackPlace,
    /// The hit heard sent to the other line it could belong on.
    OtherLine,
}

/// How far a nudge moves a hit, ms.
pub const NUDGE: f64 = 1.0;
/// And one with Shift.
pub const FAR: f64 = 10.0;

impl AudioKey {
    /// Whether it changes the song, or which side of it is heard, rather
    /// than what's shown, picked or in hand.
    #[must_use]
    pub const fn edits(self) -> bool {
        matches!(
            self,
            AudioKey::SwitchSides
                | AudioKey::FindHits
                | AudioKey::DeleteHits
                | AudioKey::LockHits
                | AudioKey::NudgeEarlier
                | AudioKey::NudgeLater
                | AudioKey::NudgeFarEarlier
                | AudioKey::NudgeFarLater
                | AudioKey::SliceHere
                | AudioKey::FillShownGaps
                | AudioKey::Quantise
                | AudioKey::AcceptPlace
                | AudioKey::PutBackPlace
                | AudioKey::OtherLine
        )
    }

    /// The tool it takes in hand, if it's one of those.
    #[must_use]
    pub const fn tool(self) -> Option<EditTool> {
        match self {
            AudioKey::ToolPointer => Some(EditTool::Pointer),
            AudioKey::ToolSlice => Some(EditTool::Slice),
            AudioKey::ToolSlip => Some(EditTool::Slip),
            AudioKey::ToolTrim => Some(EditTool::Trim),
            AudioKey::ToolFade => Some(EditTool::Fade),
            _ => None,
        }
    }

    /// How far it moves the picked hits, ms; none, it doesn't.
    #[must_use]
    pub const fn nudge(self) -> Option<f64> {
        match self {
            AudioKey::NudgeEarlier => Some(-NUDGE),
            AudioKey::NudgeLater => Some(NUDGE),
            AudioKey::NudgeFarEarlier => Some(-FAR),
            AudioKey::NudgeFarLater => Some(FAR),
            _ => None,
        }
    }
}
