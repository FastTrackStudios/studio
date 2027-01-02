//! The edits that are computed, not just stored: each is worked out from
//! the document (the group, its events, zones and settings) and the audio,
//! by the algorithms beside this contract (`placement-dsp`, `slip-dsp`,
//! `quantize-dsp`, `edit-plan-dsp`, `event-dsp`), and comes to an
//! [`EditOutcome`]: **ordinary** actions. Applying the outcome is applying
//! each action in order (comping, then items, then editing) as one undo
//! step, so undo, sync and the session file know nothing of editing.
//!
//! [`EditRequest::check`] is the part of each request's rule that the
//! document alone decides (the group is there, the events named are, a
//! stretch is a stretch, a number is in range). What only the audio
//! decides (where an attack starts, whether a slice would play slower than
//! the floor) is the algorithm's, which refuses with [`RequestError`] too.
//!
//! [`EditQuery`] are the reads; their answers are the algorithms' values.

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, vec::Vec};

use comping::CompingAction;
use item::ItemAction;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackAction, TrackId};

use crate::{
    ClassLabel, DetectPatch, EditGroupId, Editing, EditingAction, EditingError, EventId, Patch, PlanStep, Scope, Shift, Span, SpotKind,
    Where,
};

/// One note an edit writes as MIDI: where, how long, which, how hard.
/// Written through the MIDI item contract (`midi-item`, not built yet) on
/// the track the request names.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GeneratedNote {
    pub track: TrackId,
    /// Project seconds.
    pub at: f64,
    pub length: f64,
    pub pitch: u8,
    pub velocity: u8,
}

/// One gain change a leveling makes on a track's item: from `at` for
/// `length` seconds (a few ms before an attack, through its ring), `db`.
/// The host writes these to item volume envelopes over the heard parts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LevelChange {
    pub track: TrackId,
    pub at: f64,
    pub length: f64,
    pub db: f64,
}

/// What a computed edit comes to: ordinary actions, applied as one undo
/// step **comping first, then items, then editing, then tracks** (a lane is
/// there before an item lands on it and before the group records it; a track
/// is locked once its items are where they stay), and what the
/// edit reports. `notes` and `levels` are values for whoever writes them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EditOutcome {
    pub editing: Vec<EditingAction>,
    pub items: Vec<ItemAction>,
    /// Each on its track's comping.
    pub comping: Vec<(TrackId, CompingAction)>,
    /// Its tracks locked or let go, after everything else.
    #[serde(default)]
    pub tracks: Vec<TrackAction>,
    pub notes: Vec<GeneratedNote>,
    pub levels: Vec<LevelChange>,
    /// A restore point the host sets on the song first (the old `mark`).
    pub mark: Option<String>,
    /// What the edit says about itself: nothing to apply.
    #[serde(default)]
    pub report: Report,
}

/// What an edit says about itself (the old answers' counts and timings).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Report {
    /// Events the edit looked at.
    pub events: u32,
    /// Events it moved.
    pub moved: u32,
    /// The pieces each track was cut into over the edited stretch.
    pub pieces: u32,
    /// The slowest and fastest any new slice plays (1: as recorded).
    pub rates: Option<(f64, f64)>,
    /// How long each stage took, milliseconds, in order.
    pub took_ms: Vec<(String, f64)>,
    /// Anything a person should know (an event left where it was, why).
    pub notes: Vec<String>,
    /// A plan's every event, its target and why, its doubts and leans
    /// (`plan`; applied as well when asked).
    pub plan: Option<crate::plan::Plan>,
}

impl EditOutcome {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.editing.is_empty()
            && self.items.is_empty()
            && self.comping.is_empty()
            && self.tracks.is_empty()
            && self.notes.is_empty()
            && self.levels.is_empty()
    }
}

/// An apply's decisions: where each event plays, which markers go, whose
/// sound goes, who rides whom (old `DRUMS_APPLY`'s arguments; the shape of
/// [`plan::Plan`](crate::plan::Plan)).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Decisions {
    /// Event → where it plays, project seconds as the song plays now.
    pub targets: BTreeMap<EventId, f64>,
    /// Markers that go: no cut there, the sound rides the slice before.
    pub remove: Vec<EventId>,
    /// Sound that goes: the slice cut out, the slice before drawn on.
    pub delete: Vec<EventId>,
    /// Event → its leader: it keeps its played distance from it.
    pub rides: BTreeMap<EventId, EventId>,
}

/// One correction by bar and beat (old `DRUMS_FIX`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "fix", rename_all = "snake_case")]
pub enum Fix {
    /// Move the event playing nearest `at` (a `bar.beat` address: `118.4.25`)
    /// and what is struck with it.
    Move {
        at: String,
        to: FixTo,
        #[serde(default)]
        class: Option<ClassLabel>,
    },
    /// Its marker goes (a false detection).
    Remove {
        at: String,
        #[serde(default)]
        class: Option<ClassLabel>,
    },
    /// Its sound goes.
    Delete {
        at: String,
        #[serde(default)]
        class: Option<ClassLabel>,
    },
}

/// Where a fix moves to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FixTo {
    /// A `bar.beat` address.
    Address(String),
    Seconds(f64),
    Ms(f64),
}

/// A change list: every event as it plays, matched again by class, take
/// and recorded time after a new detection (old `studio.drum-edit/1`, which
/// still reads).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeList {
    pub format: String,
    pub events: Vec<ListedEvent>,
}

