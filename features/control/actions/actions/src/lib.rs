//! The one place every front end goes through: every action of every
//! contract under one type, with a stable name, a schema, and what it does.
//!
//! - [`Action`]: an action of any contract. As JSON it's the contract's own
//!   action with its contract's name in front, `{"action":
//!   "mixer.set_volume", "id": 2, "gain": 0.5}`; the bare `set_volume` is
//!   read too, because every action's own name is used by one contract
//!   only (tested). Written back, the contract travels beside it:
//!   `{"contract": "mixer", "action": "set_volume", …}`.
//! - [`CATALOG`]: every action there is, each with its stable name
//!   ([`ActionName`], `mixer.set_volume`), whether it reads, changes or
//!   destroys ([`Effect`]), and its contract's JSON Schema. The command
//!   line's list, MCP's tools and the coverage table are all this list.
//! - [`Request`]: an action and who it's by ([`session::Author`]): the
//!   identity the document keys undo on. A request that names nobody is
//!   [`session::Author::LOCAL`]'s.
//! - [`preview`]: what some actions would do, asked without doing it.
//! - [`claims`]: what an edit asks of who else is working in the song.
//! - [`is_action`]: whether a name is an action, which key bindings and
//!   control surfaces ask before they hold one.
//! - [`Refusal`]: why any action was refused, as its own contract's error,
//!   with the contract's name beside it, so an error read back is the
//!   right contract's even where two contracts share a word
//!   (`no_such_track`). [`Refusal::reason`]: what a caller can do about
//!   it, from one table of every error there is ([`Class`], [`Retry`], what
//!   to read).
//!
//! **The two faults this fixes.** The engine read an action as the first
//! contract's enum that took it (`#[serde(untagged)]`), so a name nobody
//! has came back as serde's "data did not match any variant"; here it's
//! [`ActionError::UnknownAction`], naming it. And an error was written with
//! no contract and read back as the first contract with that word; here
//! [`Refusal`] carries its contract.
//!
//! **It is an API.** Programs outside Studio call these names, so what may
//! change under one has a rule ([`API_VERSION`] and its module): a renamed
//! action keeps its old name ([`ALIASES`]), one going away says so
//! ([`DEPRECATED`]), and a test compares the table with the one published.
//!
//! **Adding an action** to any contract doesn't compile until its line is
//! in the table at the bottom of this file: its name and its effect. That
//! is the list old Studio kept by hand in each crate's `register` (and
//! missed ids with); here the compiler keeps it whole.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    borrow::ToOwned,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use action_call::{Call, CallError, Value};
use project::lanes;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use session::{Author, Permission};

mod api;
pub mod claims;
mod class;
pub mod preview;
mod refusals;

pub use api::{ALIASES, API_VERSION, ARRIVED, Alias, ApiVersion, DEPRECATED, Deprecated, alias_in};
pub use refusals::{Class, Reason, Retry};

/// Reading what the engine holds: the actions that change nothing.
pub mod read {
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};

    /// Everything a front end can read. As JSON `{"action": "get_project"}`.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "action", rename_all = "snake_case")]
    pub enum ReadAction {
        /// The whole project, as its description: every track with its
        /// strip, every item, the tempo map, marks, sends, effects and
        /// envelopes (`project::ProjectState`).
        GetProject,
        /// The song's tracks, a line each (`project::TrackLine`): id, name,
        /// folder, how many items and from where to where. Read this first:
        /// `get_project` is the whole song, millions of characters once its
        /// drums are cut.
        GetTracks,
        /// The items heard from `from` to `to` (seconds) on `tracks`
        /// (every one when none are named), the earliest first, at most
        /// `limit` (100 when none), and how many there are
        /// (`project::ItemsBetween`). `every_lane`: the silent lanes' too,
        /// such as the recording kept under an edit.
        GetItems {
            #[serde(default)]
            tracks: alloc::vec::Vec<track::TrackId>,
            #[serde(default)]
            from: Option<f64>,
            #[serde(default)]
            to: Option<f64>,
            #[serde(default)]
            limit: Option<u32>,
            #[serde(default)]
            every_lane: bool,
        },
        /// A MIDI item's score as it's written, a MusicXML document any
        /// notation program opens (`{"name": "…", "musicxml": "…"}`): its
        /// voices, spelling, marks and written lengths, for the instrument
        /// its track is named for.
        GetScore { item: item::ItemId },
        /// Everyone's steps in the song's shared history, newest first
        /// (`project::SharedSteps`), at most `limit` (50 when none). `revert.revert_step`
        /// takes one back by its `step`.
        ListSteps {
            #[serde(default)]
            offset: usize,
            #[serde(default)]
            limit: Option<usize>,
        },
        /// The transport: playing or not, where, the tempo, the loop, the
        /// metronome (`transport::TransportState`).
        GetTransport,
        /// Who is here and what each is doing (`session::Session`).
        GetSession,
        /// The session or song opening now, or the last one opened: its
        /// stages, the thing in hand, counts, bytes, problems and how far
        /// along (`loading::Progress`), or null before anything opened.
        GetLoad,
        /// The rigs the engine runs (a track's Signal fx holding patches): each
        /// one's track, its patches by id and which plays now, as the audio
        /// side has it (a patch change that has fired is the playing one).
        GetRigs,
        /// Every action there is, with its name, effect and schema.
        ListActions,
        /// The organization's rooms (`room::Rooms`), from the rooms store.
        GetRooms,
        /// The song's chart, summed up (`song_chart::ChartSummary`).
        GetChart,
        /// The chart's bar at `at` seconds, or where the transport is (`song_chart::ChartPlace`).
        GetChartAt {
            #[serde(default)]
            at: Option<f64>,
        },
        /// The engine's latest load, by track (`performance_meter::PerformanceMeter`).
        GetPerformance {
            #[serde(default)]
            sort: performance_meter::TrackSort,
            #[serde(default)]
            limit: Option<u32>,
        },
        /// The audio device's health (`performance_meter::AudioHealth`), if it has a reading.
        GetAudioHealth,
        /// The span a view is asked to frame, and the tracks named
        /// (`timeline::arrangement::resolve_span`).
        ResolveSpan {
            ask: timeline::SpanAsk,
            #[serde(default)]
            tracks: alloc::vec::Vec<alloc::string::String>,
        },
        /// Every setlist, event, person and team (`setlist::Setlists`), from
        /// the setlist store.
        GetSetlists,
        /// A view of an event: its show order, tech sheet, teams, or one
        /// person's schedule, as data and as printable text
        /// (`{"report": event_report::Report, "text": "…"}`).
        GetEventReport {
            event: setlist::EventId,
            report: setlist::EventReport,
        },
        /// What changed in a setlist from revision `from` (the last
        /// published when none) to revision `to` (as it is now when none),
        /// as data and as printable text
        /// (`{"changes": event_report::Changes, "text": "…"}`).
        GetSetlistChanges {
            setlist: setlist::SetlistId,
            #[serde(default)]
            from: Option<u32>,
            #[serde(default)]
            to: Option<u32>,
        },
        /// One setlist with each entry's song here or not (`setlist::Resolved`):
        /// by its id or its name; with none given the one that's open, or the
        /// only one there is.
        GetSetlist {
            #[serde(default)]
            setlist: Option<setlist::SetlistId>,
        },
        /// The song library (`song::Library`), or the songs whose title or
        /// artist has `query` in it.
        GetLibrary {
            #[serde(default)]
            query: Option<alloc::string::String>,
        },
        /// The song and setlist files that couldn't be read, and why
        /// (`setlist::FileProblem`s).
        GetSetlistProblems,
        /// The setlist being played: the current song and the order
        /// (`Option<setlist::Performance>`). `get_performance` is the
        /// engine's load.
        GetSetPerformance,
        /// How ready each song of the set is to be gone to, why one isn't,
        /// and the memory they may take (`set_playback::SetPrepared`).
        GetSetPrepared,
        /// The show log from line `from_line` on (`show_log::ShowLog`): the
        /// one being written, or the last.
        GetShowLog {
            #[serde(default)]
            from_line: u32,
        },
        /// What the show came to, song by song (`show_log::report::ShowReport`).
        GetShowReport,
        /// Whether show mode is on, and what the last check found
        /// (`show_mode::ShowModeNow`).
        GetShowMode,
        /// What recording the whole show takes, the one going on, and how
        /// long the disk lasts (`show_recording::ShowRecordingNow`).
        GetShowRecording,
        /// Whether this computer stands by for another, how that one is
        /// heard, and whether it has the same songs (`standby::Standby`).
        GetStandby,
        /// What's called on every screen, and the bars left until it happens
        /// (`call::CallNow`).
        GetCall,
        /// What plays from the clip grid now, and what waits for its beat
        /// (`clip_grid::ClipsNow`). The grid itself is the project's.
        GetClips,
        /// The click each player hears, by the outputs only they hear, and
        /// how finely it goes (`[player_click::PlayersClick]`).
        GetPlayersClicks,
        /// Everything the song open names and doesn't hold, and where each
        /// is: its recordings, plug-ins, instruments and models
        /// (`Vec<package::Found>`).
        GetNeeds,
        /// The song the set follows now (`Option<setlist::Followed>`).
        GetFollowedSong,
        /// Following an outside clock now (`transport_link::Following`):
        /// locked, riding a dropout or lost; where it says; the song note
        /// held; the song and place that is.
        GetFollowing,
        /// Who one is: signed in or out, the organisations
        /// (`account::AccountState`), from the app's accounts.
        GetAccount,
    }
}

/// What an action does to what it touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Changes nothing.
    Reads,
    /// Changes something; a document change is one undo step.
    Changes,
    /// Takes away what was recorded or written (an item, a track with
    /// its items). Undo still brings it back; a front end asks first.
    Destroys,
}

/// An action's stable name: its contract's and its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionName {
    pub contract: &'static str,
    pub action: &'static str,
}

impl fmt::Display for ActionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.contract, self.action)
    }
}

/// One action there is.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub name: ActionName,
    pub effect: Effect,
    /// The JSON Schema of every action of its contract; this one is the
    /// variant whose `action` is `name.action`.
    pub schema: fn() -> schemars::Schema,
    /// The session permission it needs, if any ([`Action::needs`]).
    pub needs: Option<Permission>,
}

fn schema_of<T: JsonSchema>() -> schemars::Schema {
    schemars::schema_for!(T)
}

/// Why something isn't an action that can run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ActionError {
    #[error("an action is an object, like {{\"action\": \"play\"}}")]
    NotAnObject,
    #[error("an action needs its name, in \"action\"")]
    NoName,
    #[error("there's no action called {name}")]
    UnknownAction { name: String },
    #[error("{name} is the name of more than one action: say which, as {}", candidates.join(" or "))]
    Ambiguous { name: String, candidates: Vec<String> },
    #[error("{name}: {why}")]
    BadArguments { name: String, why: String },
    #[error("this engine doesn't run {name}")]
    NotServed { name: String },
    /// An action of a feature (a part of the engine's) this app doesn't
    /// have: Ignition has no chart, Session no stage.
    #[error("{name} is {part}'s, and this app doesn't have {part}")]
    NotInThisApp { name: String, part: String },
    /// It needs the song's files, or this machine's inputs, and the song is
    /// open on another machine.
    #[error("the song is on another computer, and {name} can't be done from here yet: do it there")]
    SongElsewhere { name: String },
    /// One window's own (its view, its docks, its screensets): run in that
    /// window, and never sent to anyone, the engine included.
    #[error("{name} is a window's own: run it in the window (it never leaves it)")]
    WindowsOwn { name: String },
    /// An agent's: its pass isn't for it, or it would take back somebody
    /// else's step.
    #[error("{name}: {why}")]
    NotForThisAgent { name: String, why: String },
    /// Show mode is on (`show_mode::Mode::lets`).
    #[error("the show is on, and {name} waits until {until}")]
    Locked { name: String, until: String },
    /// Somebody listens (`show_mode::Listening`): what an agent would change
    /// isn't ([`Entry::leaves_the_sound`]), and a listen that waited its minute isn't either.
    #[error(
        "somebody is listening, and {name} waits until the owner switches that off in the app (the status list, F8, or More on a phone): \
         no agent can. Reading is fine; \
         listen.start_render and listen.start_bounce wait in the queue by themselves"
    )]
    SomebodyListens { name: String },
}

impl From<CallError> for ActionError {
    fn from(why: CallError) -> ActionError {
        match why {
            CallError::NotAnObject => ActionError::NotAnObject,
            CallError::NoName => ActionError::NoName,
        }
    }
}

/// The keymap's commands' contract: named whole only ([`resolve`]).
const COMMANDS: &str = "command";

/// The original bare compare belongs to the editing read.
fn qualified_only(name: ActionName) -> bool {
    name.contract == COMMANDS || (name.contract == "listen" && name.action == "compare")
}

/// The entry `name` names in `catalog`: `contract.action`, or a bare
/// action that only one contract has. The keymap's commands answer only
/// to their whole name (`command.play`): a bare `play` is the transport's.
/// A name nothing has now is looked for among the old ones ([`ALIASES`]).
///
/// A macro's own name (`macro.tighten-the-kit`) is `macros.run_macro`'s.
pub(crate) fn resolve<'a>(catalog: &'a [Entry], name: &str) -> Result<&'a Entry, ActionError> {
    let name = if macros::called(name).is_some() { "macros.run_macro" } else { name };
    let parsed = action_call::Name::parse(name);
    let mut found = catalog.iter().filter(|entry| {
        entry.name.action == parsed.action
            && match parsed.contract {
                Some(contract) => contract == entry.name.contract,
                None => !qualified_only(entry.name),
            }
    });
    match (found.next(), found.next()) {
        (Some(entry), None) => Ok(entry),
        (None, _) => match alias_in(ALIASES, name).filter(|alias| alias.new != name) {
            Some(alias) => resolve(catalog, alias.new),
            None => Err(ActionError::UnknownAction { name: name.to_owned() }),
        },
        (Some(first), Some(second)) => Err(ActionError::Ambiguous {
            name: name.to_owned(),
            candidates: [first, second]
                .into_iter()
                .chain(found)
                .map(|entry| entry.name.to_string())
                .collect(),
        }),
    }
}

/// Whether `name` is an action: `contract.action`, or a bare action one
/// contract has. What key bindings and control surfaces ask before they
/// bind a name (`key_bindings::KeyBindings::apply`).
pub fn is_action(name: &str) -> bool {
    entry_named(name).is_some()
}

/// The catalog's entry for the action `name` names, if it's one's.
pub fn entry_named(name: &str) -> Option<&'static Entry> {
    resolve(CATALOG, name).ok()
}

impl Action {
    /// The action a call names, checked: an unknown name, an ambiguous
    /// one, or arguments its contract won't take are refused, naming it.
    pub fn from_call(call: Call) -> Result<Action, ActionError> {
        let entry = resolve(CATALOG, &call.name)?;
        let mut args = match macros::called(&call.name) {
            // What it's given are the macro's parameters.
            Some(of) => [
                ("name".to_owned(), Value::Text(of.to_owned())),
                ("with".to_owned(), Value::Map(call.args)),
            ]
            .into(),
            None => call.args,
        };
        args.insert(action_call::ACTION.to_owned(), Value::Text(entry.name.action.to_owned()));
        parse(entry.name.contract, Value::Map(args)).map_err(|why| ActionError::BadArguments {
            name: entry.name.to_string(),
            why: why.0,
        })
    }

    /// The action in a value as a front end sends it.
    pub fn from_value(value: Value) -> Result<Action, ActionError> {
        Action::from_call(Call::from_value(value)?)
    }

    /// What it does.
    pub fn effect(&self) -> Effect {
        self.entry().effect
    }

