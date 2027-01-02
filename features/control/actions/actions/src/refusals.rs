//! What a caller can do about a refusal, for every error of every contract:
//! what kind of no it is ([`Class`]), whether trying again can work
//! ([`Retry`]), and which reads answer the question it raises.
//!
//! One table, [`reasons!`] below, a row for each error's variants by their
//! class. It is matched without a wildcard: a new variant doesn't compile
//! until it is in its row, as a new action doesn't until it is in the
//! catalog. The contracts stay as they are: they say what went wrong, in
//! words and as data; this says what that means to whoever asked.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ActionError, BatchError, Refusal};

/// What kind of no a refusal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// The call itself is wrong: no name, arguments the action won't take.
    BadCall,
    /// Something it names isn't there. Read first.
    NotFound,
    /// The contract's own rule said no: a value out of range, a thing that can't be done to that.
    Refused,
    /// Things aren't as the call takes them to be: already there, still in
    /// use, moved on since they were read.
    Conflict,
    /// Whoever asked may not.
    NotAllowed,
    /// Busy now.
    Busy,
    /// It exists, and nothing here does it.
    NotServed,
    /// It exists, and can't be reached from here now.
    Unavailable,
    /// More than there may be in one go.
    Limit,
    /// It was tried and went wrong: a disk, a device, a server.
    Failed,
}

/// Whether trying again can work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "when", rename_all = "snake_case")]
pub enum Retry {
    /// Not from here, as things are.
    Never,
    /// With the call changed, after reading what `see` names.
    AfterReading,
    /// The same call, later.
    Later { after_ms: u64 },
}

/// A refusal's row of the table, and what to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Reason {
    pub class: Class,
    pub retry: Retry,
    /// Reads (by full name) that answer the question it raises. None where
    /// nothing reads it: its words say what there is.
    pub see: &'static [&'static str],
}

/// A class, and how long busy lasts.
type Row = (Class, u64);

fn reason((class, after_ms): Row, see: &'static [&'static str]) -> Reason {
    let retry = match class {
        Class::Busy => Retry::Later { after_ms },
        Class::NotServed | Class::Unavailable | Class::NotAllowed | Class::Failed => Retry::Never,
        Class::BadCall | Class::NotFound | Class::Refused | Class::Conflict | Class::Limit => Retry::AfterReading,
    };
    Reason { class, retry, see }
}

/// An error with a row in the table.
trait InTheTable {
    fn row(&self) -> Row;
}

/// `error { Class: Variant Variant; Busy(ms): Variant; => inside: Variant; }`:
/// `=> inside` is an error holding another contract's, classed as that one is.
macro_rules! reasons {
    ($( $error:ty { $( $class:ident $(($after_ms:literal))? : $($variant:ident)+ ; )* $( => inside: $($holds:ident)+ ; )? } )*) => {$(
        impl InTheTable for $error {
            fn row(&self) -> Row {
                match self {
                    $( $( Self::$variant { .. } )|+ => (Class::$class, 0 $(+ $after_ms)?), )*
                    $( $( Self::$holds(inside) => inside.row(), )+ )?
                }
            }
        }
    )*};
}

/// Each contract's refusal, and the reads that show what it is about.
macro_rules! contracts {
    ($( $variant:ident: $($read:literal)*; )*) => {
        impl Refusal {
            /// What kind of no it is, whether to try again, what to read.
            #[must_use]
            pub fn reason(&self) -> Reason {
                match self {
                    $( Refusal::$variant(why) => reason(why.row(), &[$($read),*]), )*
                }
            }
        }

        /// Every read a refusal may name.
        #[cfg(test)]
        pub(crate) const READS: &[&str] = &[$($($read,)*)*];
    };
}

impl BatchError {
    /// What kind of no it is, whether to try again, what to read: a refused
    /// step's is the step's own.
    #[must_use]
    pub fn reason(&self) -> Reason {
        match self {
            BatchError::Empty | BatchError::NotADocumentEdit { .. } => reason((Class::BadCall, 0), &["read.list_actions"]),
            BatchError::TooMany { .. } => reason((Class::Limit, 0), &[]),
            BatchError::Stale { .. } => reason((Class::Conflict, 0), &["watch.changes_since", "read.get_project"]),
            BatchError::NotAnAction { why, .. } => reason(why.row(), &["read.list_actions"]),
            BatchError::Refused { why, .. } => why.reason(),
        }
    }

