//! The project: everything a song's document holds, and the one way to
//! change it.
//!
//! - [`ProjectState`]: the tracks and the items on them, the tempo map, the
//!   markers and regions, the routing, the mixer's strips, looks and
//!   settings, the groups and VCAs, the mix snapshots, the effect chains
//!   and the automation, as plain values. As JSON it's also the
//!   **neutral description** a project is opened from (`engine open
//!   song.json`, and every test fixture): `{"tracks": [...], "items":
//!   [...], ...}`, each track carrying its strip (`gain`, `pan`, `muted`…)
//!   as step 2's did.
//! - [`ProjectAction`]: an action of one of those contracts, or undo/redo,
//!   and [`ProjectState::apply`]: each part changed by its own contract's
//!   rule, and what depends on something removed removed with it (a
//!   track's items, sends, strip, effects and envelopes). A grouped gesture
//!   ([`ProjectAction::Grouped`]) is the gang rule's list of mixer actions
//!   (`group::Groups::ganged`) and a snapshot recall its list of mixer,
//!   routing and effect actions (`mix_snapshot::recall`), each one step;
//!   a plain mixer action moves only its own strip.
//! - [`Project`]: the service whoever holds the document implements.
//!
//! **An importer's seam**: whatever reads another format builds a
//! [`ProjectState`] (through [`Parts`]) and runs
//! [`ProjectState::building_actions`] as one step.
//!
//! Items keep their places by their **timebase** (`timebase`): after a
//! tempo edit an item whose timebase is a beats mode stays on its beats
//! and its seconds follow; after any other edit its beats are pinned again
//! from its seconds. The project's default and each track's override are
//! [`ProjectState::timebases`].
//!
//! Kept by `project-document` (in memory) and `session-history` (a session
//! folder: the history in `.session-history`, and `<name>.session`, the
//! project as text, written and read by `session-text`).
//!
//! **Not here yet** (today's document has them; each has a home): ext
//! state, checkpoints and branches, autosave, migrating the old `.session`
//! formats, the drift check against the engine. Presence and the window's
//! view are `timeline`'s, never the document's.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    borrow::Cow,
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

mod apply;
mod baking;
mod building;
mod copies;
mod edits;
mod in_beats;
pub mod lanes;
mod macros;
mod new_tracks;
mod numbers;
mod on_beats;
mod outline;
mod over;
mod parts;
pub mod prints;
mod rides;
mod seek_preroll;
mod snapshot_rides;
mod song_tracks;
mod undo;
mod vca;

pub use self::seek_preroll::{MAX_SEEK_PREROLL_MS, SeekPreroll, SeekPrerollAction, SeekPrerollError};
pub use self::song_tracks::{SongTracks, SongTracksAction, SongTracksError};

pub use building::{list_building_actions, strip_actions};
pub use in_beats::InBeats;
pub use outline::{ItemsBetween, MOST_ITEMS, TrackLine};
pub use parts::Parts;

use automation::{Automation, AutomationAction, AutomationError, AutomationItemAction, AutomationItemError, AutomationItems, Envelope};
use clip_grid::{ClipGrid, ClipGridAction, ClipGridError};
use comment::{CommentAction, CommentError, Comments};
use comping::{CompHoldAction, CompHoldError, CompHolds};
use editing::{Editing, EditingAction, EditingError};
use effect_chains::old::{ChainSlots, FxAction};
use effect_chains::{EffectChains, EffectsAction, EffectsError, EffectsMove, OwnedChain};
use fixture::{FixtureAction, FixtureError, FixtureLibrary};
use group::{GroupAction, GroupError, Groups};
use item::{Item, ItemAction, ItemError, Items};
use light_safety::{SafetyAction, SafetyError, SafetyRules};
use marker::{MarkerAction, MarkerError, Marks};
use marker::{PointOfInterestAction, PointOfInterestError, PointsOfInterest, TrackMarkAction, TrackMarkError, TrackMarks};
use mix_snapshot::{Change, Mix, MixSnapshots, SnapshotAction, SnapshotError};
use mix_variants::{MixVariantAction, MixVariantError, MixVariants};
use mixer::{Look, Mixer, MixerAction, MixerError, Strip, StripId, TrackPorts};
use note_map::{NoteMapAction, NoteMapError, NoteMaps};
use palette::{PaletteAction, PaletteError};
use patch::{Patch, PatchAction, PatchError};
use playback::{DeskAction, PlaybackError};
use recording::{RecordingAction, RecordingError, RecordingSettings};
use render_ahead::{LiveTrackAction, LiveTracks};
use routing::{Routing, RoutingAction, RoutingError, Send};
use schemars::JsonSchema;
use script_state::{ScriptState, ScriptStateAction, ScriptStateError};
use serde::{Deserialize, Serialize};
use show::{CueList, Declarations, DeclaredAction, DeclaredError, ShowAction, ShowDocument, ShowError};
use song_chart::{SongChart, SongChartAction, SongChartError};
use song_key::{SongKey, SongKeyAction, SongKeyError};
use tempo_map::{TempoAction, TempoError, TempoMap};
use timebase::Placed;
use timebase::{Timebase, TimebaseAction, TimebaseError, Timebases};
use track::{Track, TrackAction, TrackError, TrackId, Tracks};
use vocal_leveling::{LevelerAction, LevelerError, VocalLevelers};

