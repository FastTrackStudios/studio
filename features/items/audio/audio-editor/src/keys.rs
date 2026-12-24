//! What a key does in the editor, by the name a keymap calls it.

use crate::EditTool;

/// One thing a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioKey {
    ZoomIn,
    ZoomOut,
    LanesTaller,
    LanesShorter,
    WavesTaller,
    WavesShorter,
    FitAll,
    FitSelection,
    /// The edit heard and shown, or the recording under it.
    SwitchSides,
    /// The hits of every drum, found.
    FindHits,
    NextHit,
    PreviousHit,
    PickAllHits,
    PickNone,
    /// The picked hits' markers taken away; their sound stays.
    DeleteHits,
    /// Kept by every search from now on; or, all of them kept already, not.
    LockHits,
    /// Moved [`NUDGE`] ms, or [`FAR`].
    NudgeEarlier,
    NudgeLater,
    NudgeFarEarlier,
    NudgeFarLater,
    /// The tool in hand.
    Tool(EditTool),
    /// Every mic cut at the picked hits, else at the playhead.
    SliceHere,
    /// The gaps between slices filled.
    FillGaps,
    /// The quantise bar, opened or put away.
    QuantiseBar,
    /// What it says, done.
    Quantise,
    /// The list of places worth a listen, opened or put away.
    Judge,
    /// The next of them, heard; and the one before.
    NextPlace,
    PreviousPlace,
    /// The one heard kept as it is, put back as recorded, or its hit sent
    /// to the other line it could belong on.
    AcceptPlace,
    PutBackPlace,
    OtherLine,
}

/// How far a nudge moves a hit, ms.
pub const NUDGE: f64 = 1.0;
/// And one with Shift.
pub const FAR: f64 = 10.0;

impl AudioKey {
    /// Each, as a keymap calls it.
    pub const NAMES: [(AudioKey, &'static str); 35] = [
        (AudioKey::ZoomIn, "audio_editor.zoom_in"),
        (AudioKey::ZoomOut, "audio_editor.zoom_out"),
        (AudioKey::LanesTaller, "audio_editor.lanes_taller"),
        (AudioKey::LanesShorter, "audio_editor.lanes_shorter"),
        (AudioKey::WavesTaller, "audio_editor.waves_taller"),
        (AudioKey::WavesShorter, "audio_editor.waves_shorter"),
        (AudioKey::FitAll, "audio_editor.fit_all"),
        (AudioKey::FitSelection, "audio_editor.fit_selection"),
        (AudioKey::SwitchSides, "audio_editor.switch_sides"),
        (AudioKey::FindHits, "audio_editor.find_hits"),
        (AudioKey::NextHit, "audio_editor.next_hit"),
        (AudioKey::PreviousHit, "audio_editor.previous_hit"),
        (AudioKey::PickAllHits, "audio_editor.pick_all_hits"),
        (AudioKey::PickNone, "audio_editor.pick_none"),
        (AudioKey::DeleteHits, "audio_editor.delete_hits"),
        (AudioKey::LockHits, "audio_editor.lock_hits"),
        (AudioKey::NudgeEarlier, "audio_editor.nudge_earlier"),
        (AudioKey::NudgeLater, "audio_editor.nudge_later"),
        (AudioKey::NudgeFarEarlier, "audio_editor.nudge_far_earlier"),
        (AudioKey::NudgeFarLater, "audio_editor.nudge_far_later"),
        (AudioKey::Tool(EditTool::Pointer), "audio_editor.tool_pointer"),
        (AudioKey::Tool(EditTool::Slice), "audio_editor.tool_slice"),
        (AudioKey::Tool(EditTool::Slip), "audio_editor.tool_slip"),
        (AudioKey::Tool(EditTool::Trim), "audio_editor.tool_trim"),
        (AudioKey::Tool(EditTool::Fade), "audio_editor.tool_fade"),
        (AudioKey::SliceHere, "audio_editor.slice_here"),
        (AudioKey::FillGaps, "audio_editor.fill_gaps"),
        (AudioKey::QuantiseBar, "audio_editor.quantise_bar"),
        (AudioKey::Quantise, "audio_editor.quantise"),
        (AudioKey::Judge, "audio_editor.judge"),
        (AudioKey::NextPlace, "audio_editor.next_place"),
        (AudioKey::PreviousPlace, "audio_editor.previous_place"),
        (AudioKey::AcceptPlace, "audio_editor.accept_place"),
        (AudioKey::PutBackPlace, "audio_editor.put_back_place"),
        (AudioKey::OtherLine, "audio_editor.other_line"),
    ];

    /// The key a keymap's call names, if it's one of these.
    #[must_use]
    pub fn named(name: &str) -> Option<AudioKey> {
        AudioKey::NAMES.into_iter().find(|(_, called)| *called == name).map(|(key, _)| key)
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