    /// The step it is about (from 0), when it is about one.
    #[must_use]
    pub fn step(&self) -> Option<usize> {
        match self {
            BatchError::NotADocumentEdit { step, .. } | BatchError::NotAnAction { step, .. } | BatchError::Refused { step, .. } => {
                Some(*step)
            }
            BatchError::Empty | BatchError::TooMany { .. } | BatchError::Stale { .. } => None,
        }
    }
}

contracts! {
    Transport: "read.get_transport";
    Track: "read.get_project";
    Item: "read.get_project";
    Tempo: "read.get_project";
    Marker: "read.get_project";
    Routing: "read.get_project";
    Mixer: "read.get_project";
    Automation: "read.get_project";
    Comping: "read.get_project";
    Recording: "read.get_project";
    Group: "read.get_project";
    MixSnapshot: "read.get_project";
    Reference: "read.get_project";
    Mastering: "read.get_project";
    GainStaging: "read.get_project";
    Timebase: "read.get_project";
    Editing: "read.get_project";
    Fixture: "read.get_project";
    Patch: "read.get_project";
    Show: "read.get_project";
    Edit: "read.get_project";
    Arrange: "read.get_items" "read.get_tracks";
    Project: "read.get_project";
    Timeline: "read.get_project";
    AudioItem: "read.get_project";
    Tuning: "tuning_read.list_tuned_notes";
    Tuner: "read.get_project";
    MediaFinding: "read.get_project";
    MidiItem: "read.get_project";
    MidiSelection: "read.get_project";
    Chart: "read.get_chart";
    VideoItem: "read.get_project";
    LightingItem: "read.get_project";
    Session: "read.get_session";
    Sync: "read.get_session";
    Connection: "read.get_session";
    TransportLink: "read.get_following";
    KeyBindings: "key_bindings.list";
    Macros: "macros.list_macros";
    ControlSurface: ;
    MidiAudition: ;
    MidiDevice: ;
    PluginHost: "plugin_query.list_effects";
    SetPlayback: "read.get_set_performance";
    ShowLog: "read.get_show_log";
    ShowMode: "read.get_show_mode";
    ShowRecording: "read.get_show_recording";
    Standby: "read.get_standby";
    Call: "read.get_call";
    ClipLaunch: "read.get_clips";
    PlayerClick: "read.get_players_clicks";
    Package: "read.get_needs";
    TrackMarks: "read.get_project";
    PointsOfInterest: "read.get_project";
    Comments: "review_read.list_comments";
    ScriptState: "read.get_project";
    ClipGrid: "read.get_project";
    MixVariants: "read.get_project";
    NoteMap: "read.get_project";
    CompHolds: "read.get_project";
    SongKey: "read.get_project";
    SongChart: "read.get_chart";
    LightSafety: "read.get_project";
    EffectLibrary: "effect_library.list_effect_files";
    LightingDeclared: "read.get_project";
    SeekPreroll: "read.get_project";
    SongTracks: "read.get_project";
    VocalLeveling: "read.get_project";
    AutomationItems: "read.get_project";
    Effects: "effects_read.list_chains";
    DmxOutput: "dmx_output_read.list_outputs";
    Palette: "read.get_project";
    Playback: "playback_read.desk_state";
    PatchImport: "patch_import.pairing";
    LightsRead: "lights_read.frame";
    Hand: "read.get_project";
    AutomationWriting: "read.get_project";
    Setlist: "read.get_setlists" "read.get_library";
    Perform: "read.get_set_performance" "read.get_setlists";
    Account: "read.get_account";
    Presets: "effects_read.list_chains";
    ProjectExport: "project_file_read.get_song_file";
    Room: "read.get_rooms";
    MixCheck: "read.get_tracks";
    Listen: "read.get_project" "listen.list_renders";
    Streaming: "streaming.read_streams";
    VideoCapture: "read.get_project";
    PluginQuery: "plugin_query.list_effects";
    EffectSettings: "plugin_query.list_effect_parameters" "plugin_query.list_effects" "plugin_query.describe_effect";
    Workspace: ;
    Dock: ;
    Windows: ;
    Arrangement: "read.get_project";
    AudioEditor: ;
    MidiEditor: ;
    CompAnalysis: "read.get_project";
    ProjectHistory: "project_history_read.list_history";
    ProjectFile: "project_file_read.get_song_file" "project_file_read.list_versions";
    Jobs: "jobs.list_jobs";
    SignalLive: "signal_live.get_state";
    MixRead: "read.get_project";
    Action: "read.list_actions";
}