use self::lanes::{Compings, LaneAction, OwnedComping, Owner, TakesAction};

/// The project, as values: what's shown and played.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Parts", into = "Parts")]
pub struct ProjectState {
    pub tracks: Tracks,
    pub items: Items,
    pub tempo: TempoMap,
    pub marks: Marks,
    pub routing: Routing,
    pub mixer: Mixer,
    /// Every owner's effects: a signal chain each. The project's own, and
    /// its only form (a slot list of old opens as its chains).
    pub effects: EffectChains,
    pub automation: Automation,
    /// Every track's lanes and comps, and every item's takes.
    pub compings: Compings,
    /// How it records.
    pub recording: RecordingSettings,
    pub groups: Groups,
    pub snapshots: MixSnapshots,
    /// The project's default item timebase and each track's override.
    pub timebases: Timebases,
    /// The edit groups: tracks edited as one, their events, zones and settings.
    pub editing: Editing,
    /// The lighting fixture types the show uses.
    pub fixtures: FixtureLibrary,
    /// Where each lighting fixture is on the wire and in the room.
    pub patch: Patch,
    /// The lighting show: its cue lists.
    pub show: ShowDocument,
    /// Each track's own regions and markers (edit zones, notes).
    pub track_marks: TrackMarks,
    /// Places to come back to, with a note, done or not.
    pub points_of_interest: PointsOfInterest,
    /// Mixes to choose between, in groups.
    pub mix_variants: MixVariants,
    /// What each group comped as one holds (by its folder track): the
    /// main take and the stretches kept.
    pub comp_holds: BTreeMap<TrackId, CompHolds>,
    /// The song's key and its changes.
    pub key: SongKey,
    /// The song's chord chart, as text.
    pub chart: SongChart,
    /// The lighting safety rules: the strobe ceiling, protected fixtures,
    /// panic, what happens on stop.
    pub safety: SafetyRules,
    /// Each leveled track's leveler.
    pub levelers: VocalLevelers,
    /// Pools of automation and the items that play them on envelopes.
    pub automation_items: AutomationItems,
    /// Tracks rendered live rather than ahead.
    pub live_tracks: LiveTracks,
    /// What a track's or an item's notes are called.
    pub note_maps: NoteMaps,
    /// Findings of the lighting check declared meant (a dark count-in),
    /// kept with the show (#1149).
    pub declared: Declarations,
    /// Whether a seek while playing waits for the sampler to rebuild
    /// before sound resumes, and for how long.
    pub seek_preroll: crate::SeekPreroll,
    /// What a track's MIDI sends where playing starts in the middle.
    pub midi_chase: midi_item::Chase,
    /// The track template the song goes by.
    pub song_tracks: SongTracks,
    /// What was said about the mix, where in the song, and the replies.
    pub comments: Comments,
    /// What scripts and agents keep with the song.
    pub script_state: ScriptState,
    /// The clips to launch from a grid of tracks and scenes (`clip_grid.*`).
    pub clip_grid: ClipGrid,
}

/// A track, its channel strip and its look, as a description has them:
/// one object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackEntry {
    #[serde(flatten)]
    pub track: Track,
    #[serde(flatten)]
    pub strip: Strip,
    #[serde(flatten)]
    pub look: Look,
    /// The MIDI ports its input and output are, beside their numbers.
    #[serde(flatten)]
    pub ports: TrackPorts,
    /// Its items' timebase, when it isn't the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timebase: Option<Timebase>,
}

impl From<Track> for TrackEntry {
    fn from(track: Track) -> TrackEntry {
        TrackEntry {
            track,
            strip: Strip::default(),
            look: Look::default(),
            ports: TrackPorts::default(),
            timebase: None,
        }
    }
}

impl ProjectState {
    /// Whether this is `other` as far as a view needs to know without
    /// looking at every item: its items the same list (shared, neither
    /// changed since one was copied from the other) and everything else
    /// equal. A project equal to `other` with its items read again apart
    /// answers no: a view that keeps what it made by this makes it again,
    /// never wrongly keeps it.
    #[must_use]
    pub fn same_as(&self, other: &ProjectState) -> bool {
        let ProjectState {
            tracks,
            items,
            tempo,
            marks,
            routing,
            mixer,
            effects,
            automation,
            compings,
            recording,
            groups,
            snapshots,
            timebases,
            editing,
            fixtures,
            patch,
            show,
            track_marks,
            points_of_interest,
            mix_variants,
            comp_holds,
            key,
            chart,
            levelers,
            automation_items,
            live_tracks,
            note_maps,
            safety,
            declared,
            seek_preroll,
            midi_chase,
            song_tracks,
            comments,
            script_state,
            clip_grid,
        } = self;
        items.shares(&other.items)
            && *tracks == other.tracks
            && *tempo == other.tempo
            && *marks == other.marks
            && *routing == other.routing
            && *mixer == other.mixer
            && *effects == other.effects
            && *automation == other.automation
            && *compings == other.compings
            && *recording == other.recording
            && *groups == other.groups
            && *snapshots == other.snapshots
            && *timebases == other.timebases
            && *editing == other.editing
            && *fixtures == other.fixtures
            && *patch == other.patch
            && *show == other.show
            && *track_marks == other.track_marks
            && *points_of_interest == other.points_of_interest
            && *mix_variants == other.mix_variants
            && *comp_holds == other.comp_holds
            && *key == other.key
            && *chart == other.chart
            && *levelers == other.levelers
            && *automation_items == other.automation_items
            && *live_tracks == other.live_tracks
            && *note_maps == other.note_maps
            && *safety == other.safety
            && *declared == other.declared
            && *seek_preroll == other.seek_preroll
            && *midi_chase == other.midi_chase
            && *song_tracks == other.song_tracks
            && *comments == other.comments
            && *script_state == other.script_state
            && *clip_grid == other.clip_grid
    }
}

