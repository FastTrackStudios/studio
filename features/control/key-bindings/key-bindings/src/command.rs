//! Studio's own commands: what a key asks of the window, by name, where
//! what it does depends on what the window shows now (play/stop on whether
//! it plays, "next track" on which is selected). Old Studio's
//! `window_queue::Action` (`crates/studio-core/proto/daw-view/src/
//! window_queue.rs:20` at 6985ad98f), the part of it this window does.
//!
//! A binding names one as a call to `command.<name>` with its arguments
//! (`{"action": "command.step_track", "by": 1}`), beside the contracts'
//! actions: the profiles' REAPER ids are translated into them when read
//! (`key-profiles`), and the window turns each into its contracts'
//! actions from what it shows (`timeline-view-model`'s `commands`). A
//! command is not an action: nothing stores or undoes it, so it has no
//! line in `actions`' table; what it becomes does.

use alloc::{borrow::ToOwned, string::String};

use action_call::{Call, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The name a command's call starts with: `command.play_stop`.
pub const PREFIX: &str = "command.";

/// The mixer's kind of panel, as the window's dock names it.
pub const MIXER: &str = "mixer";

/// The 3D stage's panel kind, which [`Command::ToggleStage3d`] shows or hides.
pub const STAGE_3D: &str = "3d stage";

/// The browser's and the inspector's panel kinds, which
/// [`Command::ToggleBrowser`] and [`Command::ToggleInspector`] show or hide.
pub const BROWSER: &str = "browser";
pub const INSPECTOR: &str = "inspector";
/// The panel with the picked track's whole effect chain, which
/// [`Command::ToggleEffectChain`] shows or hides: its layers, macros and
/// modules, and the level between two effects.
pub const EFFECT_CHAIN: &str = "fx-row";
/// The panel with the comments on the mix, which [`Command::ToggleReview`]
/// shows or hides.
pub const REVIEW: &str = "review";

/// The Project Media Bay's, the FX Bay's, the Track Manager's and the
/// routing matrix's panel kinds, which [`Command::ToggleMediaBay`],
/// [`Command::ToggleFxBay`], [`Command::ToggleTrackManager`] and
/// [`Command::ToggleRoutingMatrix`] show or hide (REAPER's Project Bay,
/// Track Manager and Routing Matrix windows).
pub const MEDIA_BAY: &str = "media bay";
pub const FX_BAY: &str = "fx bay";
pub const TRACK_MANAGER: &str = "track manager";
pub const MARK_MANAGER: &str = "mark manager";
pub const TRACK_ORGANIZER: &str = "track organizer";
pub const BIG_CLOCK: &str = "big clock";
/// The performer's page, which [`Command::TogglePerformer`] shows or hides.
pub const PERFORMER: &str = "performer";
/// The Show page, which [`Command::ToggleShow`] shows or hides.
pub const SHOW: &str = "show";
/// The takes to look through, which [`Command::ToggleTakesPanel`] shows or hides.
pub const TAKES: &str = "takes";
/// What the song needs and collecting it, which [`Command::ToggleCollect`]
/// shows or hides.
pub const COLLECT: &str = "collect";
/// Who sits where and each player's click, which [`Command::TogglePlayers`]
/// opens.
pub const PLAYERS: &str = "players";
/// The clips launched from a grid, which [`Command::ToggleClips`] opens
/// beside the arrangement.
pub const CLIPS: &str = "clips";
/// The keyboard and pads to play from, which [`Command::ToggleKeyboard`]
/// opens.
pub const KEYBOARD: &str = "keyboard";
/// The buttons a show is run from, which [`Command::ToggleShowButtons`]
/// opens.
pub const SHOW_BUTTONS: &str = "show buttons";
pub const ENVELOPE_MANAGER: &str = "envelope manager";
pub const ROUTING_MATRIX: &str = "routing matrix";
/// The performance meter, which [`Command::TogglePerformance`] shows or hides.
pub const PERFORMANCE: &str = "performance";

/// The Clean Up window's panel kind, which [`Command::ToggleCleanUp`] shows or hides.
pub const CLEAN_UP: &str = "clean up";

/// The list of drum markers with no hit under them, which
/// [`Command::ToggleNoHitMarkers`] shows or hides.
pub const NO_HIT_MARKERS: &str = "no hit markers";

/// The mix check, which [`Command::ToggleMixCheck`] shows or hides.
pub const MIX_CHECK: &str = "mix check";

/// The Action List's panel kind, which [`Command::ToggleActionList`] shows
/// or hides (REAPER's Actions window, with its Mouse Modifiers).
pub const ACTION_LIST: &str = "action list";

/// What a key asks of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    /// Play, or stop when playing (REAPER 40044).
    PlayStop,
    /// Play from the playhead.
    Play,
    /// Stop playing.
    Stop,
    /// Play, or when playing stop where it's heard: a pause (40073, 1008).
    PlayPause,
    /// The playhead to the start (40042).
    GoToStart,
    /// The playhead to the song's end: its last item, region or marker (40043).
    GoToEnd,
    /// The playhead to the loop's start, or its end (40632, 40633).
    GoToLoopStart,
    /// The playhead to the loop's end (40633).
    GoToLoopEnd,
    /// The arrangement following the playhead, or not (40036).
    ToggleFollow,
    /// Start recording, or stop with the takes in (1013).
    ToggleRecording,
    /// Repeat (loop) on or off, over the time selection when there is one (1068).
    ToggleRepeat,
    /// The metronome on or off.
    ToggleMetronome,
    /// The edit cursor `by` bars on (back when below zero; 40837, 40838).
    MoveCursorBars { by: i32 },
    /// The edit cursor `by` beats on: the arrangement's grid step (40646, 40647).
    MoveCursorBeats { by: i32 },
    /// The edit cursor to the `by`th marker after it (before it below zero; 40173, 40172).
    StepMarker { by: i32 },
    /// The edit cursor to another region start, optionally on the sections lane only.
    StepRegion { by: i32, sections: bool },
    /// The edit cursor to marker `number` (the number on it, else the
    /// `number`th from the start; 40161 to 40170).
    GoToMarker { number: u32 },
    /// A marker at the edit cursor (40157).
    InsertMarker,
    /// Take back your last step.
    Undo,
    /// Do again what undo took back.
    Redo,
    /// The track `by` below the one selected first (above below zero),
    /// selected; with `extend`, added to the selection (40285, 40286, 40421, 40420).
    StepTrack {
        by: i32,
        #[serde(default)]
        extend: bool,
    },
    /// Every item (40035, 40182).
    SelectAllItems,
    /// Every item on the selected tracks (40528).
    SelectItemsOnSelectedTracks,
    /// Every item that overlaps the time selection (40717).
    SelectItemsInTimeSelection,
    /// The time selection over the selected items (40290).
    TimeSelectionToItems,
    /// Nothing selected: no time selection, items, tracks or marks (40020, 40289).
    ClearSelection,
    /// The selected items gone, as one step (40006, 40697).
    DeleteSelectedItems,
    /// The selected items under the edit cursor split there (40757).
    SplitAtCursor,
    /// Hold a copy of the selected items, or of what the razor areas cover (40698).
    CopyItems,
    /// The same, taken out (40699).
    CutItems,
    /// What was copied or cut, at the edit cursor (42398).
    PasteItems,
    /// The selected items again, right after themselves (41295).
    DuplicateItems,
    /// Duplicate selected tracks with their descendants (40062).
    DuplicateTracks,
    /// Put the selected tracks under a new folder.
    WrapTracks,
    /// Lift the children of selected folders one level.
    DissolveFolders,
    /// The selected items `by` steps later (earlier below zero; 40118, 40119).
    NudgeItems { by: i32, step: Step },
    /// The sound in the selected items `by` steps on under their edges (40123, 40124).
    SlipItems { by: i32, step: Step },
    /// The selected items' starts at the edit cursor (41305).
    TrimStartToCursor,
    /// The selected items' ends at the edit cursor (41311).
    TrimEndToCursor,
    /// The selected items fade in up to the edit cursor (40509).
    FadeInToCursor,
    /// The selected items fade out from the edit cursor (40510).
    FadeOutFromCursor,
    /// A crossfade wherever two of the selected items meet (40916).
    CrossfadeItems,
    /// Selected pieces of one recording that still line up made one again (40548).
    JoinItems,
    /// Show or hide selected tracks’ volume envelopes.
    ToggleVolumeEnvelope,
    /// Show or hide selected tracks’ pan envelopes.
    TogglePanEnvelope,
    /// Magnify waveforms without changing audio.
    PeaksUp,
    /// Reduce waveform magnification.
    PeaksDown,
    /// Move to the next zero crossing.
    NextZero,
    /// Move to the previous zero crossing.
    PreviousZero,
    /// Activate the take under the pointer.
    PlayHoveredTake,

    /// Copy selected items within the time selection if set.
    SmartCopy,
    /// Cut selected items within the time selection if set.
    SmartCut,
    /// Duplicate the selected part of the selected items.
    SmartDuplicate,

    /// Set each selected item’s peak to 0 dB.
    NormalizePeaks,
    /// Raise or lower selected items together to peak at 0 dB.
    NormalizeTogether,
    /// Cut just the selected time from the selected items.
    CutArea,
    /// Move the time selection earlier by its length.
    ShiftRangeLeft,
    /// Move the time selection later by its length.
    ShiftRangeRight,
    /// Move edit and play cursors to the project start.
    ProjectStart,
    /// Move edit and play cursors to the project end.
    ProjectEnd,
    /// Go to the previous marker or project start.
    PreviousMark,
    /// Go to the next marker or project end.
    NextMark,

    /// Add the Session EQ on the selected track.
    InsertEq,
    /// Add the Session compressor on the selected track.
    InsertCompressor,
    /// Move the cursor to the next grid division.
    NextGrid,
    /// Move the cursor to the previous grid division.
    PreviousGrid,
    /// Show or hide take lanes across tracks.
    ToggleTakes,
    /// Shift the time selection one pixel earlier.
    NudgeTimeLeft,
    /// Shift the time selection one pixel later.
    NudgeTimeRight,

    /// Group selected items for editing.
    GroupItems,
    /// Remove selected items from their edit groups.
    UngroupItems,
    /// Extend selection to entire item groups.
    SelectGroups,
    /// Split at cursor and select the right pieces.
    SplitRight,
    /// Move the cursor one pixel left.
    CursorLeft,
    /// Move the cursor one pixel right.
    CursorRight,
    /// Extend the time selection left.
    ExtendLeft,
    /// Extend the time selection right.
    ExtendRight,
    /// Go to the previous item edge.
    PreviousEdge,
    /// Go to the next item edge.
    NextEdge,
    /// Clear the time selection.
    ClearTime,
    /// Paste items and make room on their tracks.
    PasteInsert,

    /// Show or hide the MIDI editor.
    TogglePianoRoll,
    /// Add an empty track.
    InsertTrack,
    /// Make a region from the time selection.
    InsertRegion,
    /// A section of the song (a region on the sections' lane) over the time
    /// selection.
    InsertSection,
    /// Play the next take of the selected items.
    NextTake,
    /// Keep the playing take of the selected folder item.
    KeepFolderTake,
    /// Raise or lower the rating of the playing folder take.
    RankFolderTake { up: bool },
    /// Play the previous take of the selected items.
    PreviousTake,
    /// Split items at both ends of the time selection.
    SplitSelection,

    /// Render selected audio items into a float WAV per track, before track effects.
    GlueItems,
    /// Print what the tracks' MIDI effects play into their MIDI items, and turn the effects off.
    PrintEffects,
    /// Open a gap the length of the time selection.
    InsertTime,
    /// Cycle ripple editing through off, per track and all tracks.
    CycleRipple,
    /// Carry track automation with arrangement edits.
    ToggleAutomationFollowsItems,
    /// The selected items moved up to each other, track by track.
    CloseItemGaps,
    /// What's selected taken out and what's later on its tracks moved up.
    RippleDelete,
    /// The selected items `db` louder (quieter below zero; 41925, 41924).
    ChangeItemGain { db: i32 },
    /// The selected items played backwards, or forwards again (41051).
    ReverseItems,
    /// A stretch marker at the cursor in the selected items, the sound where it was.
    AddStretchMarker,
    /// The selected items' stretch marker nearest the cursor taken out.
    RemoveStretchMarker,
    /// All the selected items' stretch markers taken out.
    ClearStretchMarkers,
    /// The selected items split before each note or word.
    SplitAtAttacks,
    /// The edit cursor to the next note, word or edge on the selected tracks (`back`: the one before; 40375, 40376).
    NextAttack {
        #[serde(default)]
        back: bool,
    },
    /// Select the next item on this lane, or the previous one with `back`.
    SelectNextItem {
        #[serde(default)]
        back: bool,
    },
    /// Quick-swap: on each selected track, the area of its comp under the
    /// edit cursor taken from the next lane down (or, `back`, up).
    SwapCompArea {
        #[serde(default)]
        back: bool,
    },
    /// On each selected track, the comp that plays made into plain items
    /// on a lane of its own, which plays then; the comp and its takes stay.
    FlattenComp,
    /// The selected takes, or the ones playing under the edit cursor on the
    /// selected tracks, rated 1 to 5 stars; 0 takes their rating away.
    RateTake { stars: u8 },
    /// The selected items muted, or unmuted when all are (40719).
    MuteSelectedItems,
    /// The selected tracks soloed, or unsoloed when all are (40280).
    SoloSelectedTracks,
    /// The selected tracks muted, or unmuted when all are (40281).
    MuteSelectedTracks,
    /// Zoom in or out (1012, 1011).
    ZoomIn,
    /// Zoom the arrangement out.
    ZoomOut,
    /// The tracks drawn taller or shorter: a step of the rows' zoom (40111, 40112).
    ZoomRowsIn,
    /// The tracks drawn shorter: a step of the rows' zoom (40112).
    ZoomRowsOut,
    /// `z z`: the whole thing, the song start to end across and every
    /// track down. Again, to go back (the owner's `z z`; old Studio's was
    /// SWS's `_SWS_TOGZOOMIMIN`, the selection, which is `z s` here).
    ZoomAll,
    /// `z h`: the time selection or the selected items across only, else
    /// the whole song. Again, to go back (`_SWS_TOGZOOMHORIZ`).
    ZoomToggleHorizontal,
    /// `z x`: the whole song, start to end (40295).
    ZoomSong,
    /// `z v`: every track, top to bottom (`_SWS_VZOOMFITMIN`).
    ZoomFitTracks,
    /// `z t`: the selected tracks fill the lanes, and the time selection
    /// when there is one. Again, to go back (`_SWS_TOGZOOMTTMIN`).
    ZoomToggleTracks,
    /// `z s`: the time selection, else the selected items, across (`_SWS_ZOOMSITMIN`).
    ZoomSelection,
    /// `z f`: the selected items, across and down (`_SWS_ITEMZOOMMIN`).
    ZoomItems,
    /// `z u` / `z r`: back and forward through the views zoomed to (40848, 40762).
    ZoomBack,
    /// `z r`: forward to the view zoomed back from (40762).
    ZoomForward,
    /// Show or hide the master in the arrangement.
    ToggleMasterTrack,
    /// Recall a track layout in this window. Slots 1–6 are the built-ins.
    RecallTrackView { slot: u8 },
    /// Pin or hide the master strip in the mixer.
    ToggleMixerMaster,
    /// Show or hide the window’s song progress bar.
    ToggleProgressBar,
    /// The multi-tool's zones on or off: over the points selected on an
    /// envelope, and the velocities of the notes selected.
    ToggleMultiTool,
    /// Snapping on or off (1157).
    ToggleSnap,
    /// The workspace's screenset in slot `slot` (40454 to 40463).
    RecallScreenset { slot: u8 },
    /// The mixer shown in the window it was pressed in, or hidden: the
    /// arrangement takes its room (40078).
    ToggleMixer,
    /// The 3D stage shown in the window it was pressed in, or hidden: the
    /// arrangement takes its room (Alt+V).
    #[serde(rename = "toggle_stage_3d")]
    ToggleStage3d,
    /// The browser shown in the window it was pressed in, or hidden (B).
    ToggleBrowser,
    /// The browser's pick moved `by` rows and heard: the next sound, or the
    /// one before. Nothing in the song changes until it's kept.
    StepBrowser { by: i32 },
    /// The inspector shown in the window it was pressed in, or hidden (I).
    ToggleInspector,
    /// The Project Media Bay: every media file the session uses (REAPER's
    /// Project Bay, media tab).
    ToggleMediaBay,
    /// The FX Bay: every effect in the project (REAPER's Project Bay, FX tab).
    ToggleFxBay,
    /// The picked track's whole effect chain: its layers, macros and modules.
    ToggleEffectChain,
    /// What everyone says about the mix, each at its moment in the song.
    ToggleReview,
    /// The Track Manager: every track as a row of a table (REAPER's).
    ToggleTrackManager,
    /// The Marker Manager: every marker, region and section as a row of a
    /// table (REAPER's Region/Marker Manager).
    ToggleMarkManager,
    /// Organize Tracks: what the song's track template would change on the
    /// selected tracks, each change ticked before it's made.
    ToggleTrackOrganizer,
    /// The performance meter: how busy the engine is, what sound it missed,
    /// and its heaviest tracks.
    TogglePerformance,
    /// The big clock: where the song is, readable from across a room.
    ToggleBigClock,
    /// The performer's page: the set's sections, what's queued, how it stops,
    /// the song after and tonight's stems.
    TogglePerformer,
    /// Collect: what the song needs and whether it's here, and copying the
    /// song or the set with its recordings for another computer.
    ToggleCollect,
    /// Who sits where tonight, and how finely each player's click goes.
    TogglePlayers,
    /// The song's clips, a row a scene, launched on the beat: beside the
    /// arrangement.
    ToggleClips,
    /// The keyboard: keys, chords or a kit's pads, played on the selected
    /// track from the screen or the computer's own keys.
    ToggleKeyboard,
    /// The buttons a show is run from: learned from any controller or
    /// pedal, and how each is pressed.
    ToggleShowButtons,
    /// The Show page: the set checked and locked for its show, the show
    /// recorded, and how the last one went.
    ToggleShow,
    /// The takes: each pass recorded, to hear, keep or take away.
    ToggleTakesPanel,
    /// The whole song as a strip over the lanes.
    ToggleOverview,
    /// The envelope manager: everything the song can automate, by track, send
    /// and effect (REAPER's).
    ToggleEnvelopeManager,
    /// Clean Up: silence, breaths, timing and levels of the selected parts (E).
    ToggleCleanUp,
    /// The drum markers with no hit under them, listed: each put on its hit,
    /// taken out or kept.
    ToggleNoHitMarkers,
    /// Mix Check: what in the mix is silent, doubled, left over or wrongly
    /// routed, listed with why.
    ToggleMixCheck,
    /// The routing matrix: every track against where its sound goes (REAPER's).
    ToggleRoutingMatrix,
    /// A kind of instrument's tracks added at the selection, its folder and
    /// what's in it, as one step: the track templates of the Organize and
    /// Record modes' left toolbar (old Studio's `FTS_SESSION_CREATE_NEW_*`,
    /// the REAPER configuration's empty-TCP-area toolbar).
    CreateNewTracks { tracks: NewTracks },
    /// Settings, on the page it last showed (⌘,; REAPER's Preferences, 40016).
    OpenSettings,
    /// Settings on its Audio page (⌘⇧,; REAPER's audio device settings).
    OpenAudioSettings,
    /// The card a first run shows (sound, a song, old settings), again.
    ShowStartHere,
    /// Make the example song and open it.
    OpenExampleSong,
    /// Old Studio's own settings (its sound card and keys) read and taken up here. Its files are left as they are.
    BringOldSettings,
    /// The Render window, on its setup (⌘⌥R; REAPER's Render to file, 40015).
    OpenRender,
    /// Insert media from the browser at the edit cursor.
    InsertMedia,
    /// Choose the live or printed path for the selected track.
    PrintPath,
    /// Open the mix versions for comparison or recall.
    MixVersions,
    /// List what was done to the song and by whom, to go back or revert a step.
    OpenSteps,
    /// Compare insert settings on the selected strip.
    CompareInserts,
    /// Focus the mixer on the selected group of tracks.
    SpillMixer,
    /// Show the master loudness history.
    MasterHistory,
    /// Align the selected microphone tracks by their attacks.
    AlignTracks,
    /// A new empty project, in a window with Home (⌘N; 40023).
    NewProject,
    /// The list of projects to open (⌘O; 40025).
    OpenProject,
    /// Another copy of the song, chosen from the folders: what it would
    /// change here is shown before it's brought in.
    BringInCopy,
    /// Ignition: the lights to manual, or back in sync with the show (⌘⇧L).
    ToggleLightsManual,
    /// The Action List: every action and its keys, and the mouse map (`?`;
    /// REAPER's Actions window, 40605).
    ToggleActionList,
    /// The MIDI editor's: every note of the item open in it selected
    /// (REAPER's MIDI editor 40003).
    MidiSelectAll,
    /// Every note that wasn't selected, and none that was (40501).
    MidiInvertSelection,
    /// No note selected (40214).
    MidiSelectNone,
    /// The selected notes gone (40667).
    MidiDeleteNotes,
    /// The selected notes `semitones` up (down below zero; 40177, 40178,
    /// an octave 40179, 40180).
    MidiTransposeNotes { semitones: i32 },
    /// The selected notes `cells` grid cells later (earlier below zero),
    /// never before the item's start (40183, 40184).
    MidiNudgeNotes { cells: i32 },
    /// The selected notes copied to right after themselves, a grid cell on
    /// at least (40883).
    MidiDuplicateNotes,
    /// The selected notes' starts on the grid (40469).
    MidiQuantizeNotes,
    /// The selected notes muted, or unmuted when every one is (40055).
    MidiMuteNotes,
    /// The selected notes written with sharps, with flats, or as the key's
    /// rule writes them.
    MidiSpellSharps,
    /// The selected notes written with flats.
    MidiSpellFlats,
    /// The selected notes written as the key's rule writes them.
    MidiSpellByRule,
    /// The MIDI editor's open panel does what it shows: its edit made, or
    /// its filter's notes selected.
    MidiApplyPanel,
    /// The MIDI editor's edit cursor `by` steps on (back below zero):
    /// where the next note is written, and with `extend` what it passes
    /// selected. By a note or a chord, that's selected.
    MidiMoveCursor { to: CursorStep, by: i32, extend: bool },
    /// A note at the edit cursor, a grid cell long, and the cursor after it.
    MidiInsertNote,
    /// The notes that end at the edit cursor a grid cell longer, and the
    /// cursor after them: step input's tie.
    MidiTieNotes,
    /// The selected notes `cells` grid cells longer (shorter below zero).
    MidiLengthenNotes { cells: i32 },
    /// Hear the notes selected in the MIDI editor, or those under its
    /// cursor.
    MidiHearNotes,
    /// The selected notes `by` louder (softer below zero), kept inside 1 to 127.
    MidiChangeVelocity { by: i32 },
    /// The selected MIDI item edited where it lies in the arrangement, or
    /// no longer (REAPER's inline editor).
    MidiEditInline,
}