/// One event in a change list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ListedEvent {
    #[serde(alias = "piece")]
    pub class: ClassLabel,
    pub take: String,
    pub recorded: f64,
    pub to: f64,
}

/// Where a pipeline timing starts (old `DRUMS_BENCH`'s `from`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BenchFrom {
    /// Lanes reset, events found, planned, applied, checked.
    Nothing,
    /// Events kept: reset, plan, apply, check.
    Events,
    /// A change list applied: the apply alone.
    Targets,
}

// Preview embeds the request directly. Its schema needs both tags accepted
// by serde, since a nested request never goes through the action catalog.
struct PreviewRequest;

impl JsonSchema for PreviewRequest {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        EditRequest::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut schema = EditRequest::json_schema(generator);
        if let Some(variants) = schema.get_mut("oneOf").and_then(|v| v.as_array_mut())
            && let Some(mut old) = variants
                .iter()
                .find(|v| v["properties"]["action"]["const"] == "move_event_marker")
                .cloned()
        {
            old["properties"]["action"]["const"] = "move_marker".into();
            variants.push(old);
        }
        schema
    }
}

/// Every computed edit. As JSON `{"action": "quantize", "group": 1, ...}`,
/// as every contract's action is (the dispatch reads them all by name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EditRequest {
    /// Make a folder's tracks an edit group, ready to work on: every track
    /// under it read by name (its class, whether it is a trigger), and its
    /// lanes set up. Without a folder, the song's drum kit. A folder with no
    /// drum in it is percussion (shaker, congas, claps...), and a track may
    /// stand for itself. One group is cut as one: parts recorded apart are
    /// a group each.
    SetUpKit {
        group: EditGroupId,
        #[serde(default)]
        folder: Option<TrackId>,
    },
    /// Give every track a source lane (the comp that plays) and an edit
    /// lane holding a copy of it, playing; `reset` copies the source onto
    /// the edit lane again. Old `DRUMS_EDIT_LANES`.
    SetUpLanes {
        group: EditGroupId,
        #[serde(default)]
        reset: bool,
    },
    /// Mark every track of the group with its kind in the kit, by the
    /// template's naming (`kit_kind_of`): one `set_track_kind` each, one
    /// undo step. Old `SESSION_MARK_KINDS`.
    MarkKinds { group: EditGroupId },
    /// Find every event once, as one id across the group's tracks. Old
    /// `HITS_DETECT`.
    Detect {
        group: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
        #[serde(default)]
        classes: Vec<ClassLabel>,
        /// Analyse every recording and keep its hits through comp changes.
        #[serde(default)]
        all_takes: bool,
        #[serde(default)]
        settings: DetectPatch,
    },
    /// Place an event by hand where `at` is recorded (or, `now`, where it
    /// plays), snapped to the attack on its first source unless not.
    /// Old `HITS_ADD`.
    AddSnappedEvent {
        group: EditGroupId,
        class: ClassLabel,
        at: f64,
        #[serde(default)]
        now: bool,
        #[serde(default = "yes")]
        snap: bool,
        #[serde(default)]
        note: String,
    },
    /// Move an event's marker and nothing of what's heard: to the attack
    /// near where it's put on its first source, unless not. It is as loud as
    /// what is under it there, and a hand's from then on. What rides it goes
    /// with it, as far from it as it was.
    #[serde(rename = "move_event_marker", alias = "move_marker")]
    MoveMarker {
        group: EditGroupId,
        id: EventId,
        to: Shift,
        #[serde(default = "yes")]
        snap: bool,
    },
    /// Write a whole edit in one step, solved at once. Old `DRUMS_APPLY`.
    Apply {
        group: EditGroupId,
        #[serde(default)]
        decisions: Decisions,
        /// Or a change list, matched to the events (±2 ms).
        #[serde(default)]
        list: Option<ChangeList>,
    },
    /// Corrections by bar and beat, as one apply. Old `DRUMS_FIX`.
    Fix { group: EditGroupId, fixes: Vec<Fix> },
    /// Plan where every event goes (and, `apply`, apply it). Old `DRUMS_PLAN`.
    Plan {
        group: EditGroupId,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        settings: crate::plan::Settings,
        #[serde(default)]
        apply: bool,
    },
    /// Cut every track a lead before each event and move them together so
    /// each event lands on its target, seams crossfaded. A locked event
    /// (approved) stays where it plays, and one a hand placed does unless a
    /// span asked for holds it. Old `QUANTIZE`, `EDIT_QUANTIZE`.
    QuantizeEvents {
        group: EditGroupId,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        settings: Patch,
        #[serde(default)]
        lock: Option<ClassLabel>,
        /// Several stretches, each with its own settings, one slip.
        #[serde(default)]
        plan: Vec<PlanStep>,
    },
    /// Clear every edit and quantize again (`plan` kept with the song; none:
    /// the last). Old `DRUMS_REQUANTIZE`.
    Requantize {
        group: EditGroupId,
        #[serde(default)]
        plan: Option<Vec<PlanStep>>,
        #[serde(default)]
        keep_manual: bool,
    },
    /// Put a stretch back as recorded, every track. Old `DRUMS_REVERT`,
    /// `EDIT_REVERT`.
    Revert {
        group: EditGroupId,
        #[serde(rename = "where")]
        place: Where,
        /// A protect zone over it.
        #[serde(default)]
        hold: bool,
        /// Events a hand placed stay where it put them; otherwise their
        /// placements are forgotten with the rest.
        #[serde(default)]
        keep_manual: bool,
    },
    /// Move events so they play at `to`: the group cut a lead before and
    /// moved together, neighbours left, seams crossfaded. Old `HITS_PLACE`.
    Place {
        group: EditGroupId,
        ids: Vec<EventId>,
        to: Shift,
        /// To the nearest thirty-second or sixteenth triplet within 12 ms.
        #[serde(default = "yes")]
        snap: bool,
    },
    /// Move an event by stretching the slices either side. Old `HITS_STRETCH`.
    Stretch { group: EditGroupId, id: EventId, to: Shift },
    /// Take events' sound out: their slice cut out, the slice before drawn
    /// on. Old `HITS_DELETE`.
    Delete { group: EditGroupId, ids: Vec<EventId> },
    /// Take a stretch out of some (or every) track's edit lane: cut at both
    /// ends, 2 ms fades. Old `DRUMS_REMOVE`.
    RemoveSpan {
        group: EditGroupId,
        span: Span,
        #[serde(default)]
        tracks: Vec<TrackId>,
    },
    /// Fill the silences an edit left where the recording sounds, on every
    /// track alike: a short one by the slice after reaching back into its
    /// ring, a longer one by the ring before it drawn out or played on. No
    /// event moves; a stop in the recording itself stays.
    FillGaps {
        group: EditGroupId,
        /// Everywhere, when none.
        #[serde(default, rename = "where")]
        place: Where,
    },
    /// Put the clips that were moved since the edit back where it had them
    /// (`edit_read.moved_clips` lists them): all of them, or those over
    /// `span`, seconds, and those that went `by_ms`, as a stretch in that
    /// list says. Every mic that moved goes back by what it moved; a clip
    /// locked by itself stays. Refused on a kit locked in place.
    PutBack {
        group: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
        #[serde(default)]
        by_ms: Option<f64>,
    },
    /// The edit is finished: every track of the group locked, so no drag,
    /// nudge, cut or quantize moves anything on it. Where each clip is now is
    /// where it belongs from then on. Mixing, effects, hits and samples go on
    /// as before. `locked: false` lets go of them again.
    LockInPlace {
        group: EditGroupId,
        #[serde(default = "yes")]
        locked: bool,
    },
    /// Even each class out toward its median. Old `DRUMS_LEVEL`, `EDIT_LEVEL`.
    Level {
        group: EditGroupId,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        classes: Vec<ClassLabel>,
        /// Percent for every class; none: each class's preset value.
        #[serde(default)]
        consistency: Option<f64>,
        #[serde(default = "six")]
        range_db: f64,
        #[serde(default)]
        whole_song: bool,
    },
    /// How strong hits play their samples, 1 to 127: `to` a strength, `by`
    /// some more or less, `even` them out towards their own drum's middle by
    /// a percentage, or back to what was `measured`. The hits named in `ids`,
    /// or those playing at `where`, of `classes` when given. Heard at once,
    /// kept when hits are detected again; the recording itself isn't changed
    /// (`edit.level` is for that). A hit that plays no sample is left alone,
    /// and the answer's notes count them. `edit_read.events` lists what a
    /// hand set as `velocity`.
    SetStrength {
        group: EditGroupId,
        #[serde(default)]
        ids: Vec<EventId>,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        classes: Vec<ClassLabel>,
        change: crate::StrengthChange,
    },
    /// Propose fill zones where the player leaves the groove. Old `ZONES_FIND`.
    FindZones {
        group: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
    },
    /// Propose grid zones where the written part is on a triplet grid. Old
    /// `TRACK_GRID_FROM_MIDI`.
    GridFromNotes {
        group: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
    },
    /// Write the events as MIDI, each class on its note, on `track`. The
    /// edits asked for here keep the notes with the hits; after one made to
    /// the items by hand, ask again. Old `DRUMS_HITS_MIDI`.
    EventsToNotes {
        group: EditGroupId,
        track: TrackId,
        #[serde(default)]
        classes: Vec<ClassLabel>,
    },
    /// Where a class's key track heard nothing, make it from its signal
    /// tracks' sure events, as MIDI notes (the trigger is MIDI). Old
    /// `DRUMS_TRIGGERS_FROM_MICS`.
    KeyFromEvents {
        group: EditGroupId,
        #[serde(default)]
        classes: Vec<ClassLabel>,
    },
    /// Give every event its take's own id. Old `HITS_RENEW_IDS`.
    RenewIds { group: EditGroupId },
    /// Time the pipeline from a stage, `repeat` times; back to the mark
    /// after unless `keep`. Old `DRUMS_BENCH`.
    Bench {
        group: EditGroupId,
        from: BenchFrom,
        #[serde(default)]
        list: Option<ChangeList>,
        #[serde(default = "one")]
        repeat: u32,
        #[serde(default)]
        keep: bool,
    },
}