impl ProjectState {
    /// Tracks and items, everything else as a new song has it. Each made
    /// valid by its own rule.
    pub fn from_parts(tracks: impl IntoIterator<Item = Track>, items: impl IntoIterator<Item = Item>) -> ProjectState {
        Parts {
            tracks: tracks.into_iter().map(TrackEntry::from).collect(),
            items: items.into_iter().collect(),
            ..Parts::default()
        }
        .into()
    }

    /// Whether what holds the parameter at `address` is there: the track,
    /// send, item (or the item's take), or effect block, by its id; the
    /// master, the project and the lighting and video systems always are.
    /// Whether the holder has that parameter is its catalogue's
    /// (`parameters::Catalogue`): an envelope on one it lacks is kept,
    /// unresolved, and `automation` refuses the forms no strip has.
    pub fn has_target(&self, address: &parameters::Address) -> bool {
        use parameters::Holder;
        match address.holder {
            Holder::Track(track) => self.tracks.get(TrackId(track)).is_some(),
            Holder::Send(send) => self.routing.send(routing::SendId(send)).is_some(),
            Holder::Item(item) => self.items.get(item::ItemId(item)).is_some(),
            // A take's envelope is there while the item has that take.
            Holder::Take { item, lane } => self
                .items
                .get(item::ItemId(item))
                .is_some_and(|item| item.takes.iter().any(|take| take.lane == comping::LaneId(lane))),
            Holder::Slot(block) => self.effects.block(block).is_some(),
            Holder::Master | Holder::Project | Holder::Lighting | Holder::Video => true,
        }
    }

    /// Whose automation mode the envelope on `address` plays and writes by:
    /// a strip's own track (or the master); a send's, its source track's;
    /// an effect block's, the track whose chain holds it (an item's chain,
    /// that item's track); an item's or take's, the item's track. `None`
    /// for what no track owns (the project, lighting, video) or what isn't
    /// there: such an envelope plays as read.
    pub fn mode_owner(&self, address: &parameters::Address) -> Option<automation::ModeOwner> {
        use automation::ModeOwner;
        use parameters::Holder;
        let item_track = |item: u64| self.items.get(item::ItemId(item)).map(|item| ModeOwner::Track(item.track));
        match address.holder {
            Holder::Track(_) | Holder::Master => automation::mode_owner_of(address),
            Holder::Send(send) => self.routing.send(routing::SendId(send)).map(|send| ModeOwner::Track(send.from)),
            Holder::Item(item) | Holder::Take { item, .. } => item_track(item),
            Holder::Slot(block) => {
                let (owner, _, _) = self.effects.block(block)?;
                match owner {
                    effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => Some(ModeOwner::Track(track)),
                    effect_chains::Owner::Master => Some(ModeOwner::Master),
                    effect_chains::Owner::Item(item) => item_track(item.0),
                    effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering => None,
                }
            }
            Holder::Project | Holder::Lighting | Holder::Video => None,
        }
    }

    /// Whether `envelope` plays: it has points, isn't bypassed, and its
    /// track's mode isn't off. What the engine plays and the graph places
    /// nodes for.
    pub fn plays(&self, envelope: &Envelope) -> bool {
        let has_curve = !envelope.points.is_empty() || self.automation_items.on(envelope.id).any(|item| !item.muted);
        has_curve && !envelope.bypassed && self.mode_for(&envelope.target) != automation::Mode::Off
    }

    /// Whether `track` has a pre-FX volume or pan envelope that plays, or
    /// follows a VCA before its effects: it then has a node of its own
    /// before its effects.
    pub fn pre_fx_automated(&self, track: TrackId) -> bool {
        let follows_before_effects = || self.groups.vca(&self.mixer, track).pre_fx && !self.groups.vca_leads(track).is_empty();
        [parameters::strip::VOLUME_PRE_FX, parameters::strip::PAN_PRE_FX]
            .iter()
            .any(|name| {
                self.automation
                    .on(&parameters::Address::new(parameters::Holder::Track(track.0), *name))
                    .is_some_and(|envelope| self.plays(envelope))
            })
            || follows_before_effects()
    }