reasons! {
    transport::TransportError {
        Conflict: AlreadyPlaying NotPlaying;
        Refused: NotOnTheTimeline TempoOutOfRange LoopTooShort MeterNotPlayable NoLoopRange PlayRateOutOfRange PlayRateNotPlayed
            NotControlling;
        Busy(50): Busy;
        Unavailable: RemoteUnknown HomeAway;
        Failed: RemoteUnsent;
    }
    track::TrackError {
        NotFound: NoSuchTrack;
        Conflict: TrackExists FolderNotEmpty;
        Refused: FolderLoop OutOfRange BadHeight EditLocked;
    }
    item::ItemError {
        NotFound: NoSuchItem NoSuchTake NoSuchTakeMarker NoSuchStretchMarker;
        Conflict: ItemExists TakeMarkerExists Locked;
        Refused: NotOnTheTimeline BeforeItsContent NotInsideItem InsideAFade RateOutOfRange FadesDontFit BadRating BadTakeMarker
            CurveOutOfRange BadRuler SnapOutside PitchOutOfRange StretchMarkersOutOfOrder NotAColor;
    }
    tempo_map::TempoError {
        NotFound: NoSuchPoint;
        Conflict: PointExists;
        Refused: TempoOutOfRange BadSignature BeforeTheStart TensionOutOfRange;
    }
    marker::MarkerError {
        NotFound: NoSuchMarker NoSuchRegion NoSuchLane;
        Conflict: MarkExists RoleTaken SectionsOverlap;
        Refused: NotATime EmptyRegion;
    }
    routing::RoutingError {
        NotFound: NoSuchSend NoSuchTrack;
        Conflict: SendExists;
        Refused: Feedback GainOutOfRange PanOutOfRange BadChannels BadMidiChannel WouldReachHouse;
    }
    mixer::MixerError {
        NotFound: NoSuchTrack;
        Refused: Locked GainOutOfRange PanOutOfRange BadInput BadMidiOutput WidthOutOfRange TrimOutOfRange PanLawOutOfRange
            OffsetOutOfRange BadColor EmptyIcon BadOutput NoSuchLevel;
        Limit: NotesTooLong;
    }
    automation::AutomationError {
        NotFound: NoSuchEnvelope NoSuchPoint NoSuchPointId NotAutomated NoSuchSection NothingPicked NotModulated;
        Conflict: EnvelopeExists TargetTaken PointIdTaken HasPoints RiddenByHand;
        Refused: NotATime ValueOutOfRange TensionOutOfRange OutOfOrder BackwardsRange NotAutomatable Unreadable PointIdsDontMatch
            NoTrackMode EmptySelection BadRatio BadReach NotContinuous CannotConvert SectionsNotMeasured NeedsTheSong FollowsASound NeedsItsValue;
    }
    comping::CompingError {
        NotFound: NoSuchLane NoSuchComp NoSuchArea;
        Conflict: LaneExists CompExists;
        Refused: NoLanes OutOfRange NotATime EmptyArea AreasOverlap FadesDontFit NotInsideArea NothingToSwapTo CantJoin;
    }
    recording::RecordingError {
        Conflict: AlreadyRecording NotRecording;
        Refused: BadRange PreRollOutOfRange PostRollOutOfRange OffsetOutOfRange LowSpace NoSpace NothingArmed PunchPassed Backwards NoSuchInput
            QuantizeOutOfRange NothingCaptured NothingKept NoMidiTrack;
        Failed: Write NoRecorder;
    }
    group::GroupError {
        NotFound: NoSuchGroup NoSuchTrack NotMember;
        Conflict: GroupExists MemberExists;
        Refused: SlotOutOfRange NotLinked NoRole VcaLoop;
    }
    mix_snapshot::SnapshotError {
        NotFound: NoSuchSnapshot NoSuchTrack NothingPlaced;
        Conflict: SnapshotExists NameTaken PlaceTaken;
        Refused: EmptyName OutOfRange BadPlace BadStretch;
    }
    reference_compare::Refused {
        NotFound: NoReference NoSuchTrack;
        Refused: NotALevel Silent;
        Failed: NotKept NotMeasured;
    }
    effect_settings::SettingRefused {
        NotFound: NoSuchEffect NoSuchSetting NoSuchTrack NoSuchBand;
        Refused: NotOurs NothingNamed NamedTwice OutOfRange NotAChoice Unreadable TakesNoKey NotOnATrack KeyedElsewhere NoChannelsLeft;
    }
    mastering_section::Refused {
        NotFound: NothingInIt;
    }
    gain_staging::Refused {
        NotFound: NoSuchTrack;
        Refused: NoTracks OneFader Locked Unreachable EmptySpan NoSuchLevel Silent Stopped;
        Failed: NotMeasured;
    }
    timebase::TimebaseError {
        NotFound: NoSuchTrack;
        Refused: BadRuler;
    }
    editing::EditingError {
        NotFound: NoSuchGroup NotInGroup NoSuchEvent NoSuchZone;
        Conflict: GroupExists TrackInAnotherGroup EventExists ZoneExists;
        Refused: TrackTwice BadWeight RidesItself NotATime EmptySpan BadGrid BadNote BadConfidence BadStrength;
    }
    fixture::FixtureError {
        NotFound: NoSuchType NoSuchMode;
        Conflict: NameTaken;
        Refused: NoName NoModes BadFootprint ChannelPastFootprint;
    }
    patch::PatchError {
        NotFound: NoSuchFixture NoSuchGroup NoSuchFocusPoint;
        Conflict: ChanTaken Conflict GroupNameTaken TypeInUse;
        Refused: UnnamedRole ChannelZero PastTheUniverse NoGroupName NoFocusPointName NotFinite NotARotation;
        => inside: Fixture;
    }
    show::ShowError {
        NotFound: NoSuchList NoSuchCue NoSuchPart;
        Conflict: ListTaken CueTaken NumberTaken;
        Refused: UnnamedInLibrary BadNumber BadTime NotFinite NotAnEffect NoName NoNewId;
    }
    editing::RequestError {
        NotFound: NoSuchSection NoSuchTrack;
        Conflict: Conflicts;
        Refused: Refused NoKit EmptyFolder NeedsAStretch BadConsistency BadRange NothingNamed NoLanes BadAddress NothingThere RateOutOfRange
            ShorterThanItsAttack StruckTogether BadListFormat BadBand NoBand NotMapped NotANote NoNote NoRepeat Scope
            NothingToHear NoWrittenPart TooFewBars NothingToPlan;
        NotServed: NotYet;
        Failed: Media Cancelled;
        => inside: Editing;
    }
    item_editing::ArrangeError {
        NotFound: NoSuchItem NoSuchTrack;
        Refused: NothingThere OutOfRange NothingToDo;
        NotServed: Listens;
        Failed: Media Stopped;
        => inside: Item;
    }
    project::ProjectRefusal {
        NotFound: NoTrackForItem NoSuchTarget NoTrackForMode NoSuchOwner NoSuchLane NoSuchStep;
        Conflict: LaneInUse TrackInUse ChangedSince Overwritten StepInUse;
        Refused: NothingToRevert RevertAlone Paired NoTakes WrongIdCount CantImplode NothingToUndo NothingToRedo AutomationOff;
        NotServed: SchemaTooNew;
        Failed: Unreadable;
    }
    timeline::TimelineError {
        Refused: NoItemCurve NoEnvelopePoints NoTouchedControl NotATime EmptyRange ZoomOutOfRange BadScroll RowsOutOfRange BadHeight NoSuchNote ZeroGridRate SameModeTwice;
    }
    audio_item::AudioItemError {
        NotFound: NoSuchItem;
        Refused: NotAudio GainOutOfRange NoSource NothingPlays ManyItems;
    }
    vocal_tuning::TuningError {
        NotFound: NoSuchItem NoSuchNote;
        Conflict: NotesOverlap;
        Refused: NotAudio NotAnalysed ShiftOutOfRange FormantOutOfRange TransitionOutOfRange AmountOutOfRange GainOutOfRange BadSnap MovedTooFar
            SplitOutside NotNeighbours BadNotes;
    }
    vocal_tuning::TunerError {
        Refused: NothingSung;
        Failed: Unreadable Unwritten;
        => inside: Refused;
    }
    media_finding::Refused {
        NotFound: NoFolder;
        Refused: NoSongFolder;
    }
    midi_item::MidiItemError {
        NotFound: NoSuchItem NoSuchNote NoSuchEvent;
        Conflict: NoteExists EventExists;
        Refused: NotMidi BeforeTheContent TooShort PitchOutOfRange VelocityOutOfRange ChannelOutOfRange ValueOutOfRange
            BadExpression BadSysex BadKey BadAmount NotInsideNote CantJoinNotes CantJoinItems WrongSpelling EmptyNotation
            EmptyScale EmptyGroove OffScale EmptyTransform NoBeats NotTogether NothingPlayed
            NoSuchVoice NoSuchStaff;
    }
    midi_selection::SelectionError {
        NotFound: NoSuchNote NoSuchEvent;
        Refused: BadBar NoLikeness;
    }
    chart::ChartRefusal {
        NotFound: NoSuchBar NoSuchBeat NoSuchSection;
        Refused: NoChart NoChordThere NothingToCarry NotAChord NotAKey NotAMark NothingToWrite NoName NoPickup OnlyBar CannotEdit
            DoesNotRead;
    }
    video_item::VideoItemError {
        NotFound: NoSuchItem;
        Conflict: AlreadyLinked;
        Refused: NotVideo NotAudio NoSource BadInfo NotProbed NotOnAFrame NeedsAnIdForItsSound OpacityOutOfRange CropOutOfRange
            NotLinked;
        Limit: TooManyTurns;
    }
    lighting_item::LightingItemError {
        NotFound: NoSuchItem NoSuchLane NoSuchClip NoSuchEffect;
        Conflict: ItemTaken LaneTaken LaneLocked ClipTaken ClipsOverlap;
        Refused: NotLighting BeforeTheStart Empty FadesDontFit NotFinite SpeedOutOfRange PhaseOutOfRange IntensityOutOfRange
            NotInsideClip NotAnEffect BadParameter NoName PlaysItself TooDeep NothingToGroup PalettesOnASinglePreset BadTiming
            BadFan NotOnThisLane BadEnvelope BadPin;
    }
    session::SessionError {
        NotFound: NotHere NoSuchPerson NotClaimed;
        Conflict: AlreadyHere LeaderAlreadyHere Claimed Held;
        Limit: TooManyClaims;
        Refused: FollowingThemselves FollowLoop NoName NotATime EmptyRange BadRate;
        NotAllowed: RoleDiffers NotAllowed;
    }
    sync::SyncError {
        Conflict: AlreadyLocked NotLocked;
        Refused: NotAnUpdate NotAVersion;
    }
    carrier::CarrierError {
        NotFound: NoSuchPeer;
        Conflict: AlreadyConnected NotConnected;
        Refused: NoInvite;
        Limit: TooLarge;
        NotAllowed: NotLoopback Refused;
        Failed: Closed Unreachable;
    }
    transport_link::LinkError {
        NotFound: NoSongThere;
        Conflict: NothingToDetach NothingFollowed;
        Refused: NoPort NothingToLead OutputTwice NotATime NotALatency RemoteNeedsOsc NoRemote NothingToSetDetached NotAWait;
        NotAllowed: RemoteLocked;
        Failed: Arrangement NoAddress NotHeard;
    }
    key_bindings::KeyError {
        NotFound: NoSuchProfile UnknownAction NotBound;
        Conflict: ProfileExists Conflict;
        Refused: NoName NoKeys HeldIsOneKey NoMouse;
    }
    macros::MacroError {
        NotFound: NoSuchMacro NoSuchParam;
        Conflict: Shipped Running NameTaken FileTaken;
        Refused: NoName NoSteps TooManySteps BadStep ParamTwice BadFile;
        NotAllowed: Unread PersonReviews;
        Unavailable: NoFolder;
        Failed: NotWritten;
    }
    control_surface::SurfaceError {
        NotFound: NoSuchSurface NoSuchControl UnknownAction NotMapped NoSuchZone;
        Conflict: SurfaceExists ControlTaken NotLearning;
        Refused: NoStrips ControlTwice WrongKind NothingToLearn NotAGuard NoAddress;
    }
    midi_audition::MidiAuditionError {
        NotFound: NoSuchItem;
        Refused: NotMidi BadNote TooMany TooLong;
    }
    midi_device::MidiDeviceError {
        NotFound: NoSuchPort;
        Conflict: Disabled;
        Refused: WrongDirection BadChannel BadNote BadControl BadBend NotAMessage;
        Failed: Driver;
    }
    plugin_host::PluginError {
        NotFound: NoSuchPlugin NoSuchInstance NoSuchParameter;
        Conflict: AlreadyActive NotActive AlreadyProcessing StillProcessing EditorClosed;
        Refused: NotAPluginId BadActivation UnreadableValue BadState NoEditor;
        NotAllowed: Blocked;
        Busy(2000): Scanning;
        Failed: LoadFailed Crashed;
    }
    set_playback::SetError {
        Conflict: AlreadyPlaying NotPlaying NothingQueued PointPassed Scheduled NotPrepared StillSounding;
        Refused: NotATime OverBudget;
        NotFound: NotHere;
    }
    show_log::ShowLogError {
        Conflict: AlreadyLogging NotLogging;
        Refused: NoFolder;
        Failed: File;
    }
    show_mode::ShowModeError {
        Conflict: AlreadyInShow NotInShow Checking;
        Refused: CheckFailed;
    }
    show_recording::ShowRecordingError {
        Conflict: AlreadyRolling NotRolling NothingPlaying;
        Refused: NoInputs DiskTooFull NoFolder;
        Failed: File;
    }
    standby::StandbyError {
        Conflict: Playing NotStandingBy NotTakenOver MainNotHeard;
        Refused: NoMain BadQuiet BadTone;
    }
    call::CallError {
        Conflict: NothingStanding;
        Refused: TextTooLong NoWords GoneBy;
    }
    package::PackageError {
        Conflict: Untitled NothingHere AlreadyThere AmongTheSongs NotWhole SameName;
        Refused: NotAPackage TooNew;
        NotServed: NoLibrary;
        Failed: Disk;
    }
    player_click::ClickError {
        NotFound: NoClick;
        Refused: NotAPlayers WayShared;
    }
    marker::TrackMarkError {
        NotFound: NoSuchTrackMark;
        Conflict: TrackMarkExists;
        Refused: NotATime EmptyTrackRegion;
    }
    marker::PointOfInterestError {
        NotFound: NoSuchPoint;
        Conflict: PointExists;
        Refused: NotATime;
    }
    comment::CommentError {
        NotFound: NoSuchComment;
        Conflict: CommentExists;
        Refused: NoWords NotATime NotYours NoSuchPlace NoOneTrack;
    }
    clip_grid::ClipGridError {
        NotFound: NoSuchScene EmptySlot;
        Conflict: SceneExists;
        Refused: NotOnTrack NotALength NotABarCount;
    }
    clip_grid::ClipLaunchError {
        NotFound: NoClip NoScene;
        Conflict: SlotFilled;
        Refused: NotArmed NotRecorded Elsewhere;
    }
    script_state::ScriptStateError {
        NotFound: NoSuchState;
        Refused: NoName KeyTooLong ValueTooLarge;
    }
    mix_variants::MixVariantError {
        NotFound: NoSuchGroup NoSuchVariant NoSuchLabel NoSuchSnapshot NoSuchTrack NotInVariant;
        Conflict: GroupExists GroupNameTaken VariantExists;
        Refused: NoActiveGroup BadGroupName BadVariantName NoVariants NothingPlaying NothingToKeep StarsOutOfRange NotBlind
            GainOutOfRange NotAValue;
    }
    comping::CompHoldError {
        NotFound: NothingKept;
        Refused: NotATime EmptyStretch NoTake;
    }
    song_key::SongKeyError {
        NotFound: NoKeyChangeAt;
        Refused: NotATime NoSuchRoot NoKey;
    }
    song_chart::SongChartError {
        Refused: EmptyChart NoDocument;
        => inside: Document;
    }
    light_safety::SafetyError {
        Refused: AboveVenueCeiling AboveDmx NotFinite Negative LevelOutOfRange MinAboveMax TurnBackwards PastReach NoSpeed
            KeepOutNeedsSpeed MarginTooWide;
    }
    effect_library::EffectLibraryError {
        NotFound: NotFound;
        Conflict: Taken;
        Refused: BadName EmptySource WrongKind DoesNotLoad;
        Limit: TooLarge;
        Failed: Storage;
    }
    show::DeclaredError {
        NotFound: NoSuchDeclaration;
        Refused: Unnamed NotASpan;
    }
    project::SeekPrerollError {
        Refused: TooLong;
    }
    project::SongTracksError {
        Refused: BadTemplate;
    }
    vocal_leveling::LevelerError {
        NotFound: NotLeveled NoSuchLeveledItem;
        Refused: AmountOutOfRange BadCurve;
    }
    automation::AutomationItemError {
        NotFound: NoSuchPool NoSuchItem;
        Conflict: PoolExists PoolInUse ItemExists;
        Refused: NoLength Generator RateOutOfRange LevelOutOfRange NotInside;
        => inside: Point;
    }
    effect_chains::EffectsError {
        NotFound: NoSuchOwner NoSuchChain NoSuchBlock;
        Conflict: BlockExists;
        Refused: NotABlockNumber NotAnEffectId NotOffline BadRange;
        => inside: Signal;
    }
    dmx_out::OutputError {
        NotFound: NoSuchUniverse;
        Conflict: UniverseTaken UsbDeviceTaken;
        Refused: BadUniverse BadRate NoProtocol TwoOfOneProtocol BadPriority BadPortAddress NoUsbDevice BadUsbTiming UsbTooFast
            BadSlots;
    }
    palette::PaletteError {
        NotFound: Unknown UnknownScheme;
        Conflict: Duplicate StillUsed DuplicateScheme;
        Refused: WrongKind BadBody NoName;
    }
    playback::PlaybackError {
        NotFound: UnknownColumn UnknownEntry UnknownLook;
        Conflict: ColumnTaken EntryTaken DuplicateColumn DuplicateEntry LookTaken DuplicateLook;
        Refused: HasADesk NoName WrongContent FlashSelected LatchFlashed PinnedColumn ParamOutOfRange LookEmpty EnergyOutOfRange
            TestValue;
    }
    patch::PatchImportError {
        NotFound: NoVenue NoFocusPoint NoBeam;
        Conflict: NotPaired;
        Refused: NothingPatched;
        Failed: Unreadable;
    }
    lights::LightsReadError {
        Limit: PictureSize;
    }
    show::HandError {
        NotFound: NoSuchCue;
        Refused: NoCues AtTheEnd AtTheStart;
    }
    automation_writing::Refused {
        NotFound: Unresolved NoSuchTouch;
        Conflict: Held;
    }
    setlist::SetlistError {
        NotFound: NoSuchSetlist NoSuchEntry NoSuchEntryHere NoSuchSong NoSuchEvent NoSuchSlot NoSuchMonitor NoSuchTeam
            NoSuchRevision;
        Conflict: SetlistTaken EventTaken PersonInUse NoSongOpen;
        Refused: NotAnId NoName NotACapo NotACountIn NoTracksNamed NotAStemMix NotAPatch RigTwice RepeatedEntry NotASong NestedOccurrence MeetingWithoutADate RecurringOccurrence
            RecurringHasNoOrder SetlistTwice PastTheEnd NotADate NotATime NotAWeekday NotAColour NoSuchRoot NotATempo NotALength
            UnnamedArrangement SeatTwice HandOverOutOfOrder NoSongsInACrew NotInLineup PlayerTwice NothingToPublish NotPublished
            InvalidMaster People;
        Failed: Files;
        => inside: Song;
    }
    setlist::PerformError {
        NotFound: NoSuchEntry NoSuchSection NoSuchStem NoPad;
        Conflict: NothingOpen NothingQueued NotVamping NotPlaying;
        Refused: NothingToPlay NotASong AtTheEnd AtTheStart FadeTooLong CountOutOfRange NoBarToCount LevelOutOfRange NudgeOutOfRange;
        Unavailable: NotHere;
        Failed: Stage;
        => inside: Setlist;
    }
    account::AccountError {
        Conflict: AlreadySignedIn NotSignedIn NoOrganisation NameTaken;
        BadCall: NoName NotALink;
        NotFound: NoSuchMember;
        Refused: OwnerByLink InvitationSpent Myself;
        NotAllowed: NotAMember NotAllowed LogInAgain;
        Unavailable: Offline;
        Failed: NoAccountServer SignInStopped Server;
    }
    signal::SignalError {
        NotFound: NoSuchLayer NoSuchBlock NoSuchModule NoSuchMacro NoSuchTarget NoSuchParameter NoSuchSend NoSuchPreset
            NoSuchEffect UnknownParameter;
        Conflict: LayerExists BlockExists ModuleExists MacroExists TargetExists SendExists PresetExists LayerInUse;
        Refused: FactoryPreset OutOfRange BadName BadNotes NotFinite WetOutOfRange FeedsItself WrongLevel Modulation;
        Failed: PresetFiles;
    }
    project_export::ExportError {
        Conflict: WouldOverwriteSong FileExists;
        Refused: NotAFileName NoFile;
        Failed: Unwritable;
    }
    room::RoomError {
        NotFound: NoSuchRoom;
        Conflict: RoomExists LedByAnother NotLive ShareOfAnOldLoad;
        Refused: NotALink Missing;
        NotAllowed: NotTheLeader;
        Failed: NotKept;
    }
    render::ListenError {
        NotFound: NoSuchTrack NoSuchRender;
        Conflict: NotLive;
        Refused: EmptySpan NoPoints NoPlaceZero NoBlock NoHits HitsTwice SameSound NoFile NotATime BadWindow BadAllPass NothingToMeasure NotMeasured BadRate;
        Limit: TooManyAllPass TooManyTaps TooManySamples;
        Busy(5000): RenderRunning;
        NotServed: NotYet;
        Failed: Failed Cancelled;
        => inside: Render;
    }
    media_streaming::StreamingError {
        Refused: NoPath NotASong;
        Failed: Failed;
    }
    video_decoder::writer::CaptureError {
        Refused: Record;
        Failed: Device Encode;
    }
    plugin_host::ReloadError {
        NotFound: NotABundle NoInstances;
    }
    workspace::WorkspaceError {
        NotFound: NoSuchPhase NoSuchScreenset;
        Conflict: ScreensetExists ScreensetNameTaken;
        Refused: BadEdgeSize NoScreensetShown NoThemeNamed;
    }
    workspace::DockError {
        NotFound: NoPanel NoStack NoSplit NoFloat;
        Refused: Unnamed BadLength BadRatio BadBounds BesideItself CopyIsItself;
    }
    workspace::WindowsError {
        Refused: Unnamed;
    }
    timeline::ArrangementError {
        NotFound: NoSuchSection;
        Refused: NoBars NoTool NoBarZero NotATime EmptySpan;
    }
    audio_editor::AudioEditorError {
        Refused: NoGrid OutOfRange NoSpectrum;
        Unavailable: NotShown;
    }
    note_map::NoteMapError {
        NotFound: NoSuchOwner NoMap NoSuchRow;
        Conflict: DuplicateRow DuplicateProgram;
        Refused: BadRow BadProgram;
    }
    midi_editor::MidiEditorError {
        NotFound: NoSuchPreset;
        Refused: NoGrid NoSuchCamera NoSuchCursor OutOfRange EmptyGroove BadLanes NoRowChosen NotInline BadInlineRows;
    }
    comping::CompAnalysisError {
        Refused: NotATime EmptyStretch NoStretch PhraseTooShort NothingToListenFor;
    }
    history::HistoryError {
        NotFound: NoSuchMark NoSuchStep NoSuchVersion NoSavedFile;
        Conflict: Stale Ahead StepOpen NoOpenStep MarkExists;
        Refused: NoName NotATimeout NotRestorable;
    }
    project_file::ProjectFileError {
        NotFound: NoSuchVersion NoSuchTemplate;
        Conflict: NoSong Untitled VersionExists AlreadyThere InAnotherSongsFolder CopyRefused;
        Refused: OpenWhat NoName PruneByWhat NotASection TempoOutOfRange FormFromFile OldSession ImportWhere;
        NotServed: NotYet;
        Failed: Disk;
    }
    jobs::JobError {
        Conflict: NotRunning;
        Refused: NotCancellable;
    }
    signal_live::LiveError {
        NotFound: NoSuchSong NoSuchSection NoSuchPatch NoSuchMacro NoSuchPort;
        Conflict: NoSetOpen NoRig AlreadyLoaded;
        Refused: NoSections BadCues BadProfile MacroValue;
        Busy(1000): Loading WindowBusy;
        Failed: RigFailed NotSaved;
    }
    song::SongError {
        NotFound: NoSuchArrangement NoSuchSong;
        Conflict: FolderTaken;
        Refused: NotAnId NoTitle NotATempo NotALength NotAnEnergy NoSuchRoot NotAColour UnnamedArrangement RepeatedArrangement
            NotASeat RepeatedPart NoFolder Path;
    }
    chart_document::ChartDocumentError {
        NotFound: NoSuchSection NoSuchBar NoSuchChord NoSuchContentBar;
        Conflict: SectionExists BarExists ChordExists LastBar NotLinked ContentExists;
        Refused: NoSymbol LinkedToItself TheContent;
    }
    render::RenderError {
        NotFound: NoSuchMark NoSuchTrack;
        Conflict: NoTimeSelection OverMedia NoRegions NoTracks NotRendering;
        Refused: SampleRate FormatSample TailTooLong TailLevel Target EmptyName FolderOutside EmptyRange NothingToRender
            OutOfTurn TooManyVersions VersionName NothingToMaster NothingToMatch;
        Busy(5000): Busy;
    }
    ActionError {
        NotFound: UnknownAction;
        NotServed: NotServed NotInThisApp;
        Unavailable: WindowsOwn SongElsewhere;
        NotAllowed: NotForThisAgent;
        Conflict: Locked SomebodyListens;
        BadCall: NotAnObject NoName Ambiguous BadArguments;
    }
}