    /// Its catalog entry.
    pub fn entry(&self) -> &'static Entry {
        let name = self.name();
        CATALOG
            .iter()
            .find(|entry| entry.name == name)
            .expect("every action is in the catalog: the table makes both")
    }

    /// The session permission it needs from whoever asks
    /// ([`session::Session::check`]): editing for anything that changes
    /// the document, the transport for what everyone hears, nothing for
    /// what's one's own (presence, one's view, this device's settings).
    pub fn needs(&self) -> Option<Permission> {
        match self {
            // Its take is an edit of the song; launching is only heard.
            Action::ClipLaunch(clip_grid::ClipLaunchAction::RecordClip { .. }) => Some(Permission::Edit),
            _ => self.entry().needs,
        }
    }

    /// The project action this is, for the document; `None` for every
    /// other contract's.
    pub fn project(&self) -> Option<project::ProjectAction> {
        use project::ProjectAction as P;
        Some(match self {
            Action::Track(action) => P::Track(action.clone()),
            Action::Item(action) => P::Item(action.clone()),
            Action::Tempo(action) => P::Tempo(action.clone()),
            Action::Marker(action) => P::Marker(action.clone()),
            Action::Routing(action) => P::Routing(action.clone()),
            Action::Mixer(action) => P::Mixer(action.clone()),
            Action::Automation(action) => P::Automation(action.clone()),
            Action::Comping(action) => P::Lanes(action.clone()),
            Action::Takes(action) => P::Takes(action.clone()),
            Action::Recording(action) => P::Recording(action.clone()),
            Action::Group(action) => P::Group(action.clone()),
            Action::MixSnapshot(action) => P::Snapshot(action.clone()),
            Action::Timebase(action) => P::Timebase(action.clone()),
            Action::Editing(action) => P::Editing(action.clone()),
            Action::Fixture(action) => P::Fixture(action.clone()),
            Action::Patch(action) => P::Patch(action.clone()),
            Action::Show(action) => P::Show(action.clone()),
            Action::Grouped(gesture) => gesture.clone().into(),
            Action::Effects(action) => P::Effects(action.clone()),
            Action::EffectsMove(action) => P::EffectsMove(action.clone()),
            Action::TrackMarks(action) => P::TrackMarks(action.clone()),
            Action::PointsOfInterest(action) => P::PointsOfInterest(action.clone()),
            Action::Comments(action) => P::Comments(action.clone()),
            Action::ScriptState(action) => P::ScriptState(action.clone()),
            Action::ClipGrid(action) => P::ClipGrid(action.clone()),
            Action::MixVariants(action) => P::MixVariants(action.clone()),
            Action::CompHolds(action) => P::CompHolds(action.clone()),
            Action::SongKey(action) => P::SongKey(action.clone()),
            Action::SongChart(action) => P::SongChart(action.clone()),
            Action::LightSafety(action) => P::Safety(action.clone()),
            Action::LightingDeclared(action) => P::Declared(action.clone()),
            Action::SeekPreroll(action) => P::SeekPreroll(*action),
            Action::MidiChase(action) => P::MidiChase(*action),
            Action::SongTracks(action) => P::SongTracks(action.clone()),
            Action::Palette(action) => P::Palette(action.clone()),
            Action::Desk(action) => P::Desk(action.clone()),
            Action::VocalLeveling(action) => P::Levelers(action.clone()),
            Action::AutomationItems(action) => P::AutomationItems(action.clone()),
            Action::LiveTracks(action) => P::LiveTracks(action.clone()),
            Action::NoteMap(action) => P::NoteMap(action.clone()),
            Action::History(action) => P::History(*action),
            Action::Revert(action) => P::Revert(*action),
            Action::Command(_)
            | Action::Transport(_)
            | Action::Timeline(_)
            | Action::MidiSelection(_)
            | Action::AudioItem(_)
            | Action::Tuning(_)
            | Action::Tuner(_)
            | Action::TuningRead(_)
            | Action::MidiItem(_)
            | Action::Chart(_)
            | Action::ChartView(_)
            | Action::StageCamera(_)
            | Action::MixerView(_)
            | Action::VideoItem(_)
            | Action::LightingItem(_)
            | Action::VideoCapture(_)
            | Action::Recorder(_)
            | Action::Watch(_)
            | Action::Preview(_)
            | Action::EffectsRead(_)
            | Action::Analysis(_)
            | Action::ProjectExport(_)
            | Action::Presets(_)
            | Action::SignalLive(_)
            | Action::TransportPreferences(_)
            | Action::Room(_)
            | Action::Listen(_)
            | Action::Streaming(_)
            | Action::MediaFinding(_)
            | Action::PluginQuery(_)
            | Action::EffectSettings(_)
            | Action::Workspace(_)
            | Action::Dock(_)
            | Action::Windows(_)
            | Action::Arrangement(_)
            | Action::AudioEditor(_)
            | Action::AudioEditorView(_)
            | Action::MidiEditor(_)
            | Action::CompAnalysis(_)
            | Action::ProjectHistory(_)
            | Action::ProjectHistoryRead(_)
            | Action::ProjectFile(_)
            | Action::ProjectFileRead(_)
            | Action::Package(_)
            | Action::Jobs(_)
            | Action::RenderAhead(_)
            | Action::AudioOutput(_)
            | Action::DmxOutput(_)
            | Action::DmxOutputRead(_)
            | Action::EffectLibrary(_)
            | Action::LightsRead(_)
            | Action::Playback(_)
            | Action::PlaybackRead(_)
            | Action::LightingItemRead(_)
            | Action::PatchImport(_)
            | Action::ShowImport(_)
            | Action::DeskConvert(_)
            | Action::Hand(_)
            | Action::AutomationWriting(_)
            | Action::Reference(_)
            | Action::Mastering(_)
            | Action::GainStaging(_)
            | Action::MixCheck(_)
            | Action::MixRead(_)
            | Action::Review(_)
            | Action::ReviewRead(_)
            | Action::Edit(_)
            | Action::EditRead(_)
            | Action::Arrange(_)
            | Action::ArrangeRead(_)
            | Action::Session(_)
            | Action::Sync(_)
            | Action::Connection(_)
            | Action::TransportLink(_)
            | Action::KeyBindings(_)
            | Action::Macros(_)
            | Action::ControlSurface(_)
            | Action::MidiDevice(_)
            | Action::MidiAudition(_)
            | Action::PluginHost(_)
            | Action::SetPlayback(_)
            | Action::ShowLog(_)
            | Action::ShowMode(_)
            | Action::ShowRecording(_)
            | Action::Standby(_)
            | Action::Call(_)
            | Action::ClipLaunch(_)
            | Action::PlayerClick(_)
            // Songs, setlists and who one is: files and an account, not the document.
            | Action::Setlist(_)
            | Action::SetlistLighting(_)
            | Action::Library(_)
            | Action::Perform(_)
            | Action::Account(_)
            | Action::Read(_) => return None,
        })
    }
}

impl<'de> Deserialize<'de> for Action {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Action, D::Error> {
        Action::from_value(Value::deserialize(deserializer)?).map_err(|why| serde::de::Error::custom(why.to_string()))
    }
}

/// An action and who it's by.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub by: Author,
    pub action: Action,
}

/// The field a request's author travels in, beside the action's own.
pub const BY: &str = "by";

impl Request {
    /// The request in a value as a front end sends it: the action, and
    /// `by` (`{"person": 2, "device": 20}`) when it names its author.
    pub fn from_value(value: Value) -> Result<Request, ActionError> {
        let mut call = Call::from_value(value)?;
        let by = match call.args.remove(BY) {
            None => Author::LOCAL,
            Some(by) => Author::deserialize(by).map_err(|why| ActionError::BadArguments {
                name: BY.to_owned(),
                why: why.0,
            })?,
        };
        Ok(Request {
            by,
            action: Action::from_call(call)?,
        })
    }
}

/// Several actions as one call and **one undo step**, all or nothing:
/// each is checked against the document the ones before it leave; if any
/// is refused, none is applied and the answer names the step that was
/// (old MCP `batch`, which was one undo step but not all or nothing).
/// As JSON `{"actions": [{"action": "add_track", …}, …], "label": "Drum
/// setup", "if_revision": 41, "by": {…}}`.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub by: Author,
    pub actions: Vec<Action>,
    /// The undo step's name.
    pub label: Option<String>,
    /// The revision the song was read at (`watch.changes_since`'s `next`):
    /// refused when something this changes was changed since.
    pub if_revision: Option<u64>,
}

/// The most actions one batch holds (old Studio's limit).
pub const MAX_BATCH: usize = 64;

/// Why a batch was refused; none of it was applied.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum BatchError {
    #[error("a batch needs at least one action")]
    Empty,
    #[error("a batch holds at most {MAX_BATCH} actions, not {count}")]
    TooMany { count: usize },
    #[error("step {step} ({name}) doesn't change the document: a batch is document edits, one undo step")]
    NotADocumentEdit { step: usize, name: String },
    /// What it would change was changed since `expected`. Changes elsewhere
    /// in the song don't refuse it.
    #[error("{}", stale(*expected, *now, changed))]
    Stale {
        expected: u64,
        now: u64,
        /// What both change, in words.
        #[serde(default)]
        changed: Vec<String>,
    },
    #[error("step {step} isn't an action: {why}")]
    NotAnAction { step: usize, why: ActionError },
    #[error("step {step} was refused: {why}")]
    Refused { step: usize, why: alloc::boxed::Box<Refusal> },
}

fn stale(expected: u64, now: u64, changed: &[String]) -> String {
    if changed.is_empty() {
        return alloc::format!("revision {expected} is too old to compare with the song as it is ({now}): read it again");
    }
    alloc::format!("changed since revision {expected} (now {now}): {}", changed.join(", "))
}

impl Action {
    /// Whether it edits the document (and so can be one step of a batch):
    /// a project action other than undo, redo and a revert, or an item kind's edit.
    #[must_use]
    pub fn is_document_edit(&self) -> bool {
        match self {
            Action::History(_) | Action::Revert(_) => false,
            Action::AudioItem(_)
            | Action::Tuning(_)
            | Action::MidiItem(_)
            | Action::Chart(_)
            | Action::VideoItem(_)
            | Action::LightingItem(_) => true,
            other => other.project().is_some(),
        }
    }
}

impl Batch {
    /// The batch in a value as a front end sends it.
    pub fn from_value(value: Value) -> Result<Batch, BatchError> {
        let not_an_action = |why: ActionError| BatchError::NotAnAction { step: 0, why };
        let Value::Map(mut fields) = value else {
            return Err(not_an_action(ActionError::NotAnObject));
        };
        let by = match fields.remove(BY) {
            None => Author::LOCAL,
            Some(by) => Author::deserialize(by).map_err(|why| {
                not_an_action(ActionError::BadArguments {
                    name: BY.to_owned(),
                    why: why.0,
                })
            })?,
        };
        let label = match fields.remove("label") {
            Some(Value::Text(label)) => Some(label),
            _ => None,
        };
        let if_revision = match fields.remove("if_revision") {
            Some(Value::Uint(revision)) => Some(revision),
            _ => None,
        };
        let Some(Value::List(steps)) = fields.remove("actions") else {
            return Err(BatchError::Empty);
        };
        let actions = steps
            .into_iter()
            .enumerate()
            .map(|(step, value)| Action::from_value(value).map_err(|why| BatchError::NotAnAction { step, why }))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Batch {
            by,
            actions,
            label,
            if_revision,
        })
    }

    /// What the batch alone refuses: none, too many, a step that isn't a
    /// document edit.
    pub fn check(&self) -> Result<(), BatchError> {
        if self.actions.is_empty() {
            return Err(BatchError::Empty);
        }
        if self.actions.len() > MAX_BATCH {
            return Err(BatchError::TooMany { count: self.actions.len() });
        }
        match self.actions.iter().enumerate().find(|(_, action)| !action.is_document_edit()) {
            Some((step, action)) => Err(BatchError::NotADocumentEdit {
                step,
                name: action.name().to_string(),
            }),
            None => Ok(()),
        }
    }
}

/// Why an action was refused: its own contract's error, its contract's
/// name beside it. As JSON `{"contract": "mixer", "error": "no_such_track", "id": 4}`.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "contract", rename_all = "snake_case")]
pub enum Refusal {
    #[error(transparent)]
    Transport(transport::TransportError),
    #[error(transparent)]
    Track(track::TrackError),
    #[error(transparent)]
    Item(item::ItemError),
    #[error(transparent)]
    Tempo(tempo_map::TempoError),
    #[error(transparent)]
    Marker(marker::MarkerError),
    #[error(transparent)]
    Routing(routing::RoutingError),
    #[error(transparent)]
    Mixer(mixer::MixerError),
    #[error(transparent)]
    Automation(automation::AutomationError),
    #[error(transparent)]
    Comping(comping::CompingError),
    #[error(transparent)]
    Recording(recording::RecordingError),
    #[error(transparent)]
    Group(group::GroupError),
    #[error(transparent)]
    MixSnapshot(mix_snapshot::SnapshotError),
    #[error(transparent)]
    Timebase(timebase::TimebaseError),
    #[error(transparent)]
    Editing(editing::EditingError),
    #[error(transparent)]
    Fixture(fixture::FixtureError),
    #[error(transparent)]
    Patch(patch::PatchError),
    #[error(transparent)]
    Show(show::ShowError),
    /// A computed edit's or a read's refusal.
    #[error(transparent)]
    Edit(editing::RequestError),
    /// Editing items by hand.
    #[error(transparent)]
    Arrange(item_editing::ArrangeError),
    /// The project's own rule, undo and redo included.
    #[error(transparent)]
    Project(project::ProjectRefusal),
    #[error(transparent)]
    Timeline(timeline::TimelineError),
    #[error(transparent)]
    AudioItem(audio_item::AudioItemError),
    #[error(transparent)]
    Tuning(vocal_tuning::TuningError),
    /// A take couldn't be heard, or written.
    #[error(transparent)]
    Tuner(vocal_tuning::TunerError),
    #[error(transparent)]
    MidiItem(midi_item::MidiItemError),
    #[error(transparent)]
    MidiSelection(midi_selection::SelectionError),
    #[error(transparent)]
    Chart(chart::ChartRefusal),
    #[error(transparent)]
    VideoItem(video_item::VideoItemError),
    #[error(transparent)]
    LightingItem(lighting_item::LightingItemError),
    #[error(transparent)]
    Session(session::SessionError),
    #[error(transparent)]
    Sync(sync::SyncError),
    #[error(transparent)]
    Connection(carrier::CarrierError),
    #[error(transparent)]
    TransportLink(transport_link::LinkError),
    #[error(transparent)]
    KeyBindings(key_bindings::KeyError),
    #[error(transparent)]
    Macros(macros::MacroError),
    #[error(transparent)]
    ControlSurface(control_surface::SurfaceError),
    #[error(transparent)]
    MidiAudition(midi_audition::MidiAuditionError),
    #[error(transparent)]
    MidiDevice(midi_device::MidiDeviceError),
    #[error(transparent)]
    PluginHost(plugin_host::PluginError),
    #[error(transparent)]
    SetPlayback(set_playback::SetError),
    #[error(transparent)]
    ShowLog(show_log::ShowLogError),
    #[error(transparent)]
    ShowMode(show_mode::ShowModeError),
    #[error(transparent)]
    ShowRecording(show_recording::ShowRecordingError),
    #[error(transparent)]
    Standby(standby::StandbyError),
    #[error(transparent)]
    Call(call::CallError),
    #[error(transparent)]
    ClipLaunch(clip_grid::ClipLaunchError),
    #[error(transparent)]
    PlayerClick(player_click::ClickError),
    #[error(transparent)]
    Package(package::PackageError),
    #[error(transparent)]
    TrackMarks(marker::TrackMarkError),
    #[error(transparent)]
    PointsOfInterest(marker::PointOfInterestError),
    /// A comment's on the mix: no such comment, somebody else's words, no
    /// such place.
    #[error(transparent)]
    Comments(comment::CommentError),
    #[error(transparent)]
    ScriptState(script_state::ScriptStateError),
    #[error(transparent)]
    ClipGrid(clip_grid::ClipGridError),
    #[error(transparent)]
    MixVariants(mix_variants::MixVariantError),
    #[error(transparent)]
    NoteMap(note_map::NoteMapError),
    #[error(transparent)]
    CompHolds(comping::CompHoldError),
    #[error(transparent)]
    SongKey(song_key::SongKeyError),
    #[error(transparent)]
    SongChart(song_chart::SongChartError),
    #[error(transparent)]
    LightSafety(light_safety::SafetyError),
    #[error(transparent)]
    EffectLibrary(effect_library::EffectLibraryError),
    #[error(transparent)]
    LightingDeclared(show::DeclaredError),
    #[error(transparent)]
    SeekPreroll(project::SeekPrerollError),
    #[error(transparent)]
    SongTracks(project::SongTracksError),
    #[error(transparent)]
    VocalLeveling(vocal_leveling::LevelerError),
    #[error(transparent)]
    AutomationItems(automation::AutomationItemError),
    #[error(transparent)]
    Effects(effect_chains::EffectsError),
    /// A DMX output's (a bad universe, a rate DMX can't carry, …).
    #[error(transparent)]
    DmxOutput(dmx_out::OutputError),
    /// A palette's (an unknown one, a name taken, a colour still named).
    #[error(transparent)]
    Palette(palette::PaletteError),
    /// The desk's or a press's (an unknown column, a flash selected…).
    #[error(transparent)]
    Playback(playback::PlaybackError),
    /// A rig's import (no such venue, a file that doesn't read).
    #[error(transparent)]
    PatchImport(patch::PatchImportError),
    /// A read of the lights' (a stage picture of no size).
    #[error(transparent)]
    LightsRead(lights::LightsReadError),
    /// The cue list by hand's: no cue to take there.
    #[error(transparent)]
    Hand(show::HandError),
    /// A touch's: someone else holds the parameter, no such touch.
    #[error(transparent)]
    AutomationWriting(automation_writing::Refused),
    /// The mix against a reference's: no reference, or nothing to match.
    #[error(transparent)]
    Reference(reference_compare::Refused),
    /// Hearing the mastering section's: nothing in it.
    #[error(transparent)]
    Mastering(mastering_section::Refused),
    /// Gain staging's: nothing heard, no such track.
    #[error(transparent)]
    GainStaging(gain_staging::Refused),
    /// A setlist's or the library's (a song's refusal comes inside it).
    #[error(transparent)]
    Setlist(setlist::SetlistError),
    #[error(transparent)]
    Perform(setlist::PerformError),
    #[error(transparent)]
    Account(account::AccountError),
    #[error(transparent)]
    Presets(signal::SignalError),
    #[error(transparent)]
    ProjectExport(project_export::ExportError),
    #[error(transparent)]
    Room(room::RoomError),
    #[error(transparent)]
    Listen(render::ListenError),
    #[error(transparent)]
    Streaming(media_streaming::StreamingError),
    /// Looking for missing media's: no such folder.
    #[error(transparent)]
    MediaFinding(media_finding::Refused),
    #[error(transparent)]
    VideoCapture(video_decoder::writer::CaptureError),
    #[error(transparent)]
    PluginQuery(plugin_host::ReloadError),
    /// An effect's settings': none called that, or not a value of it.
    #[error(transparent)]
    EffectSettings(effect_settings::SettingRefused),
    #[error(transparent)]
    MixCheck(render::ListenError),
    #[error(transparent)]
    Workspace(workspace::WorkspaceError),
    #[error(transparent)]
    Dock(workspace::DockError),
    #[error(transparent)]
    Windows(workspace::WindowsError),
    #[error(transparent)]
    Arrangement(timeline::ArrangementError),
    #[error(transparent)]
    AudioEditor(audio_editor::AudioEditorError),
    #[error(transparent)]
    MidiEditor(midi_editor::MidiEditorError),
    #[error(transparent)]
    CompAnalysis(comping::CompAnalysisError),
    #[error(transparent)]
    ProjectHistory(history::HistoryError),
    #[error(transparent)]
    ProjectFile(project_file::ProjectFileError),
    #[error(transparent)]
    Jobs(jobs::JobError),
    /// Signal's window, played live.
    #[error(transparent)]
    SignalLive(signal_live::LiveError),
    #[error(transparent)]
    MixRead(mix_variants::MixVariantError),
    /// Not an action that can run here.
    #[error(transparent)]
    #[serde(rename = "actions")]
    Action(ActionError),
}