    /// The mode the envelope on `address` plays by (trim-read where no
    /// track owns it).
    pub fn mode_for(&self, address: &parameters::Address) -> automation::Mode {
        use automation::Mode;
        let mode = self
            .mode_owner(address)
            .map_or(Mode::TrimRead, |owner| self.automation.mode_of(owner));
        match mode {
            Mode::Touch | Mode::Latch | Mode::LatchPreview | Mode::Write if self.volume_locked(address) => Mode::Read,
            _ => mode,
        }
    }

    /// Why a hand on the control at `address` isn't written as the song
    /// plays, whatever its track's mode; `None` where it is, in a mode that
    /// writes. What the engine's writer takes, so what a menu may offer to
    /// automate: a strip's and a send's volume and pan, a hosted plug-in's
    /// parameters, and the knobs of our own effects. `parameter` is what one
    /// of ours says of itself (its processor's list): one that isn't known
    /// isn't written.
    pub fn unwritten(&self, address: &parameters::Address, parameter: Option<&parameters::Parameter>) -> Option<Unwritten> {
        use parameters::{Holder, ParameterId, Steps, Unit, strip};
        // Played by notes, not mixed with.
        const INSTRUMENTS: [&str; 4] = ["drum-trigger", "synth", "sampler", "layers"];
        let set_only = |written: bool| (!written).then_some(Unwritten::SetOnly);
        if self.volume_locked(address) {
            return Some(Unwritten::Locked);
        }
        if self.mode_owner(address).is_none() {
            return Some(Unwritten::SetOnly);
        }
        let Holder::Slot(block) = address.holder else {
            let is = |name: &str| address.parameter == ParameterId::from(name);
            let fader = matches!(address.holder, Holder::Track(_) | Holder::Master | Holder::Send(_));
            return set_only(fader && (is(strip::VOLUME) || is(strip::PAN)));
        };
        // Only a track's and the master's effects are run with their envelopes.
        let Some((owner @ (effect_chains::Owner::Track(_) | effect_chains::Owner::Master), _, on)) = self.effects.block(block) else {
            return Some(Unwritten::SetOnly);
        };
        if self.effects.chain(owner).is_some_and(|chain| effect_chains::plain(chain).is_none()) {
            return Some(Unwritten::InChain);
        }
        let bypass = address.parameter == ParameterId::Number(automation::SLOT_BYPASS);
        // A switch changes what is built, and a lookahead the song's
        // latency: neither is ridden.
        let knob = |has: &parameters::Parameter| {
            has.automatable
                && has.steps == Steps::Continuous
                && !matches!(has.unit, Unit::Choice(_) | Unit::Toggle)
                && !matches!(&has.id, ParameterId::Name(name) if name.contains("lookahead"))
        };
        set_only(match &on.kind {
            signal::BlockKind::Plugin(_) => !bypass && parameter.is_none_or(|has| has.automatable),
            signal::BlockKind::Signal(name) => !INSTRUMENTS.contains(&name.as_str()) && parameter.is_some_and(knob),
        })
    }

    /// Whether `address` is a level a locked fader keeps: its volume, or the
    /// trim on top of it.
    fn volume_locked(&self, address: &parameters::Address) -> bool {
        let is_trim = matches!(&address.parameter, parameters::ParameterId::Name(name) if name == parameters::strip::TRIM_VOLUME);
        match address.holder {
            parameters::Holder::Track(id) => {
                let id = TrackId(id);
                self.mixer.strip(id).volume_locked && (*address == automation::Target::Volume(id).into() || is_trim)
            }
            parameters::Holder::Master => {
                self.mixer.master.volume_locked && (*address == automation::Target::MasterVolume.into() || is_trim)
            }
            _ => false,
        }
    }

    /// Whether both lanes an edit works between are `track`'s.
    pub fn has_edit_lanes(&self, track: TrackId, lanes: &editing::EditLanes) -> bool {
        let owner = Owner::Track(track);
        self.compings.has_lane(owner, lanes.source) && self.compings.has_lane(owner, lanes.edit)
    }
}

/// Why a hand on a control isn't written as the song plays
/// ([`ProjectState::unwritten`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unwritten {
    /// A volume lock also prevents creating a lane.
    Locked,
    /// Moving it only sets it: a width, a trim, a mute, an effect's switch,
    /// and similar controls. Their curves can be drawn by hand.
    SetOnly,
    /// Its effect is in a chain that plays as one, with layers, macros or a
    /// group: no curve moves a parameter in there.
    InChain,
}

impl ProjectState {
    /// Where the song ends, in seconds: `render::song_end`, the latest of
    /// where its last item heard ends ([`items_end`](Self::items_end): muted
    /// ones too, not a take left on a lane that doesn't play), its last
    /// marker and its last region's end, or an `=END` marker; 0 with none of
    /// them. A
    /// whole-song render runs from 0 to here. (The old engine counted
    /// items only, `engine-listen/src/mix_measure.rs:954` at `6985ad98f`,
    /// so a song of markers alone rendered nothing.)
    pub fn end(&self) -> f64 {
        render::song_end(self.items_end(), &self.marks)
    }

    /// How many frames a whole-song render is at `rate`: [`end`](Self::end)
    /// in frames, rounded to the nearest (`mix_measure.rs:326`).
    pub fn song_frames(&self, rate: u32) -> u64 {
        // `+ 0.5` then truncating rounds a non-negative number to the
        // nearest; `f64::round` isn't in `core`.
        (self.end() * f64::from(rate) + 0.5) as u64
    }
}