fn yes() -> bool {
    true
}

fn six() -> f64 {
    6.0
}

fn one() -> u32 {
    1
}

/// Every read. As JSON `{"action": "events", "group": 1}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EditQuery {
    /// The events (old `HITS_LIST`, `hits_list`).
    Events {
        group: EditGroupId,
        #[serde(default)]
        filter: EventFilter,
    },
    /// What the detector saw around an event (old `HITS_EXPLAIN`).
    Explain {
        group: EditGroupId,
        #[serde(default)]
        id: Option<EventId>,
        #[serde(default)]
        at: Option<f64>,
        #[serde(default)]
        class: Option<ClassLabel>,
        #[serde(default)]
        window_ms: Option<f64>,
        #[serde(default)]
        points: Option<u32>,
    },
    /// How the edit plays each event of the source take: once, nowhere,
    /// twice (old `HITS_AUDIT`).
    Audit {
        group: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
    },
    /// Bar by bar: sections, takes, zones, events, written notes (old
    /// `DRUMS_BARS`; at most 64 bars).
    Bars {
        group: EditGroupId,
        from_bar: i32,
        to_bar: Option<i32>,
    },
    /// The edit lane's slices, flagged slow or fast (old `SLICES_LIST`).
    Slices {
        group: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
        #[serde(default)]
        track: Option<TrackId>,
        #[serde(default)]
        flagged: bool,
    },
    /// Every event against the written part (old `DRUMS_REVIEW`).
    Review {
        group: EditGroupId,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        fills: bool,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// One class's events against its written notes (old `DRUMS_COMPARE`).
    Compare {
        group: EditGroupId,
        class: ClassLabel,
        #[serde(default)]
        span: Option<Span>,
        #[serde(default)]
        window_ms: Option<f64>,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// Each section's groove (old `DRUMS_GROOVE`).
    Groove {
        group: EditGroupId,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        triplets: bool,
    },
    /// Whether the MIDI on `track` (where `events_to_notes` wrote the
    /// events) plays them where they play (old `DRUMS_HITS_CHECK`, which
    /// found its `Drum Hits` track by name; here the call names it, since
    /// nothing records where an `events_to_notes` wrote).
    NotesInStep {
        group: EditGroupId,
        track: TrackId,
        #[serde(default)]
        span: Option<Span>,
    },
    /// The written part's note numbers mapped to classes, learned and by
    /// hand (old `DRUMS_REFERENCE_MAP` without `set`).
    NoteMap { group: EditGroupId },
    /// A class's fundamental, Hz, read off `sources` after each of `key`'s
    /// events, inside `band_hz` (or the class's preset band). Old
    /// `DRUMS_FUNDAMENTAL`, `drums_fundamental`.
    Fundamental {
        group: EditGroupId,
        class: ClassLabel,
        key: TrackId,
        sources: Vec<TrackId>,
        #[serde(default)]
        band_hz: Option<(f64, f64)>,
    },
    /// The edit settings (old `DRUMS_EDIT_SETTINGS`).
    Settings { group: EditGroupId },
    /// The detector settings (old `HITS_SETTINGS` with none given).
    DetectSettings { group: EditGroupId },
    /// The zones, protect zones first (old `ZONES_LIST`).
    Zones { group: EditGroupId },
    /// Every event as a change list (old `DRUMS_EDIT_EXPORT`; writing the
    /// file is the caller's).
    ChangeList { group: EditGroupId },
    /// What an edit would act on (old `EDIT_SCOPE`).
    Scope { scope: Scope },
    /// The part as written (the song's drum MIDI): each note of a class,
    /// through the group's note map, or of a note number; its time, bar,
    /// beat and velocity, a page at a time (old `DRUMS_REFERENCE`).
    WrittenNotes {
        group: EditGroupId,
        written: Written,
        #[serde(default)]
        span: Option<Span>,
        /// Which page of at most 256 notes, from 0.
        #[serde(default)]
        page: u32,
    },
    /// How the edit stands: how far every event plays from its line, and
    /// the places worth a listen, worst first. Lines as the group's
    /// settings (`settings` over them) say; an approved or hand-placed
    /// event has been judged and is not listed again.
    Judge {
        group: EditGroupId,
        #[serde(default, rename = "where")]
        place: Where,
        #[serde(default)]
        settings: Patch,
        /// Only these kinds of place (every kind when none).
        #[serde(default)]
        kinds: Vec<SpotKind>,
        /// How many places to list, 50 unless said.
        #[serde(default)]
        limit: Option<u32>,
    },
    /// The markers with no hit under them: where none of its class's mics
    /// hears a stroke begin. One approved has been listened to and is not
    /// listed again.
    NoHit {
        group: EditGroupId,
        /// Only the markers that play here.
        #[serde(default)]
        span: Option<Span>,
        /// How many to list, 200 unless said.
        #[serde(default)]
        limit: Option<u32>,
    },
    /// The clips that are no longer where the edit put them: how many, the
    /// stretches that went together and how far in ms (early is negative),
    /// and each clip. `locked` says the kit is locked in place, `known` how
    /// many clips say where they were put: none do on a kit edited before
    /// that was kept, until it is locked or edited again.
    MovedClips {
        group: EditGroupId,
        /// Only those over it.
        #[serde(default)]
        span: Option<Span>,
        /// How many clips to list, 200 unless said.
        #[serde(default)]
        limit: Option<u32>,
    },
    /// What a request would come to, with nothing changed: every event's
    /// move, the timing before and after, the places to listen to after.
    Preview {
        #[schemars(with = "PreviewRequest")]
        request: Box<EditRequest>,
        /// Its item actions too.
        #[serde(default)]
        items: bool,
        #[serde(default)]
        limit: Option<u32>,
        /// The most moves told, the furthest ones: 40 when none; all of them
        /// are counted in `report`.
        #[serde(default)]
        moves: Option<u32>,
    },
}

/// Which written notes: a class's, through the note map, or a note number's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Written {
    Class(ClassLabel),
    Note(u8),
}