/// What a step of [`Command::MidiMoveCursor`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CursorStep {
    /// The editor's grid.
    Grid,
    Beat,
    Bar,
    /// The next note in time, the lowest first of those that start together.
    Note,
    /// The next notes that start together.
    Chord,
    /// A row up: a key, or a name.
    Row,
}

impl CursorStep {
    /// Its name as JSON says it.
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            CursorStep::Grid => "grid",
            CursorStep::Beat => "beat",
            CursorStep::Bar => "bar",
            CursorStep::Note => "note",
            CursorStep::Chord => "chord",
            CursorStep::Row => "row",
        }
    }
}

/// How far one step of a nudge is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The arrangement's grid as it is.
    Grid,
    Milliseconds,
    Samples,
}

impl Step {
    /// Its name as JSON says it.
    pub fn slug(self) -> &'static str {
        match self {
            Step::Grid => "grid",
            Step::Milliseconds => "milliseconds",
            Step::Samples => "samples",
        }
    }
}

/// The kinds of instrument a [`Command::CreateNewTracks`] adds, in the
/// order the REAPER configuration's toolbar shows them (its empty-TCP-area
/// toolbar, `reaper-menu.ini`). What each adds (which folders, which
/// tracks) is the timeline's (`timeline-view-model`'s `kits`), from the
/// golden template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewTracks {
    DrumKit,
    ElectronicDrums,
    Percussion,
    BassGuitar,
    SynthBass,
    ElectricGuitar,
    AcousticGuitar,
    Keys,
    Synth,
    LeadVocals,
    BackgroundVocals,
    OrchestralWoodwinds,
    OrchestralBrass,
    OrchestralStrings,
    OrchestralPercussion,
    Sfx,
}