/// Taking back and doing again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HistoryAction {
    /// Take back your own last step, leaving everyone else's alone.
    Undo,
    /// Do again the last step you took back.
    Redo,
}

/// A step in the song's shared history: whose copy wrote it, and where in
/// that copy's writing it begins. The same on every copy. As text,
/// `8213-47` (the writer is a 64-bit number, more than JSON's readers keep).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(into = "String", try_from = "String")]
#[schemars(with = "String")]
pub struct StepId {
    pub author: u64,
    pub first: i32,
}

impl From<StepId> for String {
    fn from(step: StepId) -> String {
        alloc::format!("{}-{}", step.author, step.first)
    }
}

/// Text that names no step.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} isn't a step, as `list_steps` names them (8213-47)")]
pub struct NotAStep(pub String);

impl TryFrom<String> for StepId {
    type Error = NotAStep;

    fn try_from(text: String) -> Result<StepId, NotAStep> {
        let read = text
            .split_once('-')
            .and_then(|(author, first)| Some((author.parse().ok()?, first.parse().ok()?)));
        match read {
            Some((author, first)) if first >= 0 => Ok(StepId { author, first }),
            _ => Err(NotAStep(text)),
        }
    }
}

/// One step of the song's shared history, whoever made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SharedStep {
    pub step: StepId,
    /// What it did, in a few words.
    pub label: String,
    /// When, seconds since 1970.
    pub when: i64,
    /// Whether it was made in this window: undo takes it back too.
    pub yours: bool,
}

/// What an undo or a redo left as it is: somebody else had changed it since
/// the step, and what they did stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Skipped {
    /// Whose copy changed it (as [`StepId::author`]).
    pub by: u64,
    /// What, in words: `Kick volume`.
    pub what: Vec<String>,
}

/// What somebody did at the same moment as somebody else, whose work took
/// the place of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Replaced {
    /// Whose copy did (as [`StepId::author`]).
    pub by: u64,
    /// What, in words: `Kick volume`.
    pub what: Vec<String>,
    /// It was taken out here, and stays: they were working on it.
    pub deleted: bool,
}

/// How many steps a page of the shared history holds, unless asked otherwise.
pub const STEPS_PAGE: usize = 50;

/// A page of the shared history, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SharedSteps {
    pub steps: Vec<SharedStep>,
    pub total: usize,
}

/// Taking back one chosen step, whoever made it and whatever came after.
/// Undo ([`HistoryAction`]) is each person's own, and only their last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RevertAction {
    /// Take back one step of the shared history (`read.list_steps`) as a new
    /// step of your own, which undo takes back. What was changed again since
    /// stays: refused with a warning when there is any, unless `keep_later`.
    /// Refused when it would take out something in use by later work.
    RevertStep {
        #[schemars(example = "8213-47")]
        step: StepId,
        /// Go on when some of it was changed again since: that stays as it
        /// is now, and the rest is taken back.
        #[serde(default)]
        keep_later: bool,
    },
}

/// Everything anyone can do to the project. As JSON each is the inner
/// action as it is, `{"action": "set_mute", "id": 2, "muted": true}`: every
/// contract's action names are different, so each reads as exactly one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ProjectAction {
    Track(TrackAction),
    Item(ItemAction),
    Tempo(TempoAction),
    Marker(MarkerAction),
    Routing(RoutingAction),
    Mixer(MixerAction),
    /// A mixer gesture with its groups: the action and what it does to
    /// every track that follows the one it moves (`{"grouped": {...}}`).
    Grouped {
        grouped: MixerAction,
    },
    Group(GroupAction),
    Snapshot(SnapshotAction),
    /// An old slot action, run as the chain change it is.
    Fx(FxAction),
    Effects(EffectsAction),
    EffectsMove(EffectsMove),
    Automation(AutomationAction),
    Lanes(LaneAction),
    Takes(TakesAction),
    Recording(RecordingAction),
    Timebase(TimebaseAction),
    Editing(EditingAction),
    Fixture(FixtureAction),
    Patch(PatchAction),
    Show(ShowAction),
    TrackMarks(TrackMarkAction),
    PointsOfInterest(PointOfInterestAction),
    MixVariants(MixVariantAction),
    /// One group comped as one: its holds, by its folder track.
    CompHolds(CompHoldsAction),
    SongKey(SongKeyAction),
    SongChart(SongChartAction),
    Safety(SafetyAction),
    /// The show's typed palettes and schemes (`palette.*`).
    Palette(PaletteAction),
    /// The show's desk: its columns and entries (`desk.*`).
    Desk(DeskAction),
    Levelers(LevelerAction),
    AutomationItems(AutomationItemAction),
    LiveTracks(LiveTrackAction),
    /// What notes are called (`note_map.*`).
    NoteMap(NoteMapAction),
    /// The lighting check's declared findings (`lighting_declared.*`).
    Declared(DeclaredAction),
    /// The seek pre-roll (`seek_preroll.*`).
    SeekPreroll(crate::SeekPrerollAction),
    /// What MIDI sends where playing starts in the middle (`midi_chase.*`).
    MidiChase(midi_item::ChaseAction),
    /// The track template the song goes by (`song_tracks.*`).
    SongTracks(SongTracksAction),
    /// Comments on the mix (`comments.*`).
    Comments(CommentAction),
    /// What scripts keep with the song (`script_state.*`).
    ScriptState(ScriptStateAction),
    /// The grid clips are launched from (`clip_grid.*`).
    ClipGrid(ClipGridAction),
    History(HistoryAction),
    /// One chosen step taken back (`revert.*`).
    Revert(RevertAction),
}