/// Which events a list gives (old `HITS_LIST`'s narrowing).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct EventFilter {
    pub classes: Vec<ClassLabel>,
    /// Where they play now.
    pub span: Option<Span>,
    pub playing: bool,
    pub bars: Option<(i32, i32)>,
    pub take: Option<String>,
    pub flag: Option<crate::Flag>,
    pub origin: Option<crate::Origin>,
    pub heard: Option<crate::Heard>,
    pub offset: u32,
    pub limit: Option<u32>,
    pub compact: bool,
}

/// `conflicts` for a person: the first, without its kind and the events'
/// ids (`order at 1.250 s (e4, e5): why`), and how many more there are.
fn in_the_way(conflicts: &[String]) -> String {
    let Some(first) = conflicts.first() else {
        return "the hits get in each other's way".into();
    };
    let said = || {
        let (place, rest) = first.split_once(" (")?;
        let (_, at) = place.split_once(" at ")?;
        let (_, why) = rest.split_once("): ")?;
        Some(format!("the hits at {at}: {why}"))
    };
    let said = said().unwrap_or_else(|| first.clone());
    match conflicts.len() {
        1 => said,
        more => format!("{said} (and {} more)", more - 1),
    }
}

/// Why a computed edit was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RequestError {
    /// What the document refuses of a tried outcome.
    #[error("{why}")]
    Refused { why: String },
    #[error("no folder of the song is a drum kit: name the folder")]
    NoKit,
    #[error("nothing under track {} holds anything", folder.0)]
    EmptyFolder { folder: TrackId },
    #[error("there is no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("a revert needs a stretch of time: the whole song isn't put back by accident")]
    NeedsAStretch,
    #[error("a consistency of {percent} % isn't between 0 and 100")]
    BadConsistency { percent: f64 },
    #[error("a range of {db} dB isn't above 0")]
    BadRange { db: f64 },
    #[error("nothing to do: no events named")]
    NothingNamed,
    #[error("track {} has no source and edit lanes yet: set the lanes up first", track.0)]
    NoLanes { track: TrackId },
    #[error("'{address}' isn't a bar.beat address")]
    BadAddress { address: String },
    #[error("no event plays within 60 ms of {address}")]
    NothingThere { address: String },
    #[error("a slice would play at {rate}, outside 0.1 to 4 times")]
    RateOutOfRange { rate: f64 },
    #[error("a slice would be shorter than its attack")]
    ShorterThanItsAttack,
    /// An apply that can't be done without a choice: each conflict said.
    #[error("{}", in_the_way(conflicts))]
    Conflicts { conflicts: Vec<String> },
    #[error("events struck together ({} and {}) can't be deleted apart", first.0, second.0)]
    StruckTogether { first: EventId, second: EventId },
    #[error("a change list of format '{format}' isn't one this reads")]
    BadListFormat { format: String },
    #[error("the band from {low} to {high} Hz is no band")]
    BadBand { low: f64, high: f64 },
    #[error("class {} has no band: give one", class.0)]
    NoBand { class: ClassLabel },
    #[error("{} has no written note: the note map doesn't name one", class.0)]
    NotMapped { class: ClassLabel },
    #[error("note {note} isn't a MIDI note (0 to 127)")]
    NotANote { note: u8 },
    #[error("class {} has no written note: map one first", class.0)]
    NoNote { class: ClassLabel },
    #[error("a bench repeats at least once")]
    NoRepeat,
    #[error("there's no section called {name}")]
    NoSuchSection { name: String },
    #[error("{why}")]
    Scope { why: String },
    #[error("track {} has nothing to hear there", track.0)]
    NothingToHear { track: TrackId },
    #[error("the audio couldn't be read: {why}")]
    Media { why: String },
    #[error("stopped part way: nothing was changed")]
    Cancelled,
    /// No track holds the group's written part.
    #[error("no track holds the written part: a MIDI track named for the group's material and MIDI (`Drum MIDI`)")]
    NoWrittenPart,
    #[error("too few bars of events in {name} to learn a groove from")]
    TooFewBars { name: String },
    #[error("no events play in the stretch to plan")]
    NothingToPlan,
    /// What this editor can't work out yet, and what it waits on.
    #[error("not yet: {why}")]
    NotYet { why: String },
    /// What the document refuses, written as it writes itself (its own
    /// `error` word), so it reads back as itself.
    #[error(transparent)]
    #[serde(untagged)]
    Editing(#[from] EditingError),
}