impl NewTracks {
    /// Every kind, in the toolbar's order.
    pub const ALL: [NewTracks; 16] = [
        NewTracks::DrumKit,
        NewTracks::ElectronicDrums,
        NewTracks::Percussion,
        NewTracks::BassGuitar,
        NewTracks::SynthBass,
        NewTracks::ElectricGuitar,
        NewTracks::AcousticGuitar,
        NewTracks::Keys,
        NewTracks::Synth,
        NewTracks::LeadVocals,
        NewTracks::BackgroundVocals,
        NewTracks::OrchestralWoodwinds,
        NewTracks::OrchestralBrass,
        NewTracks::OrchestralStrings,
        NewTracks::OrchestralPercussion,
        NewTracks::Sfx,
    ];

    /// Its name as JSON says it: `drum_kit`.
    pub fn slug(self) -> &'static str {
        match self {
            NewTracks::DrumKit => "drum_kit",
            NewTracks::ElectronicDrums => "electronic_drums",
            NewTracks::Percussion => "percussion",
            NewTracks::BassGuitar => "bass_guitar",
            NewTracks::SynthBass => "synth_bass",
            NewTracks::ElectricGuitar => "electric_guitar",
            NewTracks::AcousticGuitar => "acoustic_guitar",
            NewTracks::Keys => "keys",
            NewTracks::Synth => "synth",
            NewTracks::LeadVocals => "lead_vocals",
            NewTracks::BackgroundVocals => "background_vocals",
            NewTracks::OrchestralWoodwinds => "orchestral_woodwinds",
            NewTracks::OrchestralBrass => "orchestral_brass",
            NewTracks::OrchestralStrings => "orchestral_strings",
            NewTracks::OrchestralPercussion => "orchestral_percussion",
            NewTracks::Sfx => "sfx",
        }
    }

    /// What a person calls it (the REAPER action's words).
    pub fn label(self) -> &'static str {
        match self {
            NewTracks::DrumKit => "Drum Kit",
            NewTracks::ElectronicDrums => "Electronic Drums",
            NewTracks::Percussion => "Percussion",
            NewTracks::BassGuitar => "Bass Guitar",
            NewTracks::SynthBass => "Synth Bass",
            NewTracks::ElectricGuitar => "Electric Guitar",
            NewTracks::AcousticGuitar => "Acoustic Guitar",
            NewTracks::Keys => "Keys",
            NewTracks::Synth => "Synth",
            NewTracks::LeadVocals => "Lead Vocals",
            NewTracks::BackgroundVocals => "Background Vocals",
            NewTracks::OrchestralWoodwinds => "Orchestral Woodwinds",
            NewTracks::OrchestralBrass => "Orchestral Brass",
            NewTracks::OrchestralStrings => "Orchestral Strings",
            NewTracks::OrchestralPercussion => "Orchestral Percussion",
            NewTracks::Sfx => "SFX",
        }
    }

    /// The REAPER configuration's command for it: `_FTS_SESSION_CREATE_NEW_DRUM_KIT`.
    pub fn reaper_command(self) -> &'static str {
        match self {
            NewTracks::DrumKit => "_FTS_SESSION_CREATE_NEW_DRUM_KIT",
            NewTracks::ElectronicDrums => "_FTS_SESSION_CREATE_NEW_ELECTRONIC_DRUMS",
            NewTracks::Percussion => "_FTS_SESSION_CREATE_NEW_PERCUSSION",
            NewTracks::BassGuitar => "_FTS_SESSION_CREATE_NEW_BASS_GUITAR",
            NewTracks::SynthBass => "_FTS_SESSION_CREATE_NEW_SYNTH_BASS",
            NewTracks::ElectricGuitar => "_FTS_SESSION_CREATE_NEW_ELECTRIC_GUITAR",
            NewTracks::AcousticGuitar => "_FTS_SESSION_CREATE_NEW_ACOUSTIC_GUITAR",
            NewTracks::Keys => "_FTS_SESSION_CREATE_NEW_KEYS",
            NewTracks::Synth => "_FTS_SESSION_CREATE_NEW_SYNTH",
            NewTracks::LeadVocals => "_FTS_SESSION_CREATE_NEW_LEAD_VOCALS",
            NewTracks::BackgroundVocals => "_FTS_SESSION_CREATE_NEW_BACKGROUND_VOCALS",
            NewTracks::OrchestralWoodwinds => "_FTS_SESSION_CREATE_NEW_ORCHESTRAL_WOODWINDS",
            NewTracks::OrchestralBrass => "_FTS_SESSION_CREATE_NEW_ORCHESTRAL_BRASS",
            NewTracks::OrchestralStrings => "_FTS_SESSION_CREATE_NEW_ORCHESTRAL_STRINGS",
            NewTracks::OrchestralPercussion => "_FTS_SESSION_CREATE_NEW_ORCHESTRAL_PERCUSSION",
            NewTracks::Sfx => "_FTS_SESSION_CREATE_NEW_SFX",
        }
    }

    /// The kind a REAPER command names, or none.
    pub fn of_reaper_command(command: &str) -> Option<NewTracks> {
        NewTracks::ALL.into_iter().find(|kind| kind.reaper_command() == command)
    }
}