/// The grouped mixer gesture as a front end names it, `grouped.gang`:
/// `{"action": "gang", "grouped": {"action": "set_volume", …}}`. The same
/// as [`ProjectAction::Grouped`]: the gesture and what it does to every
/// track that follows the one it moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Gesture {
    /// Do a mixer action to a track and to every track its groups have follow it, as moving its
    /// control does.
    Gang {
        /// A mixer action (`mixer.*`), as the mixer reads it.
        #[schemars(schema_with = "a_mixer_action")]
        grouped: MixerAction,
    },
}

/// `grouped`'s schema: an object the mixer reads, named by its own
/// contract (`mixer.*`), not by this one.
fn a_mixer_action(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "description": "a mixer action, as the mixer reads it: {\"action\": \"set_volume\", …}",
        "required": ["action"]
    })
}

impl From<Gesture> for ProjectAction {
    fn from(gesture: Gesture) -> ProjectAction {
        match gesture {
            Gesture::Gang { grouped } => ProjectAction::Grouped { grouped },
        }
    }
}

macro_rules! from_actions {
    ($($variant:ident($action:ty)),*) => {$(
        impl From<$action> for ProjectAction {
            fn from(action: $action) -> ProjectAction {
                ProjectAction::$variant(action)
            }
        }
    )*};
}
from_actions!(
    Track(TrackAction),
    Item(ItemAction),
    Tempo(TempoAction),
    Marker(MarkerAction),
    Routing(RoutingAction),
    Mixer(MixerAction),
    Group(GroupAction),
    Snapshot(SnapshotAction),
    Fx(FxAction),
    Effects(EffectsAction),
    EffectsMove(EffectsMove),
    Automation(AutomationAction),
    Lanes(LaneAction),
    Takes(TakesAction),
    Recording(RecordingAction),
    Timebase(TimebaseAction),
    Editing(EditingAction),
    Fixture(FixtureAction),
    Patch(PatchAction),
    Show(ShowAction),
    TrackMarks(TrackMarkAction),
    PointsOfInterest(PointOfInterestAction),
    MixVariants(MixVariantAction),
    CompHolds(CompHoldsAction),
    SongKey(SongKeyAction),
    SongChart(SongChartAction),
    Safety(SafetyAction),
    Palette(PaletteAction),
    Desk(DeskAction),
    Levelers(LevelerAction),
    AutomationItems(AutomationItemAction),
    LiveTracks(LiveTrackAction),
    NoteMap(NoteMapAction),
    Declared(DeclaredAction),
    SeekPreroll(crate::SeekPrerollAction),
    MidiChase(midi_item::ChaseAction),
    SongTracks(SongTracksAction),
    Comments(CommentAction),
    ScriptState(ScriptStateAction),
    ClipGrid(ClipGridAction),
    Revert(RevertAction)
);

/// What a group comped as one holds, changed: the action's own fields
/// and its group, named by its folder track: `{"action": "keep_comp_stretch",
/// "group": 3, "start": 1, "end": 2, "take": "2"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompHoldsAction {
    pub group: TrackId,
    #[serde(flatten)]
    pub action: CompHoldAction,
}

/// The track a track-marks action is on.
fn track_marks_track(action: &TrackMarkAction) -> TrackId {
    match action {
        TrackMarkAction::AddTrackMarker { track, .. }
        | TrackMarkAction::SetTrackMarkers { track, .. }
        | TrackMarkAction::AddTrackRegion { track, .. }
        | TrackMarkAction::SetTrackRegionBounds { track, .. }
        | TrackMarkAction::SetTrackRegionKind { track, .. }
        | TrackMarkAction::SetTrackRegionNote { track, .. }
        | TrackMarkAction::SetTrackRegionOrigin { track, .. }
        | TrackMarkAction::RemoveTrackMarks { track, .. } => *track,
    }
}

impl From<Change> for ProjectAction {
    fn from(change: Change) -> ProjectAction {
        match change {
            Change::Mixer(action) => action.into(),
            Change::Routing(action) => action.into(),
            Change::Effects(action) => action.into(),
        }
    }
}

/// How an action relates to undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undo {
    /// Changes the document: one undo step, with this name.
    Step(&'static str),
    /// Moves through the history itself.
    History,
    /// Changes only what's heard for now, or is an agent's own words
    /// ([`comment`]): no step, and redo stays. In a batch or a group with
    /// steps it's part of theirs.
    Unstepped,
}