/// The change list formats a list may have: this one and the old one.
pub const LIST_FORMATS: [&str; 2] = ["studio.edit-list/1", "studio.drum-edit/1"];

fn check_where(place: &Where) -> Result<(), RequestError> {
    for span in &place.spans {
        check_span(*span)?;
    }
    Ok(())
}

fn check_span(span: Span) -> Result<(), RequestError> {
    if span.is_time() {
        Ok(())
    } else {
        Err(EditingError::EmptySpan {
            from: span.from,
            to: span.to,
        }
        .into())
    }
}

impl EditRequest {
    /// What it's called while it's worked out.
    #[must_use]
    pub fn called(&self) -> &'static str {
        match self {
            EditRequest::SetUpKit { .. } | EditRequest::SetUpLanes { .. } => "Edit lanes",
            EditRequest::MarkKinds { .. } => "Kit pieces",
            EditRequest::Detect { .. } => "Hits",
            EditRequest::AddSnappedEvent { .. } => "Add hit",
            EditRequest::MoveMarker { .. } => "Move marker",
            EditRequest::Apply { .. } => "Edit",
            EditRequest::Fix { .. } => "Fix hits",
            EditRequest::Plan { .. } | EditRequest::QuantizeEvents { .. } | EditRequest::Requantize { .. } => "Quantize",
            EditRequest::Revert { .. } => "As recorded",
            EditRequest::Place { .. } | EditRequest::Stretch { .. } => "Move hit",
            EditRequest::Delete { .. } => "Delete hits",
            EditRequest::RemoveSpan { .. } => "Remove",
            EditRequest::FillGaps { .. } => "Fill gaps",
            EditRequest::PutBack { .. } => "Put back",
            EditRequest::LockInPlace { locked: true, .. } => "Locked in place",
            EditRequest::LockInPlace { locked: false, .. } => "Unlocked",
            EditRequest::Level { .. } => "Even out hits",
            EditRequest::SetStrength { .. } => "Hit strength",
            EditRequest::FindZones { .. } | EditRequest::GridFromNotes { .. } => "Fills",
            EditRequest::EventsToNotes { .. } => "Hits to MIDI",
            EditRequest::KeyFromEvents { .. } => "Triggers",
            EditRequest::RenewIds { .. } => "Renew hits",
            EditRequest::Bench { .. } => "Speed",
        }
    }

    /// [`called`](Self::called), and what it's done to (`Hits, Drums`).
    #[must_use]
    pub fn called_on(&self, name: &str) -> String {
        if name.is_empty() {
            self.called().into()
        } else {
            alloc::format!("{}, {name}", self.called())
        }
    }

    /// The group it edits.
    #[must_use]
    pub fn group(&self) -> EditGroupId {
        match self {
            EditRequest::SetUpKit { group, .. }
            | EditRequest::SetUpLanes { group, .. }
            | EditRequest::Detect { group, .. }
            | EditRequest::AddSnappedEvent { group, .. }
            | EditRequest::MoveMarker { group, .. }
            | EditRequest::Apply { group, .. }
            | EditRequest::Fix { group, .. }
            | EditRequest::Plan { group, .. }
            | EditRequest::QuantizeEvents { group, .. }
            | EditRequest::Requantize { group, .. }
            | EditRequest::Revert { group, .. }
            | EditRequest::Place { group, .. }
            | EditRequest::Stretch { group, .. }
            | EditRequest::Delete { group, .. }
            | EditRequest::RemoveSpan { group, .. }
            | EditRequest::FillGaps { group, .. }
            | EditRequest::PutBack { group, .. }
            | EditRequest::LockInPlace { group, .. }
            | EditRequest::Level { group, .. }
            | EditRequest::SetStrength { group, .. }
            | EditRequest::FindZones { group, .. }
            | EditRequest::GridFromNotes { group, .. }
            | EditRequest::EventsToNotes { group, .. }
            | EditRequest::KeyFromEvents { group, .. }
            | EditRequest::RenewIds { group }
            | EditRequest::MarkKinds { group }
            | EditRequest::Bench { group, .. } => *group,
        }
    }

    /// Whether it cuts the edit lanes (and so needs them set up).
    #[must_use]
    pub fn cuts(&self) -> bool {
        match self {
            EditRequest::Apply { .. }
            | EditRequest::Fix { .. }
            | EditRequest::QuantizeEvents { .. }
            | EditRequest::Requantize { .. }
            | EditRequest::Revert { .. }
            | EditRequest::Place { .. }
            | EditRequest::Stretch { .. }
            | EditRequest::Delete { .. }
            | EditRequest::RemoveSpan { .. }
            | EditRequest::FillGaps { .. } => true,
            EditRequest::Plan { apply, .. } => *apply,
            EditRequest::SetUpKit { .. }
            | EditRequest::SetUpLanes { .. }
            | EditRequest::MarkKinds { .. }
            | EditRequest::Detect { .. }
            | EditRequest::AddSnappedEvent { .. }
            | EditRequest::MoveMarker { .. }
            | EditRequest::PutBack { .. }
            | EditRequest::LockInPlace { .. }
            | EditRequest::Level { .. }
            | EditRequest::SetStrength { .. }
            | EditRequest::FindZones { .. }
            | EditRequest::GridFromNotes { .. }
            | EditRequest::EventsToNotes { .. }
            | EditRequest::KeyFromEvents { .. }
            | EditRequest::RenewIds { .. }
            | EditRequest::Bench { .. } => false,
        }
    }

    /// What the document alone refuses of this request.
    ///
    /// # Errors
    ///
    /// The group isn't there; an event named isn't; a stretch isn't one; a
    /// number is out of range; a cut on a track whose lanes aren't set up;
    /// a revert of the whole song; a change list of another format.
    pub fn check(&self, editing: &Editing) -> Result<(), RequestError> {
        let tracks = editing.group(self.group()).map_or(&[][..], |group| &group.tracks);
        if self.cuts()
            && let Some(bare) = tracks.iter().find(|t| t.lanes.is_none())
        {
            return Err(RequestError::NoLanes { track: bare.track });
        }
        self.check_but_lanes(editing)
    }

    /// [`check`](Self::check), the lanes a cut needs aside: one tried and
    /// not done is given them.
    fn check_but_lanes(&self, editing: &Editing) -> Result<(), RequestError> {
        let id = self.group();
        if let EditRequest::SetUpKit { .. } = self {
            // The one request that makes its group.
            return if editing.group(id).is_some() {
                Err(EditingError::GroupExists { id }.into())
            } else {
                Ok(())
            };
        }
        let group = editing.group(id).ok_or(EditingError::NoSuchGroup { id })?;
        let known = |ids: &[EventId]| -> Result<(), RequestError> {
            for event in ids {
                group.event(event).ok_or_else(|| EditingError::NoSuchEvent { id: event.clone() })?;
            }
            Ok(())
        };
        match self {
            EditRequest::SetUpKit { .. }
            | EditRequest::SetUpLanes { .. }
            | EditRequest::RenewIds { .. }
            | EditRequest::MarkKinds { .. }
            | EditRequest::LockInPlace { .. }
            | EditRequest::FindZones { span: None, .. }
            | EditRequest::GridFromNotes { span: None, .. }
            | EditRequest::KeyFromEvents { .. } => Ok(()),
            EditRequest::FindZones { span: Some(span), .. } | EditRequest::GridFromNotes { span: Some(span), .. } => check_span(*span),
            EditRequest::Detect { span, .. } | EditRequest::PutBack { span, .. } => span.map_or(Ok(()), check_span),
            EditRequest::MoveMarker { id, to, .. } => {
                known(core::slice::from_ref(id))?;
                Ok(to.check()?)
            }
            EditRequest::AddSnappedEvent { at, .. } => {
                if at.is_finite() {
                    Ok(())
                } else {
                    Err(EditingError::NotATime { at: *at }.into())
                }
            }
            EditRequest::Apply { decisions, list, .. } => {
                if let Some(list) = list
                    && !LIST_FORMATS.contains(&list.format.as_str())
                {
                    return Err(RequestError::BadListFormat {
                        format: list.format.clone(),
                    });
                }
                let named: Vec<EventId> = decisions
                    .targets
                    .keys()
                    .chain(&decisions.remove)
                    .chain(&decisions.delete)
                    .chain(decisions.rides.keys())
                    .chain(decisions.rides.values())
                    .cloned()
                    .collect();
                known(&named)?;
                if let Some(at) = decisions.targets.values().find(|t| !t.is_finite()) {
                    return Err(EditingError::NotATime { at: *at }.into());
                }
                if let Some((rider, _)) = decisions.rides.iter().find(|(rider, leader)| rider == leader) {
                    return Err(EditingError::RidesItself { id: rider.clone() }.into());
                }
                Ok(())
            }
            EditRequest::Fix { fixes, .. } => {
                if fixes.is_empty() {
                    Err(RequestError::NothingNamed)
                } else {
                    Ok(())
                }
            }
            EditRequest::Plan { place, .. } => check_where(place),
            EditRequest::QuantizeEvents { place, plan, .. } => {
                check_where(place)?;
                plan.iter().try_for_each(|step| check_where(&step.place))
            }
            EditRequest::Requantize { plan, .. } => plan.iter().flatten().try_for_each(|step| check_where(&step.place)),
            EditRequest::Revert { place, .. } => {
                if place.is_everywhere() {
                    return Err(RequestError::NeedsAStretch);
                }
                check_where(place)
            }
            EditRequest::Place { ids, to, .. } => {
                if ids.is_empty() {
                    return Err(RequestError::NothingNamed);
                }
                known(ids)?;
                shift_ok(*to)
            }
            EditRequest::Stretch { id, to, .. } => {
                known(core::slice::from_ref(id))?;
                shift_ok(*to)
            }
            EditRequest::Delete { ids, .. } => {
                if ids.is_empty() {
                    return Err(RequestError::NothingNamed);
                }
                known(ids)
            }
            EditRequest::RemoveSpan { span, tracks, .. } => {
                check_span(*span)?;
                match tracks.iter().find(|t| !group.has(**t)) {
                    Some(track) => Err(EditingError::NotInGroup { track: *track }.into()),
                    None => Ok(()),
                }
            }
            EditRequest::FillGaps { place, .. } => check_where(place),
            EditRequest::Level {
                place,
                consistency,
                range_db,
                ..
            } => {
                check_where(place)?;
                if let Some(percent) = consistency
                    && !(0.0..=100.0).contains(percent)
                {
                    return Err(RequestError::BadConsistency { percent: *percent });
                }
                if *range_db > 0.0 {
                    Ok(())
                } else {
                    Err(RequestError::BadRange { db: *range_db })
                }
            }
            EditRequest::SetStrength {
                ids,
                place,
                classes,
                change,
                ..
            } => {
                known(ids)?;
                check_where(place)?;
                match change {
                    // One strength for everything is no doubt a hit forgotten.
                    crate::StrengthChange::To { .. } if ids.is_empty() && place.is_everywhere() && classes.is_empty() => {
                        Err(RequestError::NothingNamed)
                    }
                    crate::StrengthChange::To { velocity } => Ok(crate::check_velocity(*velocity)?),
                    crate::StrengthChange::Even { percent } if !(0.0..=100.0).contains(percent) => {
                        Err(RequestError::BadConsistency { percent: *percent })
                    }
                    crate::StrengthChange::By { .. } | crate::StrengthChange::Even { .. } | crate::StrengthChange::Measured => Ok(()),
                }
            }
            EditRequest::EventsToNotes { classes, .. } => match classes.iter().find(|class| group.note_of(class).is_none()) {
                Some(class) => Err(RequestError::NoNote { class: class.clone() }),
                None => Ok(()),
            },
            EditRequest::Bench { repeat, .. } => {
                if *repeat == 0 {
                    Err(RequestError::NoRepeat)
                } else {
                    Ok(())
                }
            }
        }
    }
}