impl Command {
    /// Its name, as a binding calls it: `command.step_track`.
    pub fn name(&self) -> &'static str {
        match self {
            Command::PlayStop => "command.play_stop",
            Command::Play => "command.play",
            Command::Stop => "command.stop",
            Command::PlayPause => "command.play_pause",
            Command::GoToStart => "command.go_to_start",
            Command::GoToEnd => "command.go_to_end",
            Command::GoToLoopStart => "command.go_to_loop_start",
            Command::GoToLoopEnd => "command.go_to_loop_end",
            Command::ToggleFollow => "command.toggle_follow",
            Command::ToggleRecording => "command.toggle_recording",
            Command::ToggleRepeat => "command.toggle_repeat",
            Command::ToggleMetronome => "command.toggle_metronome",
            Command::MoveCursorBars { .. } => "command.move_cursor_bars",
            Command::MoveCursorBeats { .. } => "command.move_cursor_beats",
            Command::StepMarker { .. } => "command.step_marker",
            Command::StepRegion { .. } => "command.step_region",
            Command::GoToMarker { .. } => "command.go_to_marker",
            Command::InsertMarker => "command.insert_marker",
            Command::Undo => "command.undo",
            Command::Redo => "command.redo",
            Command::StepTrack { .. } => "command.step_track",
            Command::SelectAllItems => "command.select_all_items",
            Command::SelectItemsOnSelectedTracks => "command.select_items_on_selected_tracks",
            Command::SelectItemsInTimeSelection => "command.select_items_in_time_selection",
            Command::TimeSelectionToItems => "command.time_selection_to_items",
            Command::ClearSelection => "command.clear_selection",
            Command::DeleteSelectedItems => "command.delete_selected_items",
            Command::SplitAtCursor => "command.split_at_cursor",
            Command::CopyItems => "command.copy_items",
            Command::CutItems => "command.cut_items",
            Command::PasteItems => "command.paste_items",
            Command::DuplicateTracks => "command.duplicate_tracks",
            Command::WrapTracks => "command.wrap_tracks",
            Command::DissolveFolders => "command.dissolve_folders",
            Command::DuplicateItems => "command.duplicate_items",
            Command::NudgeItems { .. } => "command.nudge_items",
            Command::SlipItems { .. } => "command.slip_items",
            Command::TrimStartToCursor => "command.trim_start_to_cursor",
            Command::TrimEndToCursor => "command.trim_end_to_cursor",
            Command::FadeInToCursor => "command.fade_in_to_cursor",
            Command::FadeOutFromCursor => "command.fade_out_from_cursor",
            Command::CrossfadeItems => "command.crossfade_items",
            Command::GlueItems => "command.glue_items",
            Command::PrintEffects => "command.print_effects",
            Command::InsertTime => "command.insert_time",
            Command::CycleRipple => "command.cycle_ripple",
            Command::ToggleAutomationFollowsItems => "command.toggle_automation_follows_items",
            Command::TogglePianoRoll => "command.toggle_piano_roll",
            Command::InsertTrack => "command.insert_track",
            Command::InsertRegion => "command.insert_region",
            Command::InsertSection => "command.insert_section",
            Command::KeepFolderTake => "command.keep_folder_take",
            Command::RankFolderTake { .. } => "command.rank_folder_take",
            Command::NextTake => "command.next_take",
            Command::PreviousTake => "command.previous_take",
            Command::SplitSelection => "command.split_selection",
            Command::GroupItems => "command.group_items",
            Command::UngroupItems => "command.ungroup_items",
            Command::SelectGroups => "command.select_groups",
            Command::SplitRight => "command.split_right",
            Command::CursorLeft => "command.cursor_left",
            Command::CursorRight => "command.cursor_right",
            Command::ExtendLeft => "command.extend_left",
            Command::ExtendRight => "command.extend_right",
            Command::PreviousEdge => "command.previous_edge",
            Command::NextEdge => "command.next_edge",
            Command::ClearTime => "command.clear_time",
            Command::PasteInsert => "command.paste_insert",
            Command::InsertEq => "command.insert_eq",
            Command::InsertCompressor => "command.insert_compressor",
            Command::NextGrid => "command.next_grid",
            Command::PreviousGrid => "command.previous_grid",
            Command::ToggleTakes => "command.toggle_takes",
            Command::NudgeTimeLeft => "command.nudge_time_left",
            Command::NudgeTimeRight => "command.nudge_time_right",
            Command::NormalizePeaks => "command.normalize_peaks",
            Command::NormalizeTogether => "command.normalize_together",
            Command::CutArea => "command.cut_area",
            Command::ShiftRangeLeft => "command.shift_range_left",
            Command::ShiftRangeRight => "command.shift_range_right",
            Command::ProjectStart => "command.project_start",
            Command::ProjectEnd => "command.project_end",
            Command::PreviousMark => "command.previous_mark",
            Command::NextMark => "command.next_mark",
            Command::SmartCopy => "command.smart_copy",
            Command::SmartCut => "command.smart_cut",
            Command::SmartDuplicate => "command.smart_duplicate",
            Command::ToggleVolumeEnvelope => "command.toggle_volume_envelope",
            Command::TogglePanEnvelope => "command.toggle_pan_envelope",
            Command::PeaksUp => "command.peaks_up",
            Command::PeaksDown => "command.peaks_down",
            Command::NextZero => "command.next_zero",
            Command::PreviousZero => "command.previous_zero",
            Command::PlayHoveredTake => "command.play_hovered_take",
            Command::JoinItems => "command.join_items",
            Command::CloseItemGaps => "command.close_item_gaps",
            Command::RippleDelete => "command.ripple_delete",
            Command::ChangeItemGain { .. } => "command.change_item_gain",
            Command::ReverseItems => "command.reverse_items",
            Command::AddStretchMarker => "command.add_stretch_marker",
            Command::RemoveStretchMarker => "command.remove_stretch_marker",
            Command::ClearStretchMarkers => "command.clear_stretch_markers",
            Command::SplitAtAttacks => "command.split_at_attacks",
            Command::SelectNextItem { .. } => "command.select_next_item",
            Command::NextAttack { .. } => "command.next_attack",
            Command::SwapCompArea { .. } => "command.swap_comp_area",
            Command::FlattenComp => "command.flatten_comp",
            Command::RateTake { .. } => "command.rate_take",
            Command::MuteSelectedItems => "command.mute_selected_items",
            Command::SoloSelectedTracks => "command.solo_selected_tracks",
            Command::MuteSelectedTracks => "command.mute_selected_tracks",
            Command::ZoomIn => "command.zoom_in",
            Command::ZoomOut => "command.zoom_out",
            Command::ZoomRowsIn => "command.zoom_rows_in",
            Command::ZoomRowsOut => "command.zoom_rows_out",
            Command::ZoomAll => "command.zoom_all",
            Command::ZoomToggleHorizontal => "command.zoom_toggle_horizontal",
            Command::ZoomSong => "command.zoom_song",
            Command::ZoomFitTracks => "command.zoom_fit_tracks",
            Command::ZoomToggleTracks => "command.zoom_toggle_tracks",
            Command::ZoomSelection => "command.zoom_selection",
            Command::ZoomItems => "command.zoom_items",
            Command::ZoomBack => "command.zoom_back",
            Command::ZoomForward => "command.zoom_forward",
            Command::ToggleProgressBar => "command.toggle_progress_bar",
            Command::ToggleMultiTool => "command.toggle_multi_tool",
            Command::ToggleMixerMaster => "command.toggle_mixer_master",
            Command::ToggleMasterTrack => "command.toggle_master_track",
            Command::RecallTrackView { .. } => "command.recall_track_view",
            Command::ToggleSnap => "command.toggle_snap",
            Command::RecallScreenset { .. } => "command.recall_screenset",
            Command::ToggleMixer => "command.toggle_mixer",
            Command::ToggleStage3d => "command.toggle_stage_3d",
            Command::ToggleBrowser => "command.toggle_browser",
            Command::StepBrowser { .. } => "command.step_browser",
            Command::ToggleInspector => "command.toggle_inspector",
            Command::CreateNewTracks { .. } => "command.create_new_tracks",
            Command::ToggleMediaBay => "command.toggle_media_bay",
            Command::ToggleFxBay => "command.toggle_fx_bay",
            Command::ToggleEffectChain => "command.toggle_effect_chain",
            Command::ToggleReview => "command.toggle_review",
            Command::ToggleTrackManager => "command.toggle_track_manager",
            Command::ToggleMarkManager => "command.toggle_mark_manager",
            Command::ToggleTrackOrganizer => "command.toggle_track_organizer",
            Command::TogglePerformance => "command.toggle_performance",
            Command::ToggleBigClock => "command.toggle_big_clock",
            Command::TogglePerformer => "command.toggle_performer",
            Command::ToggleCollect => "command.toggle_collect",
            Command::TogglePlayers => "command.toggle_players",
            Command::ToggleClips => "command.toggle_clips",
            Command::ToggleKeyboard => "command.toggle_keyboard",
            Command::ToggleShowButtons => "command.toggle_show_buttons",
            Command::ToggleShow => "command.toggle_show",
            Command::ToggleTakesPanel => "command.toggle_takes_panel",
            Command::ToggleOverview => "command.toggle_overview",
            Command::ToggleEnvelopeManager => "command.toggle_envelope_manager",
            Command::ToggleCleanUp => "command.toggle_clean_up",
            Command::ToggleNoHitMarkers => "command.toggle_no_hit_markers",
            Command::ToggleMixCheck => "command.toggle_mix_check",
            Command::ToggleRoutingMatrix => "command.toggle_routing_matrix",
            Command::OpenSettings => "command.open_settings",
            Command::OpenAudioSettings => "command.open_audio_settings",
            Command::ShowStartHere => "command.show_start_here",
            Command::OpenExampleSong => "command.open_example_song",
            Command::BringOldSettings => "command.bring_old_settings",
            Command::InsertMedia => "command.insert_media",
            Command::PrintPath => "command.print_path",
            Command::MixVersions => "command.mix_versions",
            Command::OpenSteps => "command.open_steps",
            Command::CompareInserts => "command.compare_inserts",
            Command::SpillMixer => "command.spill_mixer",
            Command::MasterHistory => "command.master_history",
            Command::AlignTracks => "command.align_tracks",
            Command::OpenRender => "command.open_render",
            Command::NewProject => "command.new_project",
            Command::OpenProject => "command.open_project",
            Command::BringInCopy => "command.bring_in_copy",
            Command::ToggleLightsManual => "command.toggle_lights_manual",
            Command::ToggleActionList => "command.toggle_action_list",
            Command::MidiSelectAll => "command.midi_select_all",
            Command::MidiInvertSelection => "command.midi_invert_selection",
            Command::MidiSelectNone => "command.midi_select_none",
            Command::MidiDeleteNotes => "command.midi_delete_notes",
            Command::MidiTransposeNotes { .. } => "command.midi_transpose_notes",
            Command::MidiNudgeNotes { .. } => "command.midi_nudge_notes",
            Command::MidiDuplicateNotes => "command.midi_duplicate_notes",
            Command::MidiQuantizeNotes => "command.midi_quantize_notes",
            Command::MidiMuteNotes => "command.midi_mute_notes",
            Command::MidiSpellSharps => "command.midi_spell_sharps",
            Command::MidiSpellFlats => "command.midi_spell_flats",
            Command::MidiSpellByRule => "command.midi_spell_by_rule",
            Command::MidiApplyPanel => "command.midi_apply_panel",
            Command::MidiMoveCursor { .. } => "command.midi_move_cursor",
            Command::MidiInsertNote => "command.midi_insert_note",
            Command::MidiTieNotes => "command.midi_tie_notes",
            Command::MidiHearNotes => "command.midi_hear_notes",
            Command::MidiEditInline => "command.midi_edit_inline",
            Command::MidiLengthenNotes { .. } => "command.midi_lengthen_notes",
            Command::MidiChangeVelocity { .. } => "command.midi_change_velocity",
        }
    }

    /// The call a binding holds for it.
    pub fn call(&self) -> Call {
        let call = Call::new(self.name());
        let int = |n: i32| {
            if n < 0 {
                Value::Int(i64::from(n))
            } else {
                Value::Uint(n.unsigned_abs().into())
            }
        };
        match *self {
            Command::MoveCursorBars { by } | Command::MoveCursorBeats { by } | Command::StepMarker { by } | Command::StepBrowser { by } => {
                call.with("by", int(by))
            }
            Command::GoToMarker { number } => call.with("number", Value::Uint(u64::from(number))),
            Command::StepRegion { by, sections } => call.with("by", int(by)).with("sections", Value::Bool(sections)),
            Command::StepTrack { by, extend } => call.with("by", int(by)).with("extend", Value::Bool(extend)),
            Command::SwapCompArea { back } | Command::SelectNextItem { back } | Command::NextAttack { back } => {
                call.with("back", Value::Bool(back))
            }
            Command::NudgeItems { by, step } | Command::SlipItems { by, step } => {
                call.with("by", int(by)).with("step", Value::Text(String::from(step.slug())))
            }
            Command::ChangeItemGain { db } => call.with("db", int(db)),
            Command::RankFolderTake { up } => call.with("up", Value::Bool(up)),
            Command::RateTake { stars } => call.with("stars", Value::Uint(u64::from(stars))),
            Command::RecallTrackView { slot } | Command::RecallScreenset { slot } => call.with("slot", Value::Uint(u64::from(slot))),
            Command::CreateNewTracks { tracks } => call.with("tracks", Value::Text(String::from(tracks.slug()))),
            Command::MidiTransposeNotes { semitones } => call.with("semitones", int(semitones)),
            Command::MidiNudgeNotes { cells } | Command::MidiLengthenNotes { cells } => call.with("cells", int(cells)),
            Command::MidiChangeVelocity { by } => call.with("by", int(by)),
            Command::MidiMoveCursor { to, by, extend } => call
                .with("to", Value::Text(String::from(to.slug())))
                .with("by", int(by))
                .with("extend", Value::Bool(extend)),
            Command::PlayStop
            | Command::Play
            | Command::Stop
            | Command::PlayPause
            | Command::GoToStart
            | Command::GoToEnd
            | Command::GoToLoopStart
            | Command::GoToLoopEnd
            | Command::ToggleFollow
            | Command::ToggleRecording
            | Command::ToggleRepeat
            | Command::ToggleMetronome
            | Command::InsertMarker
            | Command::Undo
            | Command::Redo
            | Command::SelectAllItems
            | Command::SelectItemsOnSelectedTracks
            | Command::SelectItemsInTimeSelection
            | Command::TimeSelectionToItems
            | Command::ClearSelection
            | Command::DeleteSelectedItems
            | Command::SplitAtCursor
            | Command::CopyItems
            | Command::CutItems
            | Command::PasteItems
            | Command::DuplicateTracks
            | Command::WrapTracks
            | Command::DissolveFolders
            | Command::DuplicateItems
            | Command::TrimStartToCursor
            | Command::TrimEndToCursor
            | Command::FadeInToCursor
            | Command::FadeOutFromCursor
            | Command::CrossfadeItems
            | Command::GlueItems
            | Command::PrintEffects
            | Command::InsertTime
            | Command::CycleRipple
            | Command::ToggleAutomationFollowsItems
            | Command::TogglePianoRoll
            | Command::InsertTrack
            | Command::InsertRegion
            | Command::InsertSection
            | Command::KeepFolderTake
            | Command::NextTake
            | Command::PreviousTake
            | Command::SplitSelection
            | Command::GroupItems
            | Command::UngroupItems
            | Command::SelectGroups
            | Command::SplitRight
            | Command::CursorLeft
            | Command::CursorRight
            | Command::ExtendLeft
            | Command::ExtendRight
            | Command::PreviousEdge
            | Command::NextEdge
            | Command::ClearTime
            | Command::PasteInsert
            | Command::InsertEq
            | Command::InsertCompressor
            | Command::NextGrid
            | Command::PreviousGrid
            | Command::ToggleTakes
            | Command::NudgeTimeLeft
            | Command::NudgeTimeRight
            | Command::NormalizePeaks
            | Command::NormalizeTogether
            | Command::CutArea
            | Command::ShiftRangeLeft
            | Command::ShiftRangeRight
            | Command::ProjectStart
            | Command::ProjectEnd
            | Command::PreviousMark
            | Command::NextMark
            | Command::SmartCopy
            | Command::SmartCut
            | Command::SmartDuplicate
            | Command::ToggleVolumeEnvelope
            | Command::TogglePanEnvelope
            | Command::PeaksUp
            | Command::PeaksDown
            | Command::NextZero
            | Command::PreviousZero
            | Command::PlayHoveredTake
            | Command::JoinItems
            | Command::CloseItemGaps
            | Command::RippleDelete
            | Command::ReverseItems
            | Command::AddStretchMarker
            | Command::RemoveStretchMarker
            | Command::ClearStretchMarkers
            | Command::SplitAtAttacks
            | Command::FlattenComp
            | Command::MuteSelectedItems
            | Command::SoloSelectedTracks
            | Command::MuteSelectedTracks
            | Command::ZoomIn
            | Command::ZoomOut
            | Command::ZoomRowsIn
            | Command::ZoomRowsOut
            | Command::ZoomAll
            | Command::ZoomToggleHorizontal
            | Command::ZoomSong
            | Command::ZoomFitTracks
            | Command::ZoomToggleTracks
            | Command::ZoomSelection
            | Command::ZoomItems
            | Command::ZoomBack
            | Command::ZoomForward
            | Command::ToggleProgressBar
            | Command::ToggleMultiTool
            | Command::ToggleMixerMaster
            | Command::ToggleMasterTrack
            | Command::ToggleSnap
            | Command::ToggleMixer
            | Command::ToggleStage3d
            | Command::ToggleBrowser
            | Command::ToggleInspector
            | Command::ToggleMediaBay
            | Command::ToggleFxBay
            | Command::ToggleEffectChain
            | Command::ToggleReview
            | Command::ToggleTrackManager
            | Command::ToggleMarkManager
            | Command::ToggleTrackOrganizer
            | Command::TogglePerformance
            | Command::ToggleBigClock
            | Command::TogglePerformer
            | Command::ToggleCollect
            | Command::TogglePlayers
            | Command::ToggleClips
            | Command::ToggleKeyboard
            | Command::ToggleShowButtons
            | Command::ToggleShow
            | Command::ToggleTakesPanel
            | Command::ToggleOverview
            | Command::ToggleEnvelopeManager
            | Command::ToggleCleanUp
            | Command::ToggleNoHitMarkers
            | Command::ToggleMixCheck
            | Command::ToggleRoutingMatrix
            | Command::OpenSettings
            | Command::OpenAudioSettings
            | Command::ShowStartHere
            | Command::OpenExampleSong
            | Command::BringOldSettings
            | Command::InsertMedia
            | Command::PrintPath
            | Command::MixVersions
            | Command::OpenSteps
            | Command::CompareInserts
            | Command::SpillMixer
            | Command::MasterHistory
            | Command::AlignTracks
            | Command::OpenRender
            | Command::NewProject
            | Command::OpenProject
            | Command::BringInCopy
            | Command::ToggleLightsManual
            | Command::ToggleActionList
            | Command::MidiSelectAll
            | Command::MidiInvertSelection
            | Command::MidiSelectNone
            | Command::MidiDeleteNotes
            | Command::MidiDuplicateNotes
            | Command::MidiQuantizeNotes
            | Command::MidiMuteNotes
            | Command::MidiSpellSharps
            | Command::MidiSpellFlats
            | Command::MidiSpellByRule
            | Command::MidiInsertNote
            | Command::MidiTieNotes
            | Command::MidiHearNotes
            | Command::MidiEditInline
            | Command::MidiApplyPanel => call,
        }
    }

    /// The frame a zoom command asks the view for (`z` and what follows
    /// it); `None` for any other command. What it frames depends on the
    /// lanes' size on screen, which only the window knows, so the window
    /// frames it (old Studio's `daw_view::zoom::Command`, `crates/
    /// studio-core/proto/daw-view/src/zoom.rs:19` at 6985ad98f).
    pub fn zoom(&self) -> Option<Zoom> {
        Some(match self {
            Command::ZoomAll => Zoom::All,
            Command::ZoomToggleHorizontal => Zoom::ToggleHorizontal,
            Command::ZoomSong => Zoom::Song,
            Command::ZoomFitTracks => Zoom::FitTracks,
            Command::ZoomToggleTracks => Zoom::ToggleTracks,
            Command::ZoomSelection => Zoom::Selection,
            Command::ZoomItems => Zoom::Items,
            Command::ZoomBack => Zoom::Back,
            Command::ZoomForward => Zoom::Forward,
            _ => return None,
        })
    }

    /// The kind of panel a command shows or hides in the window it was
    /// pressed in (`"mixer"`); `None` for any other command. The window's
    /// layout is the window's own, so the window toggles it, as the dock's
    /// `toggle_panel_kind`.
    pub fn panel(&self) -> Option<&'static str> {
        match self {
            Command::ToggleMixer => Some(MIXER),
            Command::TogglePianoRoll => Some("midi editor"),
            Command::ToggleStage3d => Some(STAGE_3D),
            Command::ToggleBrowser => Some(BROWSER),
            Command::ToggleInspector => Some(INSPECTOR),
            Command::ToggleMediaBay => Some(MEDIA_BAY),
            Command::ToggleFxBay => Some(FX_BAY),
            Command::ToggleEffectChain => Some(EFFECT_CHAIN),
            Command::ToggleReview => Some(REVIEW),
            Command::ToggleTrackManager => Some(TRACK_MANAGER),
            Command::TogglePerformance => Some(PERFORMANCE),
            Command::ToggleMarkManager => Some(MARK_MANAGER),
            Command::ToggleTrackOrganizer => Some(TRACK_ORGANIZER),
            Command::ToggleBigClock => Some(BIG_CLOCK),
            Command::TogglePerformer => Some(PERFORMER),
            Command::ToggleCollect => Some(COLLECT),
            Command::TogglePlayers => Some(PLAYERS),
            Command::ToggleClips => Some(CLIPS),
            Command::ToggleKeyboard => Some(KEYBOARD),
            Command::ToggleShowButtons => Some(SHOW_BUTTONS),
            Command::ToggleShow => Some(SHOW),
            Command::ToggleTakesPanel => Some(TAKES),
            Command::ToggleEnvelopeManager => Some(ENVELOPE_MANAGER),
            Command::ToggleCleanUp => Some(CLEAN_UP),
            Command::ToggleNoHitMarkers => Some(NO_HIT_MARKERS),
            Command::ToggleMixCheck => Some(MIX_CHECK),
            Command::ToggleRoutingMatrix => Some(ROUTING_MATRIX),
            Command::ToggleActionList => Some(ACTION_LIST),
            _ => None,
        }
    }

    /// The command a call names, with its arguments; `None` when it names
    /// none (an action, or a name nobody has) or its arguments don't fit.
    pub fn of_call(call: &Call) -> Option<Command> {
        let name = call.name.strip_prefix(PREFIX)?;
        let mut fields = call.args.clone();
        fields.insert(action_call::ACTION.to_owned(), Value::Text(String::from(name)));
        Command::deserialize(Value::Map(fields)).ok()
    }
}

/// A frame a zoom key asks for: [`Command::zoom`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Zoom {
    /// The whole song across and every track down; a toggle.
    All,
    /// The selection across only, else the whole song; a toggle.
    ToggleHorizontal,
    /// The whole song across.
    Song,
    /// Every track down.
    FitTracks,
    /// The selected tracks down, and the time selection across; a toggle.
    ToggleTracks,
    /// The time selection, else the selected items, across.
    Selection,
    /// The selected items, across and down.
    Items,
    /// Back and forward through the views zoomed to.
    Back,
    Forward,
}