/// Why a project action was refused: its own contract's reason, or the
/// project's. (Several contracts share a word, `no_such_track`; as JSON an
/// error reads back as the first that has it.)
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectError {
    #[error(transparent)]
    Track(#[from] TrackError),
    #[error(transparent)]
    Item(#[from] ItemError),
    #[error(transparent)]
    Tempo(#[from] TempoError),
    #[error(transparent)]
    Marker(#[from] MarkerError),
    #[error(transparent)]
    Routing(#[from] RoutingError),
    #[error(transparent)]
    Mixer(#[from] MixerError),
    #[error(transparent)]
    Group(#[from] GroupError),
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    Effects(#[from] EffectsError),
    #[error(transparent)]
    Automation(#[from] AutomationError),
    #[error(transparent)]
    Comping(#[from] comping::CompingError),
    #[error(transparent)]
    Recording(#[from] RecordingError),
    #[error(transparent)]
    Timebase(#[from] TimebaseError),
    #[error(transparent)]
    Editing(#[from] EditingError),
    #[error(transparent)]
    Fixture(#[from] FixtureError),
    #[error(transparent)]
    Patch(#[from] PatchError),
    #[error(transparent)]
    Show(#[from] ShowError),
    #[error(transparent)]
    TrackMarks(#[from] TrackMarkError),
    #[error(transparent)]
    PointsOfInterest(#[from] PointOfInterestError),
    #[error(transparent)]
    MixVariants(#[from] MixVariantError),
    #[error(transparent)]
    CompHolds(#[from] CompHoldError),
    #[error(transparent)]
    SongKey(#[from] SongKeyError),
    #[error(transparent)]
    SongChart(#[from] SongChartError),
    #[error(transparent)]
    Safety(#[from] SafetyError),
    #[error(transparent)]
    Declared(#[from] DeclaredError),
    #[error(transparent)]
    SeekPreroll(#[from] crate::SeekPrerollError),
    #[error(transparent)]
    SongTracks(#[from] SongTracksError),
    #[error(transparent)]
    Comments(#[from] CommentError),
    #[error(transparent)]
    ScriptState(#[from] ScriptStateError),
    #[error(transparent)]
    ClipGrid(#[from] ClipGridError),
    #[error(transparent)]
    Palette(#[from] PaletteError),
    #[error(transparent)]
    Desk(#[from] PlaybackError),
    #[error(transparent)]
    Levelers(#[from] LevelerError),
    #[error(transparent)]
    AutomationItems(#[from] AutomationItemError),
    #[error(transparent)]
    NoteMap(#[from] NoteMapError),
    #[error(transparent)]
    Project(#[from] ProjectRefusal),
}

/// A refusal that's the project's own, not one contract's.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ProjectRefusal {
    /// The session is paired with a venue (`show.venue`): the rig, its
    /// focus points and its safety fixtures are the venue's, never the
    /// session's (features/lighting/WIRING.md). Edit the venue.
    #[error("the session is paired with the venue {venue}: {what} is the venue's ({how})")]
    Paired { venue: String, what: String, how: String },
    #[error("there's no track {} to put an item on", track.0)]
    NoTrackForItem { track: TrackId },
    #[error("there's nothing for an envelope on {target:?} to move")]
    NoSuchTarget { target: parameters::Address },
    #[error("its track's automation is off: switch it on to give a section a value of its own")]
    AutomationOff,
    #[error("there's no track {} to have an automation mode", track.0)]
    NoTrackForMode { track: TrackId },
    #[error("there's no {owner:?} to have lanes")]
    NoSuchOwner { owner: Owner },
    #[error("{owner:?} has no lane {}", lane.0)]
    NoSuchLane { owner: Owner, lane: comping::LaneId },
    #[error("items sit on lane {}: move or remove them first", lane.0)]
    LaneInUse { lane: comping::LaneId },
    #[error("item {} has no takes to explode", item.0)]
    NoTakes { item: item::ItemId },
    #[error("exploding needs {expected} new item ids, not {got}")]
    WrongIdCount { expected: u32, got: u32 },
    #[error("only two or more items exactly over each other on different lanes of one track implode")]
    CantImplode,
    #[error("there's nothing of yours to undo")]
    NothingToUndo,
    #[error("someone else added an item to track {}. Removing the track would remove their work", track.0)]
    TrackInUse { track: track::TrackId, by: u64 },
    #[error("there's nothing to redo")]
    NothingToRedo,
    #[error("the song's history has no step {}", String::from(*step))]
    NoSuchStep { step: StepId },
    #[error("some of what that step changed was changed again since. Revert with keep_later to leave that and take back the rest")]
    ChangedSince { by: u64 },
    #[error("somebody else has changed everything that step changed since. Theirs stays")]
    Overwritten { by: u64 },
    #[error("later work uses what that step made. Reverting it would remove that work")]
    StepInUse { by: u64 },
    #[error("nothing of that step is left to revert")]
    NothingToRevert,
    #[error("a revert is a step of its own: run it without other actions")]
    RevertAlone,
    #[error("the project file couldn't be read: {why}")]
    Unreadable { why: String },
    #[error("a newer version of the app has changed how this song is kept (format {needs}). Update to change it. It plays as it is")]
    SchemaTooNew { needs: i64 },
}

/// The project, as everything outside the document sees it: the engine's
/// front ends, an importer, a test. Whoever holds the document implements
/// it (`project-document`); a test hands over the generated `FakeProject`.
#[architect::service(fake)]
pub trait Project {
    /// Associate window steps with the same person and device on a later
    /// opening. Independent of the peer used to exchange changes.
    #[traced(skip)]
    fn remember_as(&self, owner: u64);

    /// Run an action: one step. `Err` is why it was refused, and nothing changed.
    #[traced(name = "action", record(action))]
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError>;

    /// Run several actions as one step: all of them or none, one undo.
    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError>;

    /// The project as it is now.
    #[traced(skip)]
    fn state(&self) -> ProjectState;

    /// The project as last read, never waiting for a read (a window's frame
    /// can't wait 15 ms for 25,000 items): a copy that reads what arrives
    /// from elsewhere on a thread of its own answers what that thread read
    /// last, a moment behind; any other copy reads now.
    #[traced(skip)]
    fn latest(&self) -> Latest;

    /// The song's shared steps, everyone's, newest first: what
    /// [`RevertAction::RevertStep`] can name.
    #[traced(skip)]
    fn steps(&self, offset: usize, limit: usize) -> SharedSteps;

    /// What the last undo or redo made here left alone, if anything.
    #[traced(skip)]
    fn skipped(&self) -> Option<Skipped>;

    /// What of this copy's work somebody else's took the place of since this
    /// was last asked, oldest first.
    #[traced(skip)]
    fn take_replaced(&self) -> Vec<Replaced>;

    /// The last independent local step for display only. Never a read for
    /// another edit, a save, a sync version or a history operation.
    #[traced(skip)]
    fn step_view(&self) -> Option<StepView>;

    /// Optionally do the validation of one likely batch ahead of time.
    /// No change, publication or undo entry. Only the same actions on the
    /// same copy at the same version may reuse the result.
    #[traced(skip)]
    fn prepare_batch(&self, actions: Vec<ProjectAction>) -> Option<ProjectState>;

    /// From now until [`end_group`](Project::end_group), this copy's steps
    /// undo and redo as one: a script's run, an agent's batch of calls. A
    /// group begun while one is open joins it. Undo is per copy (each
    /// person's own), so a window groups on its own copy.
    fn begin_group(&self);

    /// Like begin_group, with the title to carry to other copies.
    fn begin_named_group(&self, name: &str);

    /// The steps since [`begin_group`](Project::begin_group) are one undo.
    fn end_group(&self);
}

/// A window may display either side while the document writer catches up.
/// Shared handles also identify the step across successive reversals.
#[derive(Clone, Debug)]
pub struct StepView {
    pub before: alloc::sync::Arc<ProjectState>,
    pub after: alloc::sync::Arc<ProjectState>,
    pub undone: bool,
    pub writing: bool,
}

/// The project as last read ([`Project::latest`]), and whether that is the
/// project as it is now. When not, the read is under way: ask again.
#[derive(Debug, Clone, PartialEq)]
pub struct Latest {
    pub project: ProjectState,
    pub current: bool,
}

impl Latest {
    /// `project`, read now.
    #[must_use]
    pub fn now(project: ProjectState) -> Latest {
        Latest { project, current: true }
    }
}

/// The JSON Schema of [`ProjectAction`]: every action of every part, and undo and redo.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ProjectAction)
}

#[cfg(test)]
mod tests;

/// Whether an owner of effects is there: a track's or its input's chain
/// while the track is, an item's while the item is, the master's and the
/// monitoring chain always.
fn owner_is_there(owner: effect_chains::Owner, tracks: &Tracks, items: &Items) -> bool {
    match owner {
        effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => tracks.get(track).is_some(),
        effect_chains::Owner::Item(item) => items.get(item).is_some(),
        effect_chains::Owner::Master | effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering => true,
    }
}

/// An effects action's undo step name.
fn effects_undo_name(action: &signal::ChainAction) -> &'static str {
    use signal::ChainAction as C;
    match action {
        C::AddBlock { .. } => "Add effect",
        C::RemoveBlock { .. } => "Remove effect",
        C::MoveBlock { .. } => "Move effect",
        C::ReplaceBlock { .. } => "Replace effect",
        C::RenameBlock { .. } => "Rename effect",
        C::BypassBlock { .. } => "Bypass effect",
        C::SetBlockUnloaded { .. } => "Effect offline",
        C::SetBlockWet { .. } => "Effect wet",
        C::SetModulation { .. } | C::RemoveModulation { .. } => "Modulation",
        C::SetBlockFace { .. } => "Effect view",
        C::SetBlockParameter { .. } | C::ResetBlockParameter { .. } => "Effect parameter",
        C::SetBlockText { .. } => "Name in effect",
        C::SetBlockState { .. } => "Effect state",
        C::BypassChain { .. } => "Bypass effects",
        C::ReplaceChain { .. } => "Replace effects",
        C::SetMacro { .. } => "Turn macro",
        C::AddMacro { .. } | C::RemoveMacro { .. } | C::RenameMacro { .. } => "Macros",
        C::AssignMacro { .. } | C::UnassignMacro { .. } | C::PutMacro { .. } | C::MoveMacro { .. } | C::SetMacroSet { .. } => "Macros",
        _ => "Edit effects",
    }
}