impl Refusal {
    /// Whether nothing went wrong: it was stopped part way, as asked.
    #[must_use]
    pub fn is_a_stop(&self) -> bool {
        matches!(
            self,
            Refusal::Edit(editing::RequestError::Cancelled)
                | Refusal::Arrange(item_editing::ArrangeError::Stopped)
                | Refusal::Listen(render::ListenError::Cancelled)
                | Refusal::GainStaging(gain_staging::Refused::Stopped)
        )
    }
}

impl From<project::ProjectError> for Refusal {
    fn from(why: project::ProjectError) -> Refusal {
        use project::ProjectError as E;
        match why {
            E::Track(why) => Refusal::Track(why),
            E::Item(why) => Refusal::Item(why),
            E::Tempo(why) => Refusal::Tempo(why),
            E::Marker(why) => Refusal::Marker(why),
            E::Routing(why) => Refusal::Routing(why),
            E::Mixer(why) => Refusal::Mixer(why),
            E::Effects(why) => Refusal::Effects(why),
            E::Automation(why) => Refusal::Automation(why),
            E::Comping(why) => Refusal::Comping(why),
            E::Recording(why) => Refusal::Recording(why),
            E::Group(why) => Refusal::Group(why),
            E::Snapshot(why) => Refusal::MixSnapshot(why),
            E::Timebase(why) => Refusal::Timebase(why),
            E::Editing(why) => Refusal::Editing(why),
            E::Fixture(why) => Refusal::Fixture(why),
            E::Patch(why) => Refusal::Patch(why),
            E::Show(why) => Refusal::Show(why),
            E::TrackMarks(why) => Refusal::TrackMarks(why),
            E::PointsOfInterest(why) => Refusal::PointsOfInterest(why),
            E::Comments(why) => Refusal::Comments(why),
            E::ScriptState(why) => Refusal::ScriptState(why),
            E::ClipGrid(why) => Refusal::ClipGrid(why),
            E::MixVariants(why) => Refusal::MixVariants(why),
            E::NoteMap(why) => Refusal::NoteMap(why),
            E::CompHolds(why) => Refusal::CompHolds(why),
            E::SongKey(why) => Refusal::SongKey(why),
            E::SongChart(why) => Refusal::SongChart(why),
            E::Safety(why) => Refusal::LightSafety(why),
            E::Declared(why) => Refusal::LightingDeclared(why),
            E::SeekPreroll(why) => Refusal::SeekPreroll(why),
            E::SongTracks(why) => Refusal::SongTracks(why),
            E::Palette(why) => Refusal::Palette(why),
            E::Desk(why) => Refusal::Playback(why),
            E::Levelers(why) => Refusal::VocalLeveling(why),
            E::AutomationItems(why) => Refusal::AutomationItems(why),
            E::Project(why) => Refusal::Project(why),
        }
    }
}

/// What a take's own rules refuse is its tuning's refusal, whoever asked.
impl From<vocal_tuning::TunerError> for Refusal {
    fn from(why: vocal_tuning::TunerError) -> Refusal {
        match why {
            vocal_tuning::TunerError::Refused(why) => Refusal::Tuning(why),
            why => Refusal::Tuner(why),
        }
    }
}

macro_rules! from_errors {
    ($($variant:ident($error:ty)),*) => {$(
        impl From<$error> for Refusal {
            fn from(why: $error) -> Refusal {
                Refusal::$variant(why)
            }
        }
    )*};
}
from_errors!(
    Transport(transport::TransportError),
    Timeline(timeline::TimelineError),
    AudioItem(audio_item::AudioItemError),
    Tuning(vocal_tuning::TuningError),
    MidiItem(midi_item::MidiItemError),
    MidiSelection(midi_selection::SelectionError),
    Chart(chart::ChartRefusal),
    VideoItem(video_item::VideoItemError),
    LightingItem(lighting_item::LightingItemError),
    Edit(editing::RequestError),
    Arrange(item_editing::ArrangeError),
    Session(session::SessionError),
    Sync(sync::SyncError),
    Connection(carrier::CarrierError),
    TransportLink(transport_link::LinkError),
    KeyBindings(key_bindings::KeyError),
    Macros(macros::MacroError),
    ControlSurface(control_surface::SurfaceError),
    MidiAudition(midi_audition::MidiAuditionError),
    MidiDevice(midi_device::MidiDeviceError),
    PluginHost(plugin_host::PluginError),
    SetPlayback(set_playback::SetError),
    ShowLog(show_log::ShowLogError),
    ShowMode(show_mode::ShowModeError),
    ShowRecording(show_recording::ShowRecordingError),
    Standby(standby::StandbyError),
    PlayerClick(player_click::ClickError),
    Call(call::CallError),
    Package(package::PackageError),
    Effects(effect_chains::EffectsError),
    DmxOutput(dmx_out::OutputError),
    Palette(palette::PaletteError),
    Playback(playback::PlaybackError),
    Comments(comment::CommentError),
    ScriptState(script_state::ScriptStateError),
    ClipGrid(clip_grid::ClipGridError),
    ClipLaunch(clip_grid::ClipLaunchError),
    PatchImport(patch::PatchImportError),
    LightsRead(lights::LightsReadError),
    Hand(show::HandError),
    Setlist(setlist::SetlistError),
    Perform(setlist::PerformError),
    Account(account::AccountError),
    Presets(signal::SignalError),
    SignalLive(signal_live::LiveError),
    ProjectExport(project_export::ExportError),
    Room(room::RoomError),
    Listen(render::ListenError),
    Streaming(media_streaming::StreamingError),
    MediaFinding(media_finding::Refused),
    VideoCapture(video_decoder::writer::CaptureError),
    PluginQuery(plugin_host::ReloadError),
    EffectSettings(effect_settings::SettingRefused),
    Workspace(workspace::WorkspaceError),
    Dock(workspace::DockError),
    Windows(workspace::WindowsError),
    Arrangement(timeline::ArrangementError),
    AudioEditor(audio_editor::AudioEditorError),
    MidiEditor(midi_editor::MidiEditorError),
    CompAnalysis(comping::CompAnalysisError),
    ProjectHistory(history::HistoryError),
    ProjectFile(project_file::ProjectFileError),
    Jobs(jobs::JobError),
    AutomationWriting(automation_writing::Refused),
    Reference(reference_compare::Refused),
    Mastering(mastering_section::Refused),
    GainStaging(gain_staging::Refused),
    Action(ActionError)
);

/// A comp analysis asked of one group of tracks comped as one, named by
/// its folder track: `{"action": "rank_takes", "group": 3, …}`. A read the
/// engine answers; nothing here is stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompAnalysisRequest {
    pub group: track::TrackId,
    #[serde(flatten)]
    pub action: comping::CompAnalysisAction,
}

/// The table: every contract's actions, each with its name and effect.
/// Generates [`Action`], its names and effects (an exhaustive `match` on
/// every contract's enum, so a new action doesn't compile until it's
/// here), [`CATALOG`], reading each contract's action from a [`Value`], and
/// `From` each contract's action.
macro_rules! inner {
    ($action:ident) => {
        $action
    };
    ($action:ident, $field:ident) => {
        &$action.$field
    };
}