fn shift_ok(to: Shift) -> Result<(), RequestError> {
    let value = match to {
        Shift::To { seconds } => seconds,
        Shift::By { ms } => ms,
    };
    if value.is_finite() {
        Ok(())
    } else {
        Err(EditingError::NotATime { at: value }.into())
    }
}

impl EditQuery {
    /// What the document alone refuses of this read.
    ///
    /// # Errors
    ///
    /// The group isn't there, an event named isn't, a stretch or band isn't one.
    pub fn check(&self, editing: &Editing) -> Result<(), RequestError> {
        let group = match self {
            EditQuery::Scope { .. } => return Ok(()),
            EditQuery::Events { group, .. }
            | EditQuery::Explain { group, .. }
            | EditQuery::Audit { group, .. }
            | EditQuery::Bars { group, .. }
            | EditQuery::Slices { group, .. }
            | EditQuery::Review { group, .. }
            | EditQuery::Compare { group, .. }
            | EditQuery::Groove { group, .. }
            | EditQuery::NotesInStep { group, .. }
            | EditQuery::NoteMap { group }
            | EditQuery::Fundamental { group, .. }
            | EditQuery::Settings { group }
            | EditQuery::DetectSettings { group }
            | EditQuery::Zones { group }
            | EditQuery::ChangeList { group }
            | EditQuery::WrittenNotes { group, .. }
            | EditQuery::NoHit { group, .. }
            | EditQuery::MovedClips { group, .. }
            | EditQuery::Judge { group, .. } => *group,
            EditQuery::Preview { request, .. } => {
                return match **request {
                    EditRequest::QuantizeEvents { .. } => request.check_but_lanes(editing),
                    _ => request.check(editing),
                };
            }
        };
        let group = editing.group(group).ok_or(EditingError::NoSuchGroup { id: group })?;
        match self {
            EditQuery::Explain { id: Some(id), .. } => {
                group.event(id).ok_or_else(|| EditingError::NoSuchEvent { id: id.clone() })?;
                Ok(())
            }
            EditQuery::Audit { span: Some(span), .. }
            | EditQuery::Slices { span: Some(span), .. }
            | EditQuery::NoHit { span: Some(span), .. }
            | EditQuery::MovedClips { span: Some(span), .. }
            | EditQuery::NotesInStep { span: Some(span), .. } => check_span(*span),
            EditQuery::Fundamental { class, band_hz, .. } => match band_hz.or_else(|| group.preset.class(class).and_then(|c| c.band_hz)) {
                None => Err(RequestError::NoBand { class: class.clone() }),
                Some((low, high)) if !(low > 0.0 && high > low) => Err(RequestError::BadBand { low, high }),
                Some(_) => Ok(()),
            },
            EditQuery::Review { place, .. } | EditQuery::Groove { place, .. } | EditQuery::Judge { place, .. } => check_where(place),
            EditQuery::WrittenNotes { written, span, .. } => {
                match written {
                    Written::Class(class) if group.note_of(class).is_none() => {
                        return Err(RequestError::NotMapped { class: class.clone() });
                    }
                    Written::Note(note) if *note > 127 => return Err(RequestError::NotANote { note: *note }),
                    Written::Class(_) | Written::Note(_) => {}
                }
                span.map_or(Ok(()), check_span)
            }
            EditQuery::Events { .. }
            | EditQuery::Explain { id: None, .. }
            | EditQuery::Audit { span: None, .. }
            | EditQuery::Bars { .. }
            | EditQuery::Slices { span: None, .. }
            | EditQuery::Compare { .. }
            | EditQuery::NoHit { span: None, .. }
            | EditQuery::MovedClips { span: None, .. }
            | EditQuery::NotesInStep { span: None, .. }
            | EditQuery::NoteMap { .. }
            | EditQuery::Settings { .. }
            | EditQuery::DetectSettings { .. }
            | EditQuery::Zones { .. }
            | EditQuery::ChangeList { .. }
            | EditQuery::Preview { .. }
            | EditQuery::Scope { .. } => Ok(()),
        }
    }
}

/// The JSON Schema of [`EditRequest`].
pub fn request_schema() -> schemars::Schema {
    schemars::schema_for!(EditRequest)
}

/// The JSON Schema of [`EditQuery`].
pub fn query_schema() -> schemars::Schema {
    schemars::schema_for!(EditQuery)
}