macro_rules! actions {
    ($( $variant:ident($contract:literal, $held:ty $(=> $field:ident)?, $krate:ident :: $enum:ident) { $( $action:ident $name:literal $effect:ident, )* } )*) => {
        /// An action of any contract.
        #[derive(Debug, Clone, PartialEq, Serialize)]
        #[serde(tag = "contract")]
        pub enum Action {
            $( #[serde(rename = $contract)] $variant($held), )*
        }

        impl Action {
            /// Its stable name.
            pub fn name(&self) -> ActionName {
                match self {
                    $( Action::$variant(action) => match inner!(action $(, $field)?) {
                        $( $krate::$enum::$action { .. } => ActionName { contract: $contract, action: $name }, )*
                    }, )*
                }
            }
        }

        /// Every action there is, contract by contract, in each contract's order.
        pub static CATALOG: &[Entry] = &[
            $( $( Entry {
                name: ActionName { contract: $contract, action: $name },
                effect: Effect::$effect,
                schema: schema_of::<$held>,
                needs: needs_const($contract),
            }, )* )*
        ];

        /// The action `value` holds, read by its contract's own rules.
        fn parse(contract: &str, value: Value) -> Result<Action, action_call::ValueError> {
            match contract {
                $( $contract => <$held as Deserialize>::deserialize(value).map(Action::$variant), )*
                other => unreachable!("{other} is a contract of the catalog"),
            }
        }

        $( impl From<$held> for Action {
            fn from(action: $held) -> Action {
                Action::$variant(action)
            }
        } )*
    };
}

/// The permission each contract's actions need ([`Action::needs`]), as a
/// `const fn` so the catalog can be a `static`: editing for anything that
/// changes the document, the transport for what everyone hears, loading
/// for sharing or joining a session; nothing for what's one's own
/// (presence, one's view, this device's lock), for reading, or for the
/// session's own actions (its rule checks roles itself).
const fn needs_const(contract: &str) -> Option<Permission> {
    const fn is(a: &str, b: &str) -> bool {
        let (a, b) = (a.as_bytes(), b.as_bytes());
        if a.len() != b.len() {
            return false;
        }
        let mut n = 0;
        while n < a.len() {
            if a[n] != b[n] {
                return false;
            }
            n += 1;
        }
        true
    }
    let edits = [
        "track",
        "item",
        "tempo",
        "marker",
        "routing",
        "mixer",
        "automation",
        "comping",
        "takes",
        "recording",
        "group",
        "mix_snapshot",
        "timebase",
        "editing",
        "edit",
        "arrange",
        "fixture",
        "patch",
        "show",
        "lighting_item",
        "grouped",
        "effects",
        "effect_settings",
        "effects_move",
        // An analysis lands in a chain.
        "analysis",
        "track_marks",
        "points_of_interest",
        "comments",
        "script_state",
        "clip_grid",
        "review",
        "mix_variants",
        "comp_holds",
        "song_key",
        "song_chart",
        "light_safety",
        // The effect library everyone's lights play from (files, no undo).
        "effect_library",
        "lighting_declared",
        "seek_preroll",
        "midi_chase",
        "song_tracks",
        "palette",
        "desk",
        "vocal_leveling",
        "automation_items",
        "live_tracks",
        "note_map",
        // A recording leaves takes in the document.
        "recorder",
        // A reload swaps what everyone hears.
        "plugin_query",
        "project_history",
        "history",
        "revert",
        "audio_item",
        "tuning",
        "tuner",
        "media_finding",
        "player_click",
        "midi_item",
        "chart",
        "video_item",
    ];
    let mut n = 0;
    while n < edits.len() {
        if is(contract, edits[n]) {
            return Some(Permission::Edit);
        }
        n += 1;
    }
    // Capturing video records, as the transport's record does.
    // Changing the songs and setlists everyone plays from.
    if is(contract, "setlist") || is(contract, "library") {
        return Some(Permission::Edit);
    }
    // Playing a set is what everyone hears, as the transport is.
    // The cue list by hand is what everyone sees, as the transport is what everyone hears.
    if is(contract, "transport")
        || is(contract, "transport_link")
        || is(contract, "set_playback")
        || is(contract, "show_log")
        || is(contract, "show_mode")
        || is(contract, "show_recording")
        || is(contract, "standby")
        || is(contract, "call")
        || is(contract, "clip_launch")
        || is(contract, "perform")
        || is(contract, "video_capture")
        || is(contract, "hand")
    {
        return Some(Permission::Transport);
    }
    // Opening or making a song replaces what everyone has open.
    if is(contract, "connection") || is(contract, "project_file") || is(contract, "package") {
        return Some(Permission::Load);
    }
    None
}

actions! {
    // The keymap's commands (`key_bindings::Command`): what a key asks of a
    // window, run in it as the key does (resolved, then its actions), so
    // `session do command.<name>` and the key are the same path.
    Command("command", key_bindings::Command, key_bindings::Command) {
        ToggleStage3d "toggle_stage_3d" Changes,
        PlayStop "play_stop" Changes,
        Play "play" Changes,
        Stop "stop" Changes,
        PlayPause "play_pause" Changes,
        GoToStart "go_to_start" Changes,
        GoToEnd "go_to_end" Changes,
        GoToLoopStart "go_to_loop_start" Changes,
        GoToLoopEnd "go_to_loop_end" Changes,
        ToggleFollow "toggle_follow" Changes,
        ToggleRecording "toggle_recording" Changes,
        ToggleRepeat "toggle_repeat" Changes,
        ToggleMetronome "toggle_metronome" Changes,
        MoveCursorBars "move_cursor_bars" Changes,
        MoveCursorBeats "move_cursor_beats" Changes,
        StepMarker "step_marker" Changes,
        StepRegion "step_region" Changes,
        GoToMarker "go_to_marker" Changes,
        InsertMarker "insert_marker" Changes,
        Undo "undo" Changes,
        Redo "redo" Changes,
        StepTrack "step_track" Changes,
        SelectAllItems "select_all_items" Changes,
        SelectItemsOnSelectedTracks "select_items_on_selected_tracks" Changes,
        SelectItemsInTimeSelection "select_items_in_time_selection" Changes,
        TimeSelectionToItems "time_selection_to_items" Changes,
        ClearSelection "clear_selection" Changes,
        DeleteSelectedItems "delete_selected_items" Destroys,
        SplitAtCursor "split_at_cursor" Changes,
        CopyItems "copy_items" Changes,
        CutItems "cut_items" Changes,
        PasteItems "paste_items" Changes,
        DuplicateTracks "duplicate_tracks" Changes,
        WrapTracks "wrap_tracks" Changes,
        DissolveFolders "dissolve_folders" Changes,
        DuplicateItems "duplicate_items" Changes,
        NudgeItems "nudge_items" Changes,
        SlipItems "slip_items" Changes,
        TrimStartToCursor "trim_start_to_cursor" Changes,
        TrimEndToCursor "trim_end_to_cursor" Changes,
        FadeInToCursor "fade_in_to_cursor" Changes,
        FadeOutFromCursor "fade_out_from_cursor" Changes,
        CrossfadeItems "crossfade_items" Changes,
        GlueItems "glue_items" Changes,
        PrintEffects "print_effects" Changes,
        InsertTime "insert_time" Changes,
        CycleRipple "cycle_ripple" Changes,
        ToggleAutomationFollowsItems "toggle_automation_follows_items" Changes,
        TogglePianoRoll "toggle_piano_roll" Changes,
        InsertTrack "insert_track" Changes,
        InsertRegion "insert_region" Changes,
        InsertSection "insert_section" Changes,
        NextTake "next_take" Changes,
        KeepFolderTake "keep_folder_take" Changes,
        RankFolderTake "rank_folder_take" Changes,
        PreviousTake "previous_take" Changes,
        SplitSelection "split_selection" Changes,
        GroupItems "group_items" Changes,
        UngroupItems "ungroup_items" Changes,
        SelectGroups "select_groups" Changes,
        SplitRight "split_right" Changes,
        CursorLeft "cursor_left" Changes,
        CursorRight "cursor_right" Changes,
        ExtendLeft "extend_left" Changes,
        ExtendRight "extend_right" Changes,
        PreviousEdge "previous_edge" Changes,
        NextEdge "next_edge" Changes,
        ClearTime "clear_time" Changes,
        PasteInsert "paste_insert" Changes,
        InsertEq "insert_eq" Changes,
        InsertCompressor "insert_compressor" Changes,
        NextGrid "next_grid" Changes,
        PreviousGrid "previous_grid" Changes,
        ToggleTakes "toggle_takes" Changes,
        NudgeTimeLeft "nudge_time_left" Changes,
        NudgeTimeRight "nudge_time_right" Changes,
        NormalizePeaks "normalize_peaks" Changes,
        NormalizeTogether "normalize_together" Changes,
        CutArea "cut_area" Changes,
        ShiftRangeLeft "shift_range_left" Changes,
        ShiftRangeRight "shift_range_right" Changes,
        ProjectStart "project_start" Changes,
        ProjectEnd "project_end" Changes,
        PreviousMark "previous_mark" Changes,
        NextMark "next_mark" Changes,
        SmartCopy "smart_copy" Changes,
        SmartCut "smart_cut" Changes,
        SmartDuplicate "smart_duplicate" Changes,
        ToggleVolumeEnvelope "toggle_volume_envelope" Changes,
        TogglePanEnvelope "toggle_pan_envelope" Changes,
        PeaksUp "peaks_up" Changes,
        PeaksDown "peaks_down" Changes,
        NextZero "next_zero" Changes,
        PreviousZero "previous_zero" Changes,
        PlayHoveredTake "play_hovered_take" Changes,
        JoinItems "join_items" Changes,
        CloseItemGaps "close_item_gaps" Changes,
        RippleDelete "ripple_delete" Destroys,
        ChangeItemGain "change_item_gain" Changes,
        ReverseItems "reverse_items" Changes,
        AddStretchMarker "add_stretch_marker" Changes,
        RemoveStretchMarker "remove_stretch_marker" Changes,
        ClearStretchMarkers "clear_stretch_markers" Changes,
        SplitAtAttacks "split_at_attacks" Changes,
        NextAttack "next_attack" Changes,
        SelectNextItem "select_next_item" Changes,
        SwapCompArea "swap_comp_area" Changes,
        FlattenComp "flatten_comp" Changes,
        RateTake "rate_take" Changes,
        MuteSelectedItems "mute_selected_items" Changes,
        SoloSelectedTracks "solo_selected_tracks" Changes,
        MuteSelectedTracks "mute_selected_tracks" Changes,
        ZoomIn "zoom_in" Changes,
        ZoomOut "zoom_out" Changes,
        ZoomRowsIn "zoom_rows_in" Changes,
        ZoomRowsOut "zoom_rows_out" Changes,
        ZoomAll "zoom_all" Changes,
        ZoomToggleHorizontal "zoom_toggle_horizontal" Changes,
        ZoomSong "zoom_song" Changes,
        ZoomFitTracks "zoom_fit_tracks" Changes,
        ZoomToggleTracks "zoom_toggle_tracks" Changes,
        ZoomSelection "zoom_selection" Changes,
        ZoomItems "zoom_items" Changes,
        ZoomBack "zoom_back" Changes,
        ZoomForward "zoom_forward" Changes,
        ToggleMasterTrack "toggle_master_track" Changes,
        RecallTrackView "recall_track_view" Changes,
        ToggleMixerMaster "toggle_mixer_master" Changes,
        ToggleProgressBar "toggle_progress_bar" Changes,
        ToggleMultiTool "toggle_multi_tool" Changes,
        ToggleSnap "toggle_snap" Changes,
        RecallScreenset "recall_screenset" Changes,
        ToggleMixer "toggle_mixer" Changes,
        ToggleBrowser "toggle_browser" Changes,
        StepBrowser "step_browser" Changes,
        ToggleInspector "toggle_inspector" Changes,
        CreateNewTracks "create_new_tracks" Changes,
        ToggleMediaBay "toggle_media_bay" Changes,
        ToggleFxBay "toggle_fx_bay" Changes,
        ToggleEffectChain "toggle_effect_chain" Changes,
        ToggleReview "toggle_review" Changes,
        ToggleTrackManager "toggle_track_manager" Changes,
        ToggleMarkManager "toggle_mark_manager" Changes,
        ToggleTrackOrganizer "toggle_track_organizer" Changes,
        TogglePerformance "toggle_performance" Changes,
        ToggleBigClock "toggle_big_clock" Changes,
        TogglePerformer "toggle_performer" Changes,
        ToggleCollect "toggle_collect" Changes,
        TogglePlayers "toggle_players" Changes,
        ToggleClips "toggle_clips" Changes,
        ToggleKeyboard "toggle_keyboard" Changes,
        ToggleShowButtons "toggle_show_buttons" Changes,
        ToggleShow "toggle_show" Changes,
        ToggleTakesPanel "toggle_takes_panel" Changes,
        ToggleOverview "toggle_overview" Changes,
        ToggleEnvelopeManager "toggle_envelope_manager" Changes,
        ToggleCleanUp "toggle_clean_up" Changes,
        ToggleNoHitMarkers "toggle_no_hit_markers" Changes,
        ToggleMixCheck "toggle_mix_check" Changes,
        ToggleRoutingMatrix "toggle_routing_matrix" Changes,
        OpenSettings "open_settings" Changes,
        OpenAudioSettings "open_audio_settings" Changes,
        ShowStartHere "show_start_here" Changes,
        OpenExampleSong "open_example_song" Changes,
        BringOldSettings "bring_old_settings" Changes,
        OpenRender "open_render" Changes,
        InsertMedia "insert_media" Changes,
        PrintPath "print_path" Changes,
        MixVersions "mix_versions" Changes,
        OpenSteps "open_steps" Changes,
        CompareInserts "compare_inserts" Changes,
        SpillMixer "spill_mixer" Changes,
        MasterHistory "master_history" Changes,
        AlignTracks "align_tracks" Changes,
        NewProject "new_project" Changes,
        OpenProject "open_project" Changes,
        BringInCopy "bring_in_copy" Changes,
        ToggleLightsManual "toggle_lights_manual" Changes,
        ToggleActionList "toggle_action_list" Changes,
        MidiSelectAll "midi_select_all" Changes,
        MidiInvertSelection "midi_invert_selection" Changes,
        MidiSelectNone "midi_select_none" Changes,
        MidiDeleteNotes "midi_delete_notes" Destroys,
        MidiTransposeNotes "midi_transpose_notes" Changes,
        MidiNudgeNotes "midi_nudge_notes" Changes,
        MidiDuplicateNotes "midi_duplicate_notes" Changes,
        MidiQuantizeNotes "midi_quantize_notes" Changes,
        MidiMuteNotes "midi_mute_notes" Changes,
        MidiSpellSharps "midi_spell_sharps" Changes,
        MidiSpellFlats "midi_spell_flats" Changes,
        MidiSpellByRule "midi_spell_by_rule" Changes,
        MidiApplyPanel "midi_apply_panel" Changes,
        MidiMoveCursor "midi_move_cursor" Changes,
        MidiInsertNote "midi_insert_note" Changes,
        MidiTieNotes "midi_tie_notes" Changes,
        MidiHearNotes "midi_hear_notes" Changes,
        MidiLengthenNotes "midi_lengthen_notes" Changes,
        MidiChangeVelocity "midi_change_velocity" Changes,
        MidiEditInline "midi_edit_inline" Changes,
    }
    Transport("transport", transport::TransportAction, transport::TransportAction) {
        Play "play" Changes,
        Stop "stop" Changes,
        Seek "seek" Changes,
        SeekNow "seek_now" Changes,
        LocateOnBlock "locate_on_block" Changes,
        LocateAt "locate_at" Changes,
        StopAt "stop_at" Changes,
        SetPlayRateAt "set_play_rate_at" Changes,
        CancelSeek "cancel_seek" Changes,
        SetTempo "set_tempo" Changes,
        SetLoopRange "set_loop_range" Changes,
        SetLooping "set_looping" Changes,
        SetMetronome "set_metronome" Changes,
        SetMeter "set_meter" Changes,
        SetPlayRate "set_play_rate" Changes,
        SetPlayPreservePitch "set_play_preserve_pitch" Changes,
    }
    Track("track", track::TrackAction, track::TrackAction) {
        AddTrack "add_track" Changes,
        RemoveTrack "remove_track" Destroys,
        RenameTrack "rename_track" Changes,
        MoveTrack "move_track" Changes,
        SetTrackEditLock "set_track_edit_lock" Changes,
        SetTrackType "set_track_type" Changes,
        SetHeight "set_height" Changes,
    }
    Item("item", item::ItemAction, item::ItemAction) {
        AddItem "add_item" Changes,
        RemoveItem "remove_item" Destroys,
        MoveItem "move_item" Changes,
        PlaceItem "place_item" Changes,
        TrimItem "trim_item" Changes,
        SplitItem "split_item" Changes,
        SetRate "set_rate" Changes,
        SetFades "set_fades" Changes,
        SetItemMute "set_item_mute" Changes,
        SetItemData "set_item_data" Changes,
        SetFadeShape "set_fade_shape" Changes,
        SlipItem "slip_item" Changes,
        SetItemOffset "set_item_offset" Changes,
        SetItemTimebase "set_item_timebase" Changes,
        SetItemRuler "set_item_ruler" Changes,
        SetSnapOffset "set_snap_offset" Changes,
        SetItemLock "set_item_lock" Changes,
        SetItemGroup "set_item_group" Changes,
        SetLoopSource "set_loop_source" Changes,
        SetReverse "set_reverse" Changes,
        SetPitch "set_pitch" Changes,
        SetPreservePitch "set_preserve_pitch" Changes,
        AddStretchMarker "add_stretch_marker" Changes,
        SetStretchMarker "set_stretch_marker" Changes,
        RemoveStretchMarker "remove_stretch_marker" Changes,
        SetItemColor "set_item_color" Changes,
        RenameItem "rename_item" Changes,
        SetItemNotes "set_item_notes" Changes,
        SetItemLane "set_item_lane" Changes,
        SetTake "set_take" Changes,
        ClearTake "clear_take" Destroys,
        RateTake "rate_take" Changes,
        AddTakeMarker "add_take_marker" Changes,
        MoveTakeMarker "move_take_marker" Changes,
        RemoveTakeMarker "remove_take_marker" Changes,
    }
    Tempo("tempo", tempo_map::TempoAction, tempo_map::TempoAction) {
        SetTempoAt "set_tempo_at" Changes,
        AddTempoPoint "add_tempo_point" Changes,
        RemoveTempoPoint "remove_tempo_point" Changes,
        MoveTempoPoint "move_tempo_point" Changes,
        SetPointTempo "set_point_tempo" Changes,
        SetPointSignature "set_point_signature" Changes,
        SetPointShape "set_point_shape" Changes,
        SetSongTempo "set_song_tempo" Changes,
        SetSongSignature "set_song_signature" Changes,
        ReplaceTempoMap "replace_tempo_map" Changes,
    }
    Marker("marker", marker::MarkerAction, marker::MarkerAction) {
        AddMarker "add_marker" Changes,
        RemoveMarker "remove_marker" Changes,
        MoveMarker "move_marker" Changes,
        RenameMarker "rename_marker" Changes,
        SetMarkerColor "set_marker_color" Changes,
        SetMarkerLane "set_marker_lane" Changes,
        SetMarkerNumber "set_marker_number" Changes,
        AddRegion "add_region" Changes,
        RemoveRegion "remove_region" Changes,
        SetRegionBounds "set_region_bounds" Changes,
        RenameRegion "rename_region" Changes,
        SetRegionColor "set_region_color" Changes,
        SetRegionLane "set_region_lane" Changes,
        SetRegionNumber "set_region_number" Changes,
        NameRulerLane "name_ruler_lane" Changes,
    }
    Routing("routing", routing::RoutingAction, routing::RoutingAction) {
        AddSend "add_send" Changes,
        RemoveSend "remove_send" Changes,
        SetSendRoute "set_send_route" Changes,
        SetSendLevel "set_send_level" Changes,
        SetSendPan "set_send_pan" Changes,
        SetSendMute "set_send_mute" Changes,
        SetSendMono "set_send_mono" Changes,
        SetSendPolarity "set_send_polarity" Changes,
        SetSendTap "set_send_tap" Changes,
        SetSendOutput "set_send_output" Changes,
        SetSendChannels "set_send_channels" Changes,
        SetSendMidi "set_send_midi" Changes,
        SetParentSend "set_parent_send" Changes,
        SetEarsOnly "set_ears_only" Changes,
        SetOutputAudience "set_output_audience" Changes,
    }
    Mixer("mixer", mixer::MixerAction, mixer::MixerAction) {
        SetVolume "set_volume" Changes,
        SetVolumeLocked "set_volume_locked" Changes,
        SetPan "set_pan" Changes,
        SetMute "set_mute" Changes,
        SetPolarity "set_polarity" Changes,
        SetSolo "set_solo" Changes,
        SoloOnly "solo_only" Changes,
        ClearSolo "clear_solo" Changes,
        MuteAll "mute_all" Changes,
        SetRecordArm "set_record_arm" Changes,
        ArmAll "arm_all" Changes,
        SetMonitoring "set_monitoring" Changes,
        SetRecord "set_record" Changes,
        SetInput "set_input" Changes,
        SetMidiOutput "set_midi_output" Changes,
        SetWidth "set_width" Changes,
        SetTrim "set_trim" Changes,
        SetPanMode "set_pan_mode" Changes,
        SetPanLaw "set_pan_law" Changes,
        SetDualPan "set_dual_pan" Changes,
        SetSoloSafe "set_solo_safe" Changes,
        SetParentOffset "set_parent_offset" Changes,
        SetDefaultPanning "set_default_panning" Changes,
        SetSoloMode "set_solo_mode" Changes,
        SetExclusiveSolo "set_exclusive_solo" Changes,
        SetColor "set_color" Changes,
        SetIcon "set_icon" Changes,
        SetShownInArrangement "set_shown_in_arrangement" Changes,
        SetShownInMixer "set_shown_in_mixer" Changes,
        SetNotes "set_notes" Changes,
        SetMasterOutputs "set_master_outputs" Changes,
        SetTrackViews "set_track_views" Changes,
        SetReference "set_reference" Changes,
    }
    Automation("automation", automation::AutomationAction, automation::AutomationAction) {
        AddEnvelope "add_envelope" Changes,
        RemoveEnvelope "remove_envelope" Changes,
        SetEnvelopeMode "set_envelope_mode" Changes,
        SetTrackMode "set_track_mode" Changes,
        SetAutomationFollowsItems "set_automation_follows_items" Changes,
        SetEnvelopeBypassed "set_envelope_bypassed" Changes,
        SetEnvelopePlacement "set_envelope_placement" Changes,
        SetDefaultShape "set_default_shape" Changes,
        SetEnvelopeScaling "set_envelope_scaling" Changes,
        SetEnvelopeColour "set_envelope_colour" Changes,
        SetEnvelopeOrder "set_envelope_order" Changes,
        SetEnvelopeTime "set_envelope_time" Changes,
        RemapEnvelope "remap_envelope" Changes,
        ShowEnvelope "show_envelope" Changes,
        SetEnvelopeArmed "set_envelope_armed" Changes,
        SetLaneHeight "set_lane_height" Changes,
        AddPoint "add_point" Changes,
        PlacePoint "place_point" Changes,
        MovePoint "move_point" Changes,
        DeletePoint "delete_point" Destroys,
        RemovePoint "remove_point" Changes,
        SetPoint "set_point" Changes,
        WritePoints "write_points" Changes,
        MovePoints "move_points" Changes,
        StretchPoints "stretch_points" Changes,
        ScalePoints "scale_points" Changes,
        OffsetPoints "offset_points" Changes,
        CompressPoints "compress_points" Changes,
        TiltPoints "tilt_points" Changes,
        SetShapes "set_shapes" Changes,
        RampBetween "ramp_between" Destroys,
        ThinPoints "thin_points" Destroys,
        SmoothSpan "smooth_span" Destroys,
        ShiftSpan "shift_span" Changes,
        CutSpan "cut_span" Destroys,
        CopySpan "copy_span" Changes,
        PasteSpan "paste_span" Changes,
        ClearEnvelope "clear_envelope" Destroys,
        WriteAuthored "write_authored" Changes,
        SetOver "set_over" Changes,
        AutomateBySection "automate_by_section" Changes,
        BakeModulation "bake_modulation" Changes,
        CarryOver "carry_automation" Changes,
        ShowEnvelopes "show_envelopes" Changes,
        ArmEnvelopes "arm_envelopes" Changes,
        BypassEnvelopes "bypass_envelopes" Changes,
        RemoveEmptyEnvelopes "remove_empty_envelopes" Destroys,
        Automate "automate" Changes,
        Unautomate "unautomate" Destroys,
        ClearAuthored "clear_authored" Destroys,
        ClearPoints "clear_points" Changes,
    }
    Comping("comping", lanes::LaneAction => action, comping::CompingAction) {
        AddLane "add_lane" Changes,
        RemoveLane "remove_lane" Destroys,
        RenameLane "rename_lane" Changes,
        MoveLane "move_lane" Changes,
        MoveComp "move_comp" Changes,
        SetRecordLane "set_record_lane" Changes,
        PlayLane "play_lane" Changes,
        AuditionLane "audition_lane" Changes,
        PlayNextLane "play_next_lane" Changes,
        CreateComp "create_comp" Changes,
        DuplicateComp "duplicate_comp" Changes,
        RenameComp "rename_comp" Changes,
        DeleteComp "delete_comp" Destroys,
        SetActiveComp "set_active_comp" Changes,
        AddCompArea "add_comp_area" Changes,
        MoveCompAreaEdge "move_comp_area_edge" Changes,
        SetCompAreaLane "set_comp_area_lane" Changes,
        SwapCompArea "swap_comp_area" Changes,
        SplitCompArea "split_comp_area" Changes,
        JoinCompAreas "join_comp_areas" Changes,
        RemoveCompArea "remove_comp_area" Changes,
        SetCompAreaFades "set_comp_area_fades" Changes,
        ClearComp "clear_comp" Changes,
        CompWholeLane "comp_whole_lane" Changes,
    }
    Takes("takes", lanes::TakesAction, lanes::TakesAction) {
        ExplodeTakes "explode_takes" Changes,
        ImplodeTakes "implode_takes" Changes,
    }
    Recording("recording", recording::RecordingAction, recording::RecordingAction) {
        SetRecordMode "set_record_mode" Changes,
        SetTakeLanePolicy "set_take_lane_policy" Changes,
        SetPreRoll "set_pre_roll" Changes,
        DoublePreRoll "double_pre_roll" Changes,
        HalvePreRoll "halve_pre_roll" Changes,
        SetPreRollOn "set_pre_roll_on" Changes,
        SetCountIn "set_count_in" Changes,
        SetPostRoll "set_post_roll" Changes,
        SetPostRollOn "set_post_roll_on" Changes,
        SetRecordOffset "set_record_offset" Changes,
        SetMidiMerge "set_midi_merge" Changes,
        SetInputQuantize "set_input_quantize" Changes,
        SetClickWhen "set_click_when" Changes,
    }
    Group("group", group::GroupAction, group::GroupAction) {
        CreateGroup "create_group" Changes,
        DeleteGroup "delete_group" Destroys,
        RenameGroup "rename_group" Changes,
        SetGroupEnabled "set_group_enabled" Changes,
        SetLinked "set_linked" Changes,
        AddMember "add_member" Changes,
        RemoveMember "remove_member" Changes,
        SetMemberRole "set_member_role" Changes,
        SetModifier "set_modifier" Changes,
        AssignVca "assign_vca" Changes,
        UnassignVca "unassign_vca" Changes,
        SetGanging "set_ganging" Changes,
        PutGroup "put_group" Changes,
    }
    MixSnapshot("mix_snapshot", mix_snapshot::SnapshotAction, mix_snapshot::SnapshotAction) {
        TakeSnapshot "take_snapshot" Changes,
        RecallSnapshot "recall_snapshot" Changes,
        UpdateSnapshot "update_snapshot" Changes,
        RenameSnapshot "rename_snapshot" Changes,
        DeleteSnapshot "delete_snapshot" Destroys,
        MoveSnapshot "move_snapshot" Changes,
        PlaceSnapshot "place_snapshot" Changes,
        MovePlacedSnapshot "move_placed_snapshot" Changes,
        RemovePlacedSnapshot "remove_placed_snapshot" Destroys,
        CompareSnapshot "compare_snapshot" Changes,
        SetRecallSafe "set_recall_safe" Changes,
        WriteSnapshot "write_snapshot" Changes,
        KeepSnapshot "keep_snapshot" Changes,
    }
    Editing("editing", editing::EditingAction, editing::EditingAction) {
        AddEditGroup "add_edit_group" Changes,
        RemoveEditGroup "remove_edit_group" Destroys,
        RenameEditGroup "rename_edit_group" Changes,
        SetGroupTracks "set_group_tracks" Changes,
        SetTrackLanes "set_track_lanes" Changes,
        SetTrackKind "set_track_kind" Changes,
        LinkGroup "link_group" Changes,
        SetPreset "set_preset" Changes,
        SetSettings "set_settings" Changes,
        SetDetectSettings "set_detect_settings" Changes,
        SetNoteMap "set_note_map" Changes,
        SetPlan "set_plan" Changes,
        AcceptPlaces "accept_places" Changes,
        AddEvent "add_event" Changes,
        RemoveEditEvents "remove_edit_events" Destroys,
        ForgetEvents "forget_events" Destroys,
        MoveEvent "move_event" Changes,
        MarkEvents "mark_events" Changes,
        RenameEvents "rename_events" Changes,
        ReplaceFound "replace_found" Changes,
        SetPlaced "set_placed" Changes,
        AddZone "add_zone" Changes,
        EditZone "edit_zone" Changes,
        RemoveZone "remove_zone" Destroys,
        ReplaceFoundZones "replace_found_zones" Changes,
    }
    Fixture("fixture", fixture::FixtureAction, fixture::FixtureAction) {
        AddType "add_type" Changes,
        ReplaceType "replace_type" Changes,
        RemoveType "remove_type" Destroys,
        AddAlias "add_alias" Changes,
    }
    Patch("patch", patch::PatchAction, patch::PatchAction) {
        AddFixture "add_fixture" Changes,
        AddFixtures "add_fixtures" Changes,
        RemoveFixture "remove_fixture" Destroys,
        SetAddresses "set_addresses" Changes,
        SetType "set_type" Changes,
        RenumberFixture "renumber_fixture" Changes,
        SetName "set_name" Changes,
        SetLabel "set_label" Changes,
        SetGel "set_gel" Changes,
        SetCell "set_cell" Changes,
        SetTags "set_tags" Changes,
        SetPlacement "set_placement" Changes,
        AddFixtureGroup "add_fixture_group" Changes,
        SetFixtureGroup "set_fixture_group" Changes,
        RenameFixtureGroup "rename_fixture_group" Changes,
        RemoveFixtureGroup "remove_fixture_group" Destroys,
        MoveFixtureGroup "move_fixture_group" Changes,
        SetFocusPoint "set_focus_point" Changes,
        RemoveFocusPoint "remove_focus_point" Destroys,
        SetVenue "set_venue" Changes,
        SetBindings "set_bindings" Changes,
    }
    Show("show", show::ShowAction, show::ShowAction) {
        RenameShow "rename_show" Changes,
        SetProfile "set_profile" Changes,
        SetShowVenue "set_show_venue" Changes,
        AddList "add_list" Changes,
        RemoveList "remove_list" Destroys,
        RenameList "rename_list" Changes,
        SetListPlayback "set_list_playback" Changes,
        SetTriggers "set_triggers" Changes,
        AddCue "add_cue" Changes,
        MoveCue "move_cue" Changes,
        DeleteCue "delete_cue" Destroys,
        CopyCue "copy_cue" Changes,
        RenumberCues "renumber_cues" Changes,
        SetCueName "set_cue_name" Changes,
        SetCueNumber "set_cue_number" Changes,
        SetCueNote "set_cue_note" Changes,
        SetCueAppearance "set_cue_appearance" Changes,
        SetTiming "set_timing" Changes,
        SetTrigger "set_trigger" Changes,
        SetPosition "set_position" Changes,
        SetMoveInBlack "set_move_in_black" Changes,
        SetTracking "set_tracking" Changes,
        SetRelease "set_release" Changes,
        SetCommands "set_commands" Changes,
        SetValues "set_values" Changes,
        Record "record" Changes,
        AddPart "add_part" Changes,
        ReplacePart "replace_part" Changes,
        RemovePart "remove_part" Destroys,
        SetEffectParam "set_effect_param" Changes,
        ReplaceCues "replace_cues" Destroys,
        SetLibrary "set_library" Changes,
    }
    LightingItem("lighting_item", lighting_item::LightingItemAction, lighting_item::LightingItemAction) {
        EditLighting "edit_lighting" Changes,
        GroupClips "group_clips" Changes,
    }
    Recorder("recorder", recording::RecorderAction, recording::RecorderAction) {
        StartRecording "start_recording" Changes,
        RecordAnyway "record_anyway" Changes,
        StopRecording "stop_recording" Changes,
        RestartRecording "restart_recording" Destroys,
        ToggleRecording "toggle_recording" Changes,
        CaptureRecent "capture_recent" Changes,
    }
    Grouped("grouped", project::Gesture, project::Gesture) {
        Gang "gang" Changes,
    }
    Edit("edit", editing::EditRequest, editing::EditRequest) {
        SetUpKit "set_up_kit" Changes,
        SetUpLanes "set_up_lanes" Changes,
        MarkKinds "mark_kinds" Changes,
        Detect "detect" Changes,
        AddSnappedEvent "add_snapped_event" Changes,
        MoveMarker "move_event_marker" Changes,
        Apply "apply" Changes,
        Fix "fix" Changes,
        Plan "plan" Changes,
        QuantizeEvents "quantize_events" Changes,
        Requantize "requantize" Changes,
        Revert "revert" Changes,
        Place "place" Changes,
        Stretch "stretch" Changes,
        Delete "delete" Destroys,
        RemoveSpan "remove_span" Destroys,
        FillGaps "fill_gaps" Changes,
        PutBack "put_back" Changes,
        LockInPlace "lock_in_place" Changes,
        Level "level" Changes,
        SetStrength "set_strength" Changes,
        FindZones "find_zones" Changes,
        GridFromNotes "grid_from_notes" Changes,
        EventsToNotes "events_to_notes" Changes,
        KeyFromEvents "key_from_events" Changes,
        RenewIds "renew_ids" Changes,
        Bench "bench" Changes,
    }
    Arrange("arrange", item_editing::ArrangeRequest, item_editing::ArrangeRequest) {
        SplitItems "split_items" Changes,
        TrimItems "trim_items" Changes,
        NudgeItems "nudge_items" Changes,
        SlipItems "slip_items" Changes,
        DuplicateItems "duplicate_items" Changes,
        CopyItems "copy_items" Changes,
        PasteItems "paste_items" Changes,
        RemoveItems "remove_items" Destroys,
        InsertTime "insert_time" Changes,
        CrossfadeItems "crossfade_items" Changes,
        FadeItems "fade_items" Changes,
        GlueItems "glue_items" Changes,
        PrintEffects "print_effects" Changes,
        JoinPieces "join_pieces" Changes,
        CloseGaps "close_gaps" Changes,
        ChangeGain "change_gain" Changes,
        SetGain "set_gain" Changes,
        ReverseItems "reverse_items" Changes,
        RestoreItems "restore_items" Changes,
        NormalizeItems "normalize_items" Changes,
        SplitAtAttacks "split_at_attacks" Changes,
        StripSilence "strip_silence" Changes,
        CleanUp "clean_up" Changes,
        Tighten "tighten" Changes,
        PinSound "pin_sound" Changes,
        UnpinSound "unpin_sound" Changes,
        ConformToTempo "conform_to_tempo" Changes,
    }
    ArrangeRead("arrange_read", item_editing::ArrangeQuery, item_editing::ArrangeQuery) {
        PreviewEdit "preview_edit" Reads,
        ZeroCrossing "zero_crossing" Reads,
        ItemLevels "item_levels" Reads,
        NextAttack "next_attack" Reads,
    }
    EditRead("edit_read", editing::EditQuery, editing::EditQuery) {
        Events "events" Reads,
        Explain "explain" Reads,
        Audit "audit" Reads,
        Bars "bars" Reads,
        Slices "slices" Reads,
        Review "review" Reads,
        Compare "compare" Reads,
        Groove "groove" Reads,
        NotesInStep "notes_in_step" Reads,
        NoteMap "note_map" Reads,
        Fundamental "fundamental" Reads,
        Settings "settings" Reads,
        DetectSettings "detect_settings" Reads,
        Zones "zones" Reads,
        ChangeList "change_list" Reads,
        Scope "scope" Reads,
        WrittenNotes "written_notes" Reads,
        Judge "judge" Reads,
        NoHit "no_hit" Reads,
        MovedClips "moved_clips" Reads,
        Preview "preview" Reads,
    }
    History("history", project::HistoryAction, project::HistoryAction) {
        Undo "undo" Changes,
        Redo "redo" Changes,
    }
    Revert("revert", project::RevertAction, project::RevertAction) {
        RevertStep "revert_step" Changes,
    }
    Timeline("timeline", timeline::TimelineAction, timeline::TimelineAction) {
        SetEditCursor "set_edit_cursor" Changes,
        SetTimeSelection "set_time_selection" Changes,
        MarkLoopRange "mark_loop_range" Changes,
        SelectTracks "select_tracks" Changes,
        SelectEnvelopePoints "select_envelope_points" Changes,
        SelectItems "select_items" Changes,
        SetRazor "set_razor" Changes,
        ClearRazor "clear_razor" Changes,
        SelectMarks "select_marks" Changes,
        ClearSelection "clear_selection" Changes,
        SetZoom "set_zoom" Changes,
        ZoomAround "zoom_around" Changes,
        ScrollTo "scroll_to" Changes,
        ScrollTracks "scroll_tracks" Changes,
        SetRows "set_rows" Changes,
        SetTrackFilter "set_track_filter" Changes,
        ShowTakesFrom "show_takes_from" Changes,
        ConfirmTrackRemoval "confirm_track_removal" Changes,
        ApplyTrackView "apply_track_view" Changes,
        FoldTrack "fold_track" Changes,
        SetTrackHeight "set_track_height" Changes,
        ShowLanes "show_lanes" Changes,
        SplitKinds "split_kinds" Changes,
        CycleRipple "cycle_ripple" Changes,
        SetSnap "set_snap" Changes,
        SetGroupFollow "set_group_follow" Changes,
        SetGrid "set_grid" Changes,
        SetRulers "set_rulers" Changes,
        ShowMarkLane "show_mark_lane" Changes,
        SetClock "set_clock" Changes,
        ShowOverview "show_overview" Changes,
        SetSnapRelative "set_snap_relative" Changes,
        SetSnapTargets "set_snap_targets" Changes,
        SetFollow "set_follow" Changes,
        SetFollowMode "set_follow_mode" Changes,
        SetConcertPitch "set_concert_pitch" Changes,
        ShowMaster "show_master" Changes,
        ShowAllAutomation "show_all_automation" Changes,
        ShowLastTouched "show_last_touched" Changes,
        EditAutomationItem "edit_automation_item" Changes,
        CopyEnvelopePoints "copy_envelope_points" Changes,
        PasteEnvelopePoints "paste_envelope_points" Changes,
    }
    Chart("chart", chart::ChartAction, chart::ChartAction) {
        SetChord "set_chord" Changes,
        SetRest "set_rest" Changes,
        CarryOver "carry_over" Changes,
        SetPush "set_push" Changes,
        AddBar "add_bar" Changes,
        InsertBars "insert_bars" Changes,
        RemoveBar "remove_bar" Destroys,
        SetPickup "set_pickup" Changes,
        RemoveBars "remove_bars" Destroys,
        NameSection "name_section" Changes,
        MoveSection "move_section" Changes,
        SetKey "set_key" Changes,
        TransposeChart "transpose_chart" Changes,
        TransposeChartTo "transpose_chart_to" Changes,
        SetLyric "set_lyric" Changes,
        SetSyllables "set_syllables" Changes,
        SetBarMark "set_bar_mark" Changes,
        WriteBars "write_bars" Changes,
        SetChartText "set_chart_text" Changes,
        SetCue "set_cue" Changes,
        SetArticulation "set_articulation" Changes,
        AddSection "add_section" Changes,
        SetHeader "set_header" Changes,
    }
    // What the mixer shows (`mixer::MixerViewAction`): where its strips are
    // scrolled. A window's own.
    MixerView("mixer_view", mixer::MixerViewAction, mixer::MixerViewAction) {
        ScrollMixer "scroll_mixer" Changes,
        ScrollMixerTo "scroll_mixer_to" Changes,
        PrintPath "print_path" Changes,
        MixVersions "mix_versions" Changes,
        CompareInserts "compare_inserts" Changes,
        ShowOnly "show_only" Changes,
        ResetLoudness "reset_loudness" Changes,
    }
    // The 3D stage's camera (`lights::StageCameraAction`): what a key bound
    // in the keymap's `stage` context asks of the stage shown. A window's own.
    StageCamera("stage_camera", lights::StageCameraAction, lights::StageCameraAction) {
        RecallCamera "recall_camera" Changes,
        CameraBack "camera_back" Changes,
        SaveCamera "save_camera" Changes,
        ToggleFollowCuts "toggle_follow_cuts" Changes,
    }
    // The chart shown's own (`chart::ChartViewAction`): what a key bound in
    // the keymap's `chart` context asks of it. A window's own.
    ChartView("chart_view", chart::ChartViewAction, chart::ChartViewAction) {
        NoteInputByName "note_input_by_name" Changes,
        NoteInputByDuration "note_input_by_duration" Changes,
        NoteInputViaSyntax "note_input_via_syntax" Changes,
        NoteInputByDegree "note_input_by_degree" Changes,
        EnterDegree "enter_degree" Changes,
        ChooseLength "choose_length" Changes,
        LeaveChartInput "leave_chart_input" Changes,
        StepChart "step_chart" Changes,
        StepChartBar "step_chart_bar" Changes,
        ExtendChartSelection "extend_chart_selection" Changes,
        ExtendChartSelectionBar "extend_chart_selection_bar" Changes,
        ExtendChartToFirst "extend_chart_to_first" Changes,
        ExtendChartToLast "extend_chart_to_last" Changes,
        SelectWholeChart "select_whole_chart" Changes,
        SelectWholeChord "select_whole_chord" Changes,
        SelectSimilarNotes "select_similar_notes" Changes,
        SelectSimilarInRange "select_similar_in_range" Changes,
        ChartToFirst "chart_to_first" Changes,
        ChartToLast "chart_to_last" Changes,
        StepPitch "step_pitch" Changes,
        StepOctave "step_octave" Changes,
        StepDiatonic "step_diatonic" Changes,
        StepQuality "step_quality" Changes,
        RespellNote "respell_note" Changes,
        ChartDigit "chart_digit" Changes,
        SetVoice "set_voice" Changes,
        ExchangeVoices "exchange_voices" Changes,
        AddInterval "add_interval" Changes,
        RepeatNote "repeat_note" Changes,
        ChartCopy "chart_copy" Changes,
        ChartCut "chart_cut" Changes,
        ChartPaste "chart_paste" Changes,
        ChartPasteHalf "chart_paste_half" Changes,
        ChartPasteDouble "chart_paste_double" Changes,
        ChartSwap "chart_swap" Changes,
        EnterPitch "enter_pitch" Changes,
        InsertNote "insert_note" Changes,
        ToggleSlur "toggle_slur" Changes,
        ToggleBeam "toggle_beam" Changes,
        ToggleTenuto "toggle_tenuto" Changes,
        ToggleNoteMark "toggle_note_mark" Changes,
        AddGraceNote "add_grace_note" Changes,
        FlipStem "flip_stem" Changes,
        ToggleRepitch "toggle_repitch" Changes,
        MakeTuplet "make_tuplet" Changes,
        ToggleDot "toggle_dot" Changes,
        DoubleDuration "double_duration" Changes,
        HalveDuration "halve_duration" Changes,
        LengthenNote "lengthen_note" Changes,
        ShortenNote "shorten_note" Changes,
        SetAccidental "set_accidental" Changes,
        EnterRest "enter_rest" Changes,
        EnterSpace "enter_space" Changes,
        ToggleTie "toggle_tie" Changes,
        ChartDelete "chart_delete" Destroys,
        ChartRemoveBar "chart_remove_bar" Destroys,
        ChartLetter "chart_letter" Changes,
        AddToChord "add_to_chord" Changes,
        SwitchNoteTarget "switch_note_target" Changes,
        TypeChord "type_chord" Changes,
        TypeKeyChange "type_key_change" Changes,
        TypeWords "type_words" Changes,
        TypeCue "type_cue" Changes,
        TypeFrets "type_frets" Changes,
        TypeDynamic "type_dynamic" Changes,
        ToggleChordMark "toggle_chord_mark" Changes,
        ToggleSpelling "toggle_spelling" Changes,
        RegroupRhythms "regroup_rhythms" Changes,
        ExtendToNextNote "extend_to_next_note" Changes,
        TogglePush "toggle_push" Changes,
        InsertBar "insert_bar" Changes,
        InsertBarBefore "insert_bar_before" Changes,
        RenameSection "rename_section" Changes,
    }
    MidiItem("midi_item", midi_item::MidiItemAction, midi_item::MidiItemAction) {
        AddNotes "add_notes" Changes,
        RemoveNotes "remove_notes" Destroys,
        SetNote "set_note" Changes,
        MoveNotes "move_notes" Changes,
        CopyNotes "copy_notes" Changes,
        ResizeNote "resize_note" Changes,
        TransposeNotes "transpose_notes" Changes,
        TransposeNotesByInterval "transpose_notes_by_interval" Changes,
        SetVelocity "set_velocity" Changes,
        NudgeVelocity "nudge_velocity" Changes,
        RampVelocity "ramp_velocity" Changes,
        ScaleVelocity "scale_velocity" Changes,
        SetNotesMuted "set_notes_muted" Changes,
        SetNotesChannel "set_notes_channel" Changes,
        RemapChannel "remap_channel" Changes,
        Quantize "quantize" Changes,
        Humanize "humanize" Changes,
        Legato "legato" Changes,
        SplitNote "split_note" Changes,
        JoinNotes "join_notes" Changes,
        AddEvents "add_events" Changes,
        RemoveEvents "remove_events" Destroys,
        SetEvent "set_event" Changes,
        MoveEvents "move_events" Changes,
        DrawExpression "draw_expression" Changes,
        PlaceNotes "place_notes" Changes,
        DrawLane "draw_lane" Changes,
        RampLane "ramp_lane" Changes,
        ScaleLane "scale_lane" Changes,
        EraseLane "erase_lane" Destroys,
        SetNoteSpelling "set_note_spelling" Changes,
        RespellNotes "respell_notes" Changes,
        ClearNoteSpelling "clear_note_spelling" Changes,
        SetNoteNotation "set_note_notation" Changes,
        AddNoteNotation "add_note_notation" Changes,
        ClearNoteNotation "clear_note_notation" Destroys,
        SetContentLength "set_content_length" Changes,
        JoinItems "join_items" Changes,
        QuantizeTo "quantize_to" Changes,
        QuantizeToGroove "quantize_to_groove" Changes,
        StretchNotes "stretch_notes" Changes,
        SetNoteLength "set_note_length" Changes,
        NudgeNoteLength "nudge_note_length" Changes,
        ScaleNoteLength "scale_note_length" Changes,
        TrimOverlaps "trim_overlaps" Changes,
        FixLengthsToGrid "fix_lengths_to_grid" Changes,
        StrumChords "strum_chords" Changes,
        InvertNotes "invert_notes" Changes,
        ReversePitches "reverse_pitches" Changes,
        RetrogradeNotes "retrograde_notes" Changes,
        TransposeInKey "transpose_in_key" Changes,
        SnapToScale "snap_to_scale" Changes,
        AddChordTones "add_chord_tones" Changes,
        InvertChords "invert_chords" Changes,
        SpreadVoicing "spread_voicing" Changes,
        LimitVelocity "limit_velocity" Changes,
        CurveVelocity "curve_velocity" Changes,
        AccentGrid "accent_grid" Changes,
        SplitNotesAt "split_notes_at" Changes,
        SplitNotesAtGrid "split_notes_at_grid" Changes,
        GlueNotes "glue_notes" Changes,
        RemoveDuplicateNotes "remove_duplicate_notes" Destroys,
        RestorePlayed "restore_played" Changes,
        ForgetPlayed "forget_played" Changes,
        SetNotesVoice "set_notes_voice" Changes,
        SetNotesStaff "set_notes_staff" Changes,
        SetNotesWritten "set_notes_written" Changes,
        MarkNotes "mark_notes" Changes,
        Transform "transform" Changes,
        EditItems "edit_items" Changes,
        MoveNotesToItem "move_notes_to_item" Changes,
    }
    VideoItem("video_item", video_item::VideoItemAction, video_item::VideoItemAction) {
        SetVideoSource "set_video_source" Changes,
        MoveVideo "move_video" Changes,
        TrimVideo "trim_video" Changes,
        SlipVideo "slip_video" Changes,
        SplitVideo "split_video" Changes,
        SetVideoRate "set_video_rate" Changes,
        SetVideoFades "set_video_fades" Changes,
        SetOpacity "set_opacity" Changes,
        SetCrop "set_crop" Changes,
        SetFit "set_fit" Changes,
        SetOrientation "set_orientation" Changes,
        LinkAudio "link_audio" Changes,
        UnlinkAudio "unlink_audio" Changes,
    }
    VideoCapture("video_capture", video_item::RecordAction, video_item::RecordAction) {
        ArmVideoCapture "arm_video_capture" Changes,
        DisarmVideoCapture "disarm_video_capture" Changes,
        StartVideoCapture "start_video_capture" Changes,
        RealignVideoCapture "realign_video_capture" Changes,
        StopVideoCapture "stop_video_capture" Changes,
    }
    Timebase("timebase", timebase::TimebaseAction, timebase::TimebaseAction) {
        SetProjectTimebase "set_project_timebase" Changes,
        SetTrackTimebase "set_track_timebase" Changes,
    }
    AudioItem("audio_item", audio_item::AudioItemAction, audio_item::AudioItemAction) {
        SetSource "set_source" Changes,
        SetItemGain "set_item_gain" Changes,
        SetChannelMode "set_channel_mode" Changes,
        SetItemPolarity "set_item_polarity" Changes,
        SetStretchMode "set_stretch_mode" Changes,
        Relink "relink" Changes,
    }
    // The notes sung in an audio item's take, and what's asked of each.
    Tuning("tuning", vocal_tuning::TuningAction, vocal_tuning::TuningAction) {
        SetTunedNotes "set_tuned_notes" Changes,
        MoveTunedNotes "move_tuned_notes" Changes,
        SetTunedPitch "set_tuned_pitch" Changes,
        SnapTunedNotes "snap_tuned_notes" Changes,
        SetTunedDrift "set_tuned_drift" Changes,
        SetTunedVibrato "set_tuned_vibrato" Changes,
        SetTunedFormant "set_tuned_formant" Changes,
        SetTunedTransition "set_tuned_transition" Changes,
        SetTunedGain "set_tuned_gain" Changes,
        SetTunedTime "set_tuned_time" Changes,
        SplitTunedNote "split_tuned_note" Changes,
        JoinTunedNotes "join_tuned_notes" Changes,
        ResetTunedNotes "reset_tuned_notes" Changes,
        BypassTuning "bypass_tuning" Changes,
        ClearTuning "clear_tuning" Destroys,
    }
    // What needs the take heard: its notes found, it written to a file.
    Tuner("tuner", vocal_tuning::TuningRequest, vocal_tuning::TuningRequest) {
        AnalyseTakes "analyse_takes" Changes,
        RenderTunedTake "render_tuned_take" Changes,
    }
    TuningRead("tuning_read", vocal_tuning::TuningQuery, vocal_tuning::TuningQuery) {
        ListTunedNotes "list_tuned_notes" Reads,
        ProposeTuning "propose_tuning" Reads,
        MeasureTuning "measure_tuning" Reads,
        GetSungCurve "get_sung_curve" Reads,
    }
    MidiSelection("midi_selection", midi_selection::SelectionAction, midi_selection::SelectionAction) {
        SelectNotes "select_notes" Changes,
        SelectWhere "select_where" Changes,
        SelectSimilar "select_similar" Changes,
        InvertSelection "invert_selection" Changes,
        SelectBeside "select_beside" Changes,
        SelectEvents "select_events" Changes,
        SelectEventsWhere "select_events_where" Changes,
        SelectNone "select_none" Changes,
    }
    Session("session", session::SessionAction, session::SessionAction) {
        Join "join" Changes,
        Leave "leave" Changes,
        SetPresence "set_presence" Changes,
        Claim "claim" Changes,
        ReleaseClaim "release_claim" Changes,
        BreakClaim "break_claim" Changes,
        Follow "follow" Changes,
        Gather "gather" Changes,
        SetRole "set_role" Changes,
        Seat "seat" Changes,
        Rename "rename" Changes,
        SetTogether "set_together" Changes,
    }
    Sync("sync", sync::SyncAction, sync::SyncAction) {
        Lock "lock" Changes,
        Unlock "unlock" Changes,
    }
    Connection("connection", carrier::ConnectionAction, carrier::ConnectionAction) {
        Share "share" Changes,
        Connect "connect" Changes,
        Disconnect "disconnect" Changes,
    }
    TransportLink("transport_link", transport_link::LinkAction, transport_link::LinkAction) {
        FollowClock "follow_clock" Changes,
        LeadClock "lead_clock" Changes,
        FreeClock "free_clock" Changes,
        SetClockOffset "set_clock_offset" Changes,
        SetFollowOffset "set_follow_offset" Changes,
        SetFrameRate "set_frame_rate" Changes,
        SetArrangement "set_arrangement" Changes,
        ControlRemote "control_remote" Changes,
        SetRole "set_link_role" Changes,
        SetMode "set_link_mode" Changes,
        Detach "detach" Changes,
        Attach "attach" Changes,
        ConnectAbleton "connect_ableton" Changes,
        FindAbleton "find_ableton" Reads,
    }
    KeyBindings("key_bindings", key_bindings::KeyAction, key_bindings::KeyAction) {
        SetReaperKeys "set_reaper_keys" Changes,
        AddProfile "add_profile" Changes,
        RemoveProfile "remove_profile" Changes,
        UseProfile "use_profile" Changes,
        BindKeys "bind_keys" Changes,
        UnbindKeys "unbind_keys" Changes,
        Bind "bind" Changes,
        Unbind "unbind" Changes,
        Reset "reset" Changes,
        ResetAll "reset_all" Changes,
        List "list" Reads,
        ForAction "for_action" Reads,
        Conflicts "conflicts" Reads,
        BindMouse "bind_mouse" Changes,
        UnbindMouse "unbind_mouse" Changes,
        ResetMouse "reset_mouse" Changes,
        ListMouse "list_mouse" Reads,
    }
    Macros("macros", macros::MacroAction, macros::MacroAction) {
        ListMacros "list_macros" Reads,
        SaveMacro "save_macro" Changes,
        DeleteMacro "delete_macro" Destroys,
        RunMacro "run_macro" Changes,
        RecordMacro "record_macro" Changes,
        ExportMacro "export_macro" Changes,
        ImportMacro "import_macro" Changes,
        ReviewMacro "review_macro" Changes,
    }
    ControlSurface("control_surface", control_surface::SurfaceAction, control_surface::SurfaceAction) {
        AddSurface "add_surface" Changes,
        RemoveSurface "remove_surface" Changes,
        MapControl "map_control" Changes,
        SetGuard "set_guard" Changes,
        UnmapControl "unmap_control" Changes,
        BankSurface "bank_surface" Changes,
        GoToZone "go_to_zone" Changes,
        SetFlip "set_flip" Changes,
        LearnControl "learn_control" Changes,
        CancelLearn "cancel_learn" Changes,
        HearControl "hear_control" Changes,
    }
    MidiDevice("midi_device", midi_device::MidiDeviceAction, midi_device::MidiDeviceAction) {
        EnableInput "enable_input" Changes,
        SetInputChannels "set_input_channels" Changes,
        MapInputChannel "map_input_channel" Changes,
        SetInputSync "set_input_sync" Changes,
        EnableOutput "enable_output" Changes,
        SetOutputSync "set_output_sync" Changes,
        SetPatchLead "set_patch_lead" Changes,
        VirtualNote "virtual_note" Changes,
        VirtualControl "virtual_control" Changes,
        VirtualBend "virtual_bend" Changes,
    }
    // Heard while editing: live, never in the project.
    MidiAudition("midi_audition", midi_audition::MidiAuditionAction, midi_audition::MidiAuditionAction) {
        HearNotes "hear_notes" Changes,
        SoloItems "solo_items" Changes,
    }
    PluginHost("plugin_host", plugin_host::InstanceAction, plugin_host::InstanceAction) {
        Activate "activate" Changes,
        Deactivate "deactivate" Changes,
        StartProcessing "start_processing" Changes,
        StopProcessing "stop_processing" Changes,
    }
    SetPlayback("set_playback", set_playback::SetAction, set_playback::SetAction) {
        PlaySong "play_song" Changes,
        StopSong "stop_song" Changes,
        QueueSong "queue_song" Changes,
        Unqueue "unqueue" Changes,
        PrepareSong "prepare_song" Changes,
        ReleaseSong "release_song" Changes,
        SetMemoryBudget "set_memory_budget" Changes,
    }
    // What happened in the show, written down as it goes.
    ShowLog("show_log", show_log::ShowLogAction, show_log::ShowLogAction) {
        StartLog "start_log" Changes,
        StopLog "stop_log" Changes,
    }
    // No edits and no background work while the show is on.
    ShowMode("show_mode", show_mode::ShowModeAction, show_mode::ShowModeAction) {
        EnterShow "enter_show" Changes,
        LeaveShow "leave_show" Changes,
        StartListening "start_listening" Changes,
        StopListening "stop_listening" Changes,
        CheckShow "check_show" Changes,
    }
    // The whole show recorded, whatever song is open.
    ShowRecording("show_recording", show_recording::ShowRecordingAction, show_recording::ShowRecordingAction) {
        StartShowRecording "start_show_recording" Changes,
        StopShowRecording "stop_show_recording" Changes,
        SetInputs "set_inputs" Changes,
        SetPrints "set_prints" Changes,
        SetWithShow "set_with_show" Changes,
        DropMarker "drop_marker" Changes,
    }
    // This computer standing by for the one a show runs on.
    Standby("standby", standby::StandbyAction, standby::StandbyAction) {
        StandBy "stand_by" Changes,
        StandAlone "stand_alone" Changes,
        TakeOver "take_over" Changes,
        GiveBack "give_back" Changes,
        SetPolicy "set_policy" Changes,
    }
    // The music director's cue line, on every screen.
    Call("call", call::CallAction, call::CallAction) {
        Say "say" Changes,
        Clear "clear" Changes,
        SetSpoken "set_spoken" Changes,
    }
    // Each player's own click, on the outputs only they hear.
    PlayerClick("player_click", player_click::ClickAction, player_click::ClickAction) {
        SetPlayersClick "set_players_click" Changes,
    }
    SetlistLighting("setlist_lighting", setlist::SetlistLighting, setlist::SetlistLighting) {
        CopyToSet "copy_to_set" Changes,
    }
    Setlist("setlist", setlist::SetlistAction, setlist::SetlistAction) {
        CreateSetlist "create_setlist" Changes,
        RenameSetlist "rename_setlist" Changes,
        SetDetails "set_details" Changes,
        ChangeDetails "change_details" Changes,
        DeleteSetlist "delete_setlist" Destroys,
        DuplicateSetlist "duplicate_setlist" Changes,
        AddEntry "add_entry" Changes,
        AddReferenceSong "add_reference_song" Changes,
        RemoveEntry "remove_entry" Destroys,
        MoveEntry "move_entry" Changes,
        SetEntryKey "set_entry_key" Changes,
        SetEntryArrangement "set_entry_arrangement" Changes,
        SetEntryTempo "set_entry_tempo" Changes,
        SetEntryHears "set_entry_hears" Changes,
        SetEntryRig "set_entry_rig" Changes,
        SetEntryShow "set_entry_show" Changes,
        SetEntryWords "set_entry_words" Changes,
        SetEntryCapo "set_entry_capo" Changes,
        SetEntryCountIn "set_entry_count_in" Changes,
        SetEntryStems "set_entry_stems" Changes,
        SetEntryPatches "set_entry_patches" Changes,
        SetEntryTimecode "set_entry_timecode" Changes,
        SetEntryPad "set_entry_pad" Changes,
        SetEntryMaster "set_entry_master" Changes,
        SetEntryNotes "set_entry_notes" Changes,
        SetEntryColour "set_entry_colour" Changes,
        SetEntryTransition "set_entry_transition" Changes,
        SetLineup "set_lineup" Changes,
        PutEvent "put_event" Changes,
        CreateOccurrence "create_occurrence" Changes,
        RemoveEvent "remove_event" Destroys,
        AddSlot "add_slot" Changes,
        RemoveSlot "remove_slot" Destroys,
        PlaceSetlist "place_setlist" Changes,
        UnplaceSetlist "unplace_setlist" Changes,
        SetCrew "set_crew" Changes,
        PutPerson "put_person" Changes,
        RemovePerson "remove_person" Destroys,
        PutTeam "put_team" Changes,
        RemoveTeam "remove_team" Destroys,
        PublishSetlist "publish_setlist" Changes,
    }
    Library("library", song::LibraryAction, song::LibraryAction) {
        PutSong "put_song" Changes,
        RemoveSong "remove_song" Destroys,
        SetArtist "set_artist" Changes,
        SetTags "set_song_tags" Changes,
        SetStage "set_song_stage" Changes,
    }
    Perform("perform", setlist::PerformAction, setlist::PerformAction) {
        OpenSetlist "open_setlist" Changes,
        CloseSetlist "close_setlist" Changes,
        PlaySetlist "play_setlist" Changes,
        StopSetlist "stop_setlist" Changes,
        NextSong "next_song" Changes,
        PreviousSong "previous_song" Changes,
        GoToSong "go_to_song" Changes,
        VampSection "vamp_section" Changes,
        ReleaseVamp "release_vamp" Changes,
        JumpToSection "jump_to_section" Changes,
        NextSection "next_section" Changes,
        PreviousSection "previous_section" Changes,
        RepeatSection "repeat_section" Changes,
        SkipSection "skip_section" Changes,
        StopSetAt "stop_set_at" Changes,
        CountIn "count_in" Changes,
        CancelQueued "cancel_queued" Changes,
        SetStemMute "set_stem_mute" Changes,
        SetStemLevel "set_stem_level" Changes,
        ResetStems "reset_stems" Changes,
        StartPad "start_pad" Changes,
        StopPad "stop_pad" Changes,
        SetPadLevel "set_pad_level" Changes,
        NudgeTempo "nudge_tempo" Changes,
        ResetTempo "reset_tempo" Changes,
        SetLive "set_live" Changes,
        Hear "hear" Changes,
    }
    Account("account", account::AccountAction, account::AccountAction) {
        SignIn "sign_in" Changes,
        SignOut "sign_out" Changes,
        SwitchOrganisation "switch_organisation" Changes,
        Refresh "refresh" Reads,
        CreateOrganisation "create_organisation" Changes,
        Invite "invite" Changes,
        JoinOrganisation "join_organisation" Changes,
        RemoveFromOrganisation "remove_from_organisation" Destroys,
    }
    TrackMarks("track_marks", marker::TrackMarkAction, marker::TrackMarkAction) {
        AddTrackMarker "add_track_marker" Changes,
        SetTrackMarkers "set_track_markers" Changes,
        AddTrackRegion "add_track_region" Changes,
        SetTrackRegionBounds "set_track_region_bounds" Changes,
        SetTrackRegionKind "set_track_region_kind" Changes,
        SetTrackRegionNote "set_track_region_note" Changes,
        SetTrackRegionOrigin "set_track_region_origin" Changes,
        RemoveTrackMarks "remove_track_marks" Destroys,
    }
    PointsOfInterest("points_of_interest", marker::PointOfInterestAction, marker::PointOfInterestAction) {
        AddPointOfInterest "add_point_of_interest" Changes,
        MovePointOfInterest "move_point_of_interest" Changes,
        SetPointOfInterestNote "set_point_of_interest_note" Changes,
        SetPointOfInterestDone "set_point_of_interest_done" Changes,
        RemovePointsOfInterest "remove_points_of_interest" Destroys,
        RemoveDonePointsOfInterest "remove_done_points_of_interest" Destroys,
    }
    // The comments on the mix, as the song keeps them; an agent uses `review`.
    Comments("comments", comment::CommentAction, comment::CommentAction) {
        AddComment "add_comment" Changes,
        EditComment "edit_comment" Changes,
        SetCommentDone "set_comment_done" Changes,
        RemoveComment "remove_comment" Destroys,
    }
    ScriptState("script_state", script_state::ScriptStateAction, script_state::ScriptStateAction) {
        SetScriptState "set_script_state" Changes,
        RemoveScriptState "remove_script_state" Destroys,
    }
    // The grid of tracks and scenes clips are launched from: what's in it…
    ClipGrid("clip_grid", clip_grid::ClipGridAction, clip_grid::ClipGridAction) {
        AddScene "add_scene" Changes,
        RenameScene "rename_scene" Changes,
        MoveScene "move_scene" Changes,
        RemoveScene "remove_scene" Destroys,
        SetClip "set_clip" Changes,
        RemoveClip "remove_clip" Destroys,
        SetClipFollow "set_clip_follow" Changes,
        SetQuantize "set_quantize" Changes,
    }
    // … and launching it.
    ClipLaunch("clip_launch", clip_grid::ClipLaunchAction, clip_grid::ClipLaunchAction) {
        LaunchClip "launch_clip" Changes,
        LaunchScene "launch_scene" Changes,
        StopTrack "stop_track" Changes,
        StopClips "stop_clips" Changes,
        BackToArrangement "back_to_arrangement" Changes,
        RecordClip "record_clip" Changes,
    }
    MixVariants("mix_variants", mix_variants::MixVariantAction, mix_variants::MixVariantAction) {
        CreateMixVariantGroup "create_mix_variant_group" Changes,
        AddMixVariant "add_mix_variant" Changes,
        SwitchMixVariant "switch_mix_variant" Changes,
        RateMixVariant "rate_mix_variant" Changes,
        SetMixVariantsBlind "set_mix_variants_blind" Changes,
        RevealMixVariants "reveal_mix_variants" Changes,
        SetMixVariantLoudness "set_mix_variant_loudness" Changes,
        UnmatchMixVariants "unmatch_mix_variants" Changes,
        KeepMixVariant "keep_mix_variant" Changes,
        EndMixVariants "end_mix_variants" Destroys,
        SetActiveMixVariantGroup "set_active_mix_variant_group" Changes,
        RestoreMixVariantGroup "restore_mix_variant_group" Changes,
    }
    CompHolds("comp_holds", project::CompHoldsAction => action, comping::CompHoldAction) {
        KeepCompStretch "keep_comp_stretch" Changes,
        ReleaseCompStretch "release_comp_stretch" Changes,
        SetMainTake "set_main_take" Changes,
    }
    SongKey("song_key", song_key::SongKeyAction, song_key::SongKeyAction) {
        SetKeyChange "set_key_change" Changes,
        RemoveKeyChange "remove_key_change" Changes,
        ChangeSongKey "change_song_key" Changes,
    }
    SongChart("song_chart", song_chart::SongChartAction, song_chart::SongChartAction) {
        SetChart "set_chart" Changes,
        SetDocument "set_chart_document" Changes,
        EditDocument "edit_chart_document" Changes,
        ClearChart "clear_chart" Destroys,
    }
    LightSafety("light_safety", light_safety::SafetyAction, light_safety::SafetyAction) {
        SetStrobe "set_strobe" Changes,
        SetProtected "set_protected" Changes,
        SetMovement "set_movement" Changes,
        SetOnStop "set_on_stop" Changes,
        SetOnStopKeepsHeads "set_on_stop_keeps_heads" Changes,
        Panic "panic" Changes,
        ClearPanic "clear_panic" Changes,
        SetVenueCeiling "set_venue_ceiling" Changes,
    }
    EffectLibrary("effect_library", effect_library::EffectLibraryAction, effect_library::EffectLibraryAction) {
        ListEffectFiles "list_effect_files" Reads,
        ReadEffectFile "read_effect_file" Reads,
        CreateEffectFile "create_effect_file" Changes,
        UpdateEffectFile "update_effect_file" Changes,
        ListMatricksPresets "list_matricks_presets" Reads,
        ReadMatricksPreset "read_matricks_preset" Reads,
        CreateMatricksPreset "create_matricks_preset" Changes,
        UpdateMatricksPreset "update_matricks_preset" Changes,
    }
    LightingDeclared("lighting_declared", show::DeclaredAction, show::DeclaredAction) {
        Declare "declare" Changes,
        Undeclare "undeclare" Destroys,
    }
    SeekPreroll("seek_preroll", project::SeekPrerollAction, project::SeekPrerollAction) {
        SetForPlayback "set_for_playback" Changes,
        SetForLiveInput "set_for_live_input" Changes,
        SetLength "set_length" Changes,
    }
    MidiChase("midi_chase", midi_item::ChaseAction, midi_item::ChaseAction) {
        SetMidiChase "set_midi_chase" Changes,
    }
    SongTracks("song_tracks", project::SongTracksAction, project::SongTracksAction) {
        UseGoldenTemplate "use_golden_template" Changes,
        UseNoTemplate "use_no_template" Changes,
        UseTemplate "use_template" Changes,
    }
    Palette("palette", palette::PaletteAction, palette::PaletteAction) {
        AddPalette "add_palette" Changes,
        ReplacePalette "replace_palette" Changes,
        RenamePalette "rename_palette" Changes,
        RemovePalette "remove_palette" Destroys,
        SetPaletteMeta "set_palette_meta" Changes,
        AddScheme "add_scheme" Changes,
        SetSchemeSlot "set_scheme_slot" Changes,
        RemoveScheme "remove_scheme" Destroys,
        SetScheme "set_scheme" Changes,
    }
    Desk("desk", playback::DeskAction, playback::DeskAction) {
        AddColumn "add_column" Changes,
        SetColumn "set_column" Changes,
        RemoveColumn "remove_column" Destroys,
        MoveColumn "move_column" Changes,
        AddDeskEntry "add_desk_entry" Changes,
        SetDeskEntry "set_desk_entry" Changes,
        RemoveDeskEntry "remove_desk_entry" Destroys,
        MoveDeskEntry "move_desk_entry" Changes,
        AddLook "add_look" Changes,
        RenameLook "rename_look" Changes,
        RemoveLook "remove_look" Destroys,
        RecordLookCell "record_look_cell" Changes,
        ClearLookCell "clear_look_cell" Destroys,
        SetEnergies "set_energies" Changes,
        SetLiveFx "set_live_fx" Changes,
        SetLookFx "set_look_fx" Changes,
        SetEffectTags "set_effect_tags" Changes,
        SetColourPresets "set_colour_presets" Changes,
        SetLookSteps "set_look_steps" Changes,
        SetIgnitionPlan "set_ignition_plan" Changes,
        SetIgnitionCues "set_ignition_cues" Changes,
    }
    VocalLeveling("vocal_leveling", vocal_leveling::LevelerAction, vocal_leveling::LevelerAction) {
        SetLeveledItem "set_leveled_item" Changes,
        RemoveLeveledItem "remove_leveled_item" Destroys,
        SetLevelerStage "set_leveler_stage" Changes,
        SetLevelerExpanded "set_leveler_expanded" Changes,
        RemoveLeveler "remove_leveler" Destroys,
    }
    AutomationItems("automation_items", automation::AutomationItemAction, automation::AutomationItemAction) {
        AddPool "add_pool" Changes,
        SetPoolPoints "set_pool_points" Changes,
        SetPoolLength "set_pool_length" Changes,
        RemovePool "remove_pool" Destroys,
        AddAutomationItem "add_automation_item" Changes,
        MoveAutomationItem "move_automation_item" Changes,
        SetAutomationItemBounds "set_automation_item_bounds" Changes,
        SetAutomationItemLoops "set_automation_item_loops" Changes,
        RemoveAutomationItem "remove_automation_item" Destroys,
        GeneratePool "generate_pool" Changes,
        SetAutomationItemRate "set_automation_item_rate" Changes,
        SetAutomationItemLevel "set_automation_item_level" Changes,
        SetAutomationItemCombine "set_automation_item_combine" Changes,
        SetAutomationItemMuted "set_automation_item_muted" Changes,
        SplitAutomationItem "split_automation_item" Changes,
        DuplicateAutomationItem "duplicate_automation_item" Changes,
        Unpool "unpool" Changes,
        MoveAutomationItemToEnvelope "move_automation_item_to_envelope" Changes,
    }
    LiveTracks("live_tracks", render_ahead::LiveTrackAction, render_ahead::LiveTrackAction) {
        SetTrackRenderLive "set_track_render_live" Changes,
    }
    NoteMap("note_map", note_map::NoteMapAction, note_map::NoteMapAction) {
        SetNoteNames "set_note_names" Changes,
        ClearNoteNames "clear_note_names" Destroys,
        AddNoteName "add_note_name" Changes,
        SetNoteName "set_note_name" Changes,
        MoveNoteName "move_note_name" Changes,
        RemoveNoteName "remove_note_name" Destroys,
    }
    Effects("effects", effect_chains::EffectsAction => action, signal::ChainAction) {
        AddBlock "add_block" Changes,
        RemoveBlock "remove_block" Destroys,
        MoveBlock "move_block" Changes,
        ReplaceBlock "replace_block" Changes,
        RenameBlock "rename_block" Changes,
        BypassBlock "bypass_block" Changes,
        SetBlockUnloaded "set_block_unloaded" Changes,
        SetBlockWet "set_block_wet" Changes,
        SetModulation "set_modulation" Changes,
        RemoveModulation "remove_modulation" Changes,
        SetBlockAlgorithm "set_block_algorithm" Changes,
        SetBlockFace "set_block_face" Changes,
        SetBlockParameter "set_block_parameter" Changes,
        ResetBlockParameter "reset_block_parameter" Changes,
        SetBlockState "set_block_state" Changes,
        EditBlock "edit_block" Changes,
        SetBlockKey "set_block_key" Changes,
        SetBlockAsset "set_block_asset" Changes,
        SetBlockText "set_block_text" Changes,
        SetBlockPhase "set_block_phase" Changes,
        SetBlockAnalysis "set_block_analysis" Changes,
        MarkAnalysisStale "mark_analysis_stale" Changes,
        CreateModule "create_module" Changes,
        SetBlockModule "set_block_module" Changes,
        UngroupModule "ungroup_module" Changes,
        RemoveModule "remove_module" Destroys,
        RenameModule "rename_module" Changes,
        BypassModule "bypass_module" Changes,
        MoveModule "move_module" Changes,
        AddLayer "add_layer" Changes,
        RemoveLayer "remove_layer" Destroys,
        RenameLayer "rename_layer" Changes,
        MoveLayer "move_layer" Changes,
        SetLayerGain "set_layer_gain" Changes,
        MuteLayer "mute_layer" Changes,
        SetLayerForm "set_layer_form" Changes,
        SetLayerOutput "set_layer_output" Changes,
        AddLayerSend "add_layer_send" Changes,
        RemoveLayerSend "remove_layer_send" Destroys,
        SetLayerTrigger "set_layer_trigger" Changes,
        SetLayerNotes "set_layer_notes" Changes,
        BypassPhase "bypass_phase" Changes,
        SetPhaseMakeup "set_phase_makeup" Changes,
        BypassChain "bypass_chain" Changes,
        RenameChain "rename_chain" Changes,
        ReplaceChain "replace_chain" Changes,
        AddMacro "add_macro" Changes,
        RemoveMacro "remove_macro" Destroys,
        RenameMacro "rename_macro" Changes,
        AssignMacro "assign_macro" Changes,
        UnassignMacro "unassign_macro" Changes,
        SetMacro "set_macro" Changes,
        PutMacro "put_macro" Changes,
        MoveMacro "move_macro" Changes,
        SetMacroSet "set_macro_set" Changes,
    }
    EffectsMove("effects_move", effect_chains::EffectsMove, effect_chains::EffectsMove) {
        MoveBlockToChain "move_block_to_chain" Changes,
    }
    EffectsRead("effects_read", effect_chains::EffectsQuery, effect_chains::EffectsQuery) {
        GetChain "get_chain" Reads,
        GetBlock "get_block" Reads,
        GetBlockAnalysis "get_block_analysis" Reads,
        ListChains "list_chains" Reads,
    }
    Analysis("analysis", effect_chains::AnalysisRequest, effect_chains::AnalysisRequest) {
        AnalyzeBlock "analyze_block" Changes,
    }
    ProjectExport("project_export", project_export::ExportAction, project_export::ExportAction) {
        ExportProject "export_project" Reads,
    }
    SignalLive("signal_live", signal_live::LiveAction, signal_live::LiveAction) {
        GetState "get_state" Reads,
        GetProfile "get_profile" Reads,
        GetCues "get_cues" Reads,
        ChooseSong "choose_song" Changes,
        StepSection "step_section" Changes,
        GoToSection "go_to_section" Changes,
        PlayPatch "play_patch" Changes,
        LoadRig "load_rig" Changes,
        UnloadRig "unload_rig" Changes,
        PlayFrom "play_from" Changes,
        EditCues "edit_cues" Changes,
        SetSongCues "set_song_cues" Changes,
        AutoPatches "auto_patches" Changes,
        GetChanges "get_changes" Reads,
        GetTempo "get_tempo" Reads,
        ProfilePutPatch "profile_put_patch" Changes,
        ProfileSetSwitches "profile_set_switches" Changes,
        ProfileRemove "profile_remove" Destroys,
        ProfileEdit "profile_edit" Changes,
        ProfileNew "profile_new" Changes,
        ModulePresetRename "module_preset_rename" Changes,
        ModulePresetDelete "module_preset_delete" Destroys,
        ChooseRig "choose_rig" Changes,
        GetMacros "get_macros" Reads,
        SetMacro "set_live_macro" Changes,
        ProfileSimplify "profile_simplify" Changes,
        ProfileSetLevel "profile_set_level" Changes,
        ProfileCheck "profile_check" Reads,
        ModulePresetSave "module_preset_save" Changes,
        ModulePresetSet "module_preset_set" Changes,
        SongOverride "song_override" Changes,
    }
    Presets("presets", signal::PresetAction, signal::PresetAction) {
        SaveBlockPreset "save_block_preset" Changes,
        SaveModulePreset "save_module_preset" Changes,
        SaveLayerPreset "save_layer_preset" Changes,
        SaveChainPreset "save_chain_preset" Changes,
        LoadBlockPreset "load_block_preset" Changes,
        LoadModulePreset "load_module_preset" Changes,
        LoadLayerPreset "load_layer_preset" Changes,
        LoadChainPreset "load_chain_preset" Changes,
        RenamePreset "rename_preset" Changes,
        DeletePreset "delete_preset" Destroys,
    }
    TransportPreferences("transport_preferences", transport::TransportPreferenceAction, transport::TransportPreferenceAction) {
        SetStopBehaviour "set_stop_behaviour" Changes,
        SetKeepPlaying "set_keep_playing" Changes,
    }
    Room("room", room::RoomAction, room::RoomAction) {
        CreateRoom "create_room" Changes,
        LeadRoom "lead_room" Changes,
        StopLeadingRoom "stop_leading_room" Changes,
        LoadIntoRoom "load_into_room" Changes,
        GuestCame "guest_came" Changes,
    }
    Listen("listen", render::ListenAction, render::ListenAction) {
        Listen "listen" Reads,
        ListenHits "listen_hits" Reads,
        AlignMics "align_mics" Reads,
        MeasureMix "measure_mix" Reads,
        Compare "compare" Reads,
        TraceSound "trace_sound" Reads,
        CompareSounds "compare_sounds" Reads,
        MeasureSections "measure_sections" Reads,
        RenderPoints "render_points" Reads,
        RenderMix "render_mix" Reads,
        OpenLiveTap "open_live_tap" Reads,
        CloseLiveTap "close_live_tap" Reads,
        ReadLiveTaps "read_live_taps" Reads,
        ReadListenCache "read_listen_cache" Reads,
        SetListenCacheLimit "set_listen_cache_limit" Reads,
        ForgetListenCache "forget_listen_cache" Reads,
        ReadTrackSamples "read_track_samples" Reads,
        ReadTrackPeaks "read_track_peaks" Reads,
        AnalyzeSong "analyze_song" Reads,
        AnalyzeSetlist "analyze_setlist" Reads,
        StartRender "start_render" Reads,
        ReadRender "read_render" Reads,
        CancelRender "cancel_render" Reads,
        ListRenders "list_renders" Reads,
        OpenRender "open_render" Reads,
        ExportRenderPage "export_render_page" Reads,
        Album "album" Reads,
        Audition "audition" Reads,
        StartBounce "start_bounce" Reads,
        ReadBounce "read_bounce" Reads,
    }
    Streaming("streaming", media_streaming::StreamingAction, media_streaming::StreamingAction) {
        ReadStreams "read_streams" Reads,
        ReadStreamQuality "read_stream_quality" Reads,
        SetStreamQuality "set_stream_quality" Changes,
        LoadMultitracks "load_multitracks" Changes,
        PrepareForSharing "prepare_for_sharing" Changes,
    }
    // A song's missing media looked for, beside it or in a folder.
    MediaFinding("media_finding", media_finding::MediaFindingAction, media_finding::MediaFindingAction) {
        FindMissing "find_missing" Changes,
    }
    PluginQuery("plugin_query", plugin_host::PluginQuery, plugin_host::PluginQuery) {
        ListEffects "list_effects" Reads,
        ListEffectParameters "list_effect_parameters" Reads,
        DescribeEffect "describe_effect" Reads,
        ListEffectKinds "list_effect_kinds" Reads,
        ReloadPlugin "reload_plugin" Changes,
        OpenEditor "open_editor" Changes,
        CloseEditor "close_editor" Changes,
    }
    // What is silent, doubled, left over or wrongly routed: lists, changes nothing.
    MixCheck("mix_check", mix_check::MixCheckQuery, mix_check::MixCheckQuery) {
        CheckMix "check_mix" Reads,
    }
    // One of our own effects set by name, in the units its window shows.
    EffectSettings("effect_settings", effect_settings::EffectSettingsAction, effect_settings::EffectSettingsAction) {
        SetEffectSettings "set_effect_settings" Changes,
        KeyFrom "key_from" Changes,
        ReleaseKey "release_key" Changes,
    }
    Workspace("workspace", workspace::WorkspaceAction, workspace::WorkspaceAction) {
        SetMode "set_mode" Changes,
        SetPhase "set_phase" Changes,
        SetArranging "set_arranging" Changes,
        SetDocksHidden "set_docks_hidden" Changes,
        SetEdgeSize "set_edge_size" Changes,
        SetEdgeShown "set_edge_shown" Changes,
        SetFormClass "set_form_class" Changes,
        SetTheme "set_theme" Changes,
        RecallScreenset "recall_screenset" Changes,
        SaveScreenset "save_screenset" Changes,
        SaveScreensetAs "save_screenset_as" Changes,
        RestartStage3d "restart_stage3d" Changes,
        ToggleSettings "toggle_settings" Changes,
    }
    Dock("dock", workspace::DockAction, workspace::DockAction) {
        MovePanel "move_panel" Changes,
        AttachPanel "attach_panel" Changes,
        OpenPanel "open_panel" Changes,
        DuplicatePanel "duplicate_panel" Changes,
        ClosePanel "close_panel" Changes,
        ShowPanel "show_panel" Changes,
        MaximizePanel "maximize_panel" Changes,
        TogglePanelKind "toggle_panel_kind" Changes,
        SetStackChrome "set_stack_chrome" Changes,
        SetSplitShare "set_split_share" Changes,
        SetFloatBounds "set_float_bounds" Changes,
    }
    Windows("windows", workspace::WindowsAction, workspace::WindowsAction) {
        NoteWindow "note_window" Changes,
        TargetWindow "target_window" Changes,
    }
    Arrangement("arrangement", timeline::ArrangementAction, timeline::ArrangementAction) {
        SetItemStyle "set_item_style" Changes,
        SetPage "set_page" Changes,
        ArmTool "arm_tool" Changes,
    }
    // The audio editor shown (`audio_editor::AudioKey`): what a key bound in
    // the keymap's `audio_editor` context does, on a track or a whole kit.
    AudioEditor("audio_editor", audio_editor::AudioKey, audio_editor::AudioKey) {
        ZoomIn "zoom_in" Changes,
        ZoomOut "zoom_out" Changes,
        LanesTaller "lanes_taller" Changes,
        LanesShorter "lanes_shorter" Changes,
        WavesTaller "waves_taller" Changes,
        WavesShorter "waves_shorter" Changes,
        FitAll "fit_all" Changes,
        FitSelection "fit_selection" Changes,
        SwitchSides "switch_sides" Changes,
        FindHits "find_hits" Changes,
        NextHit "next_hit" Changes,
        PreviousHit "previous_hit" Changes,
        PickAllHits "pick_all_hits" Changes,
        PickNone "pick_none" Changes,
        DeleteHits "delete_hits" Destroys,
        LockHits "lock_hits" Changes,
        NudgeEarlier "nudge_earlier" Changes,
        NudgeLater "nudge_later" Changes,
        NudgeFarEarlier "nudge_far_earlier" Changes,
        NudgeFarLater "nudge_far_later" Changes,
        ToolPointer "tool_pointer" Changes,
        ToolSlice "tool_slice" Changes,
        ToolSlip "tool_slip" Changes,
        ToolTrim "tool_trim" Changes,
        ToolFade "tool_fade" Changes,
        SliceHere "slice_here" Changes,
        FillShownGaps "fill_shown_gaps" Changes,
        QuantiseBar "quantise_bar" Changes,
        Quantise "quantise" Changes,
        JudgeList "judge_list" Changes,
        NextPlace "next_place" Changes,
        PreviousPlace "previous_place" Changes,
        AcceptPlace "accept_place" Changes,
        PutBackPlace "put_back_place" Changes,
        OtherLine "other_line" Changes,
    }
    // What it shows: its tool, its folder, its quantise bar's settings.
    AudioEditorView("audio_editor_view", audio_editor::AudioEditorAction, audio_editor::AudioEditorAction) {
        SetEditTool "set_edit_tool" Changes,
        SetItemLine "set_item_line" Changes,
        ShowTakes "show_takes" Changes,
        SetDrawn "set_drawn" Changes,
        SetSpectralRange "set_spectral_range" Changes,
        OpenFolder "open_folder" Changes,
        SetTrackAlone "set_track_alone" Changes,
        SetQuantise "set_quantise" Changes,
        ShowQuantise "show_quantise" Changes,
        ShowJudge "show_judge" Changes,
        SetAuditionLoop "set_audition_loop" Changes,
        SetViewFollow "set_view_follow" Changes,
    }
    // What a window's MIDI editor shows: its grid, snap, tool, panel, lane
    // and camera.
    MidiEditor("midi_editor", midi_editor::MidiEditorAction, midi_editor::MidiEditorAction) {
        SetMidiGrid "set_midi_grid" Changes,
        SetMidiSnap "set_midi_snap" Changes,
        ToggleMidiSnap "toggle_midi_snap" Changes,
        ShowMidiLane "show_midi_lane" Changes,
        NextMidiLane "next_midi_lane" Changes,
        SetMidiLanes "set_midi_lanes" Changes,
        SetMidiCamera "set_midi_camera" Changes,
        SetMidiTool "set_midi_tool" Changes,
        HoldMidiTool "hold_midi_tool" Changes,
        SetMidiPanel "set_midi_panel" Changes,
        SetMidiDial "set_midi_dial" Changes,
        SetMidiGroove "set_midi_groove" Changes,
        KeepMidiPreset "keep_midi_preset" Changes,
        RecallMidiPreset "recall_midi_preset" Changes,
        ForgetMidiPreset "forget_midi_preset" Changes,
        FoldMidiRows "fold_midi_rows" Changes,
        ChooseMidiRow "choose_midi_row" Changes,
        TypeMidiRow "type_midi_row" Changes,
        FocusMidiItem "focus_midi_item" Changes,
        ShowMidiItem "show_midi_item" Changes,
        LockMidiItem "lock_midi_item" Changes,
        SetMidiCursor "set_midi_cursor" Changes,
        HearMidiEdits "hear_midi_edits" Changes,
        SoloMidiItems "solo_midi_items" Changes,
        SetMidiStep "set_midi_step" Changes,
        SetMidiStaff "set_midi_staff" Changes,
        EditMidiInline "edit_midi_inline" Changes,
        SetMidiInlineRows "set_midi_inline_rows" Changes,
    }
    CompAnalysis("comp_analysis", CompAnalysisRequest => action, comping::CompAnalysisAction) {
        RankTakes "rank_takes" Reads,
        SurveySeams "survey_seams" Reads,
        ProposeBestComp "propose_best_comp" Reads,
        TrimSeam "trim_seam" Reads,
    }
    ProjectHistory("project_history", history::HistoryAction, history::HistoryAction) {
        BeginHistoryStep "begin_history_step" Changes,
        EndHistoryStep "end_history_step" Changes,
        MarkHistory "mark_history" Changes,
        RemoveHistoryMark "remove_history_mark" Changes,
        RestoreHistory "restore_history" Changes,
    }
    ProjectHistoryRead("project_history_read", history::HistoryQuery, history::HistoryQuery) {
        ListHistory "list_history" Reads,
        ListChanges "list_changes" Reads,
    }
    ProjectFile("project_file", project_file::ProjectFileAction, project_file::ProjectFileAction) {
        NewSession "new_session" Changes,
        OpenSession "open_session" Changes,
        SaveSession "save_session" Changes,
        CheckpointSession "checkpoint_session" Changes,
        BackupSession "backup_session" Changes,
        PruneCheckpoints "prune_checkpoints" Destroys,
        CheckSavedSession "check_saved_session" Reads,
        CompareCopy "compare_copy" Reads,
        MergeCopy "merge_copy" Changes,
        ImportOldSession "import_old_session" Changes,
        ImportShow "import_show" Changes,
        OpenAsItsOwnSong "open_as_its_own_song" Changes,
        ChooseLightShow "choose_light_show" Changes,
    }
    ProjectFileRead("project_file_read", project_file::ProjectFileQuery, project_file::ProjectFileQuery) {
        ListVersions "list_versions" Reads,
        ListRecent "list_recent" Reads,
        GetOpening "get_opening" Reads,
        GetSongFile "get_song_file" Reads,
    }
    // A song or a set with all it plays, for another computer.
    Package("package", package::PackageAction, package::PackageAction) {
        Collect "collect" Changes,
        CheckPackage "check_package" Reads,
        BringIn "bring_in" Changes,
    }
    Jobs("jobs", jobs::JobsAction, jobs::JobsAction) {
        ListJobs "list_jobs" Reads,
        CancelJob "cancel_job" Changes,
    }
    RenderAhead("render_ahead", render_ahead::RenderAheadAction, render_ahead::RenderAheadAction) {
        SetRenderAhead "set_render_ahead" Changes,
    }
    AudioOutput("audio_output", audio_device::OutputAction, audio_device::OutputAction) {
        ChooseOutput "choose_output" Changes,
        ChooseInput "choose_input" Changes,
        SetReferenceMonitor "set_reference_monitor" Changes,
        ToggleMonitor "toggle_monitor" Changes,
        SetMonitor "set_monitor" Changes,
        PlayTestSound "play_test_sound" Changes,
        AllowInput "allow_input" Changes,
    }
    DmxOutput("dmx_output", dmx_out::OutputAction, dmx_out::OutputAction) {
        AddOutput "add_output" Changes,
        ReplaceOutput "replace_output" Changes,
        RemoveOutput "remove_output" Changes,
        SetUniverseEnabled "set_universe_enabled" Changes,
        SetEnabled "set_enabled" Changes,
        SetBlind "set_blind" Changes,
    }
    AutomationWriting("automation_writing", automation_writing::WritingAction, automation_writing::WritingAction) {
        BeginTouch "begin_touch" Changes,
        TouchValue "touch_value" Changes,
        UntouchedValue "untouched_value" Changes,
        EndTouch "end_touch" Changes,
        PunchPreview "punch_preview" Changes,
        SetModeOverride "set_mode_override" Changes,
    }
    // The mix against a reference, at one loudness.
    Reference("reference", reference_compare::ReferenceAction, reference_compare::ReferenceAction) {
        HearReference "hear_reference" Changes,
        Swap "swap" Changes,
        SetLevel "set_level" Changes,
        Choose "choose" Changes,
        Match "match" Changes,
    }
    // The song played through its mastering section, at the mix's loudness.
    Mastering("mastering", mastering_section::MasteringAction, mastering_section::MasteringAction) {
        HearMastering "hear_mastering" Changes,
        SwapMastering "swap_mastering" Changes,
    }
    // Tracks brought to a loudness by their trims or faders.
    GainStaging("gain_staging", gain_staging::GainStagingAction, gain_staging::GainStagingAction) {
        MatchLoudness "match_loudness" Changes,
    }
    Hand("hand", show::HandAction, show::HandAction) {
        Go "go" Changes,
        Back "back" Changes,
        GoTo "go_to" Changes,
        Release "release" Changes,
    }
    DmxOutputRead("dmx_output_read", dmx_out::OutputRead, dmx_out::OutputRead) {
        ListOutputs "list_outputs" Reads,
        OutputStatus "output_status" Reads,
        SentFrame "sent_frame" Reads,
    }
    LightsRead("lights_read", lights::LightsRead, lights::LightsRead) {
        Frame "frame" Reads,
        Picture "picture" Reads,
        Safety "safety" Reads,
    }
    Playback("playback", playback::PlaybackAction, playback::PlaybackAction) {
        SelectEntry "select_entry" Changes,
        ReleaseColumn "release_column" Changes,
        FlashEntry "flash_entry" Changes,
        FlashEffect "flash_effect" Changes,
        SetColumnParam "set_column_param" Changes,
        LockColumn "lock_column" Changes,
        ReleaseAll "release_all" Changes,
        HoldOverShow "hold_over_show" Changes,
        SetManual "set_manual" Changes,
        RecallLook "recall_look" Changes,
        SetMasters "set_masters" Changes,
        Freeze "freeze" Changes,
        TestFixture "test_fixture" Changes,
        ReleaseTest "release_test" Changes,
    }
    ShowImport("show_import", show::ShowImportStep, show::ShowImportStep) {
        PairVenue "pair_venue" Changes,
        DrumHitsFromMarkers "drum_hits_from_markers" Changes,
    }
    DeskConvert("desk_convert", playback::DeskConvert, playback::DeskConvert) {
        ConvertShow "convert_show" Changes,
        DeskFromRig "desk_from_rig" Changes,
        RefreshDesk "refresh_desk" Changes,
    }
    PatchImport("patch_import", patch::PatchImport, patch::PatchImport) {
        ImportVenue "import_venue" Changes,
        Pairing "pairing" Reads,
        SetVenueFocusPoint "set_venue_focus_point" Changes,
        RemoveVenueFocusPoint "remove_venue_focus_point" Changes,
        SetVenueBeam "set_venue_beam" Changes,
        RemoveVenueBeam "remove_venue_beam" Changes,
        Rig "rig" Reads,
    }
    PlaybackRead("playback_read", playback::PlaybackRead, playback::PlaybackRead) {
        DeskState "desk_state" Reads,
        FixtureTests "fixture_tests" Reads,
    }
    LightingItemRead("lighting_item_read", lighting_item::LightingItemRead, lighting_item::LightingItemRead) {
        Unreachable "unreachable" Reads,
        DrumHits "drum_hits" Reads,
    }
    MixRead("mix_read", mix_variants::MixReadAction, mix_variants::MixReadAction) {
        CompareMixes "compare_mixes" Reads,
    }
    // The comments on the mix as an agent leaves and reads them.
    Review("review", comment::ReviewAction, comment::ReviewAction) {
        Comment "comment" Changes,
        Reply "reply" Changes,
        MarkDone "mark_done" Changes,
        Rewrite "rewrite" Changes,
        TakeAway "take_away" Destroys,
    }
    ReviewRead("review_read", comment::ReviewQuery, comment::ReviewQuery) {
        ListComments "list_comments" Reads,
        WaitForComments "wait_for_comments" Reads,
    }
    Watch("watch", changes::WatchQuery, changes::WatchQuery) {
        ChangesSince "changes_since" Reads,
    }
    // What some actions would do, without doing it (#1005).
    Preview("preview", preview::PreviewAction, preview::PreviewAction) {
        PreviewActions "preview_actions" Reads,
    }
    Read("read", read::ReadAction, read::ReadAction) {
        GetProject "get_project" Reads,
        GetTracks "get_tracks" Reads,
        GetItems "get_items" Reads,
        GetScore "get_score" Reads,
        ListSteps "list_steps" Reads,
        GetTransport "get_transport" Reads,
        GetSession "get_session" Reads,
        ListActions "list_actions" Reads,
        GetRooms "get_rooms" Reads,
        GetChart "get_chart" Reads,
        GetChartAt "get_chart_at" Reads,
        GetPerformance "get_performance" Reads,
        GetAudioHealth "get_audio_health" Reads,
        GetLoad "get_load" Reads,
        GetRigs "get_rigs" Reads,
        ResolveSpan "resolve_span" Reads,
        GetSetlists "get_setlists" Reads,
        GetEventReport "get_event_report" Reads,
        GetSetlistChanges "get_setlist_changes" Reads,
        GetSetlist "get_setlist" Reads,
        GetLibrary "get_library" Reads,
        GetSetlistProblems "get_setlist_problems" Reads,
        GetSetPerformance "get_set_performance" Reads,
        GetSetPrepared "get_set_prepared" Reads,
        GetShowLog "get_show_log" Reads,
        GetShowReport "get_show_report" Reads,
        GetShowMode "get_show_mode" Reads,
        GetShowRecording "get_show_recording" Reads,
        GetStandby "get_standby" Reads,
        GetCall "get_call" Reads,
        GetClips "get_clips" Reads,
        GetPlayersClicks "get_players_clicks" Reads,
        GetNeeds "get_needs" Reads,
        GetFollowedSong "get_followed_song" Reads,
        GetFollowing "get_following" Reads,
        GetAccount "get_account" Reads,
    }
}

#[cfg(test)]
mod tests;
