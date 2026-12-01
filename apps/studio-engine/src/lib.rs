//! Builds the engine. The one crate that names implementations: it makes
//! each one, hands it what it needs, wraps every service in `Traced`, and
//! adds every processor to the graph, which times each on its own. No
//! rules live here: every decision is a contract's, so an implementation
//! edit recompiles this crate and the apps.
//!
//! The graph is `project-graph`'s description of the project, rebuilt on
//! the control side whenever the project changes: only what changed is
//! made, removed, connected or broken (`graph::Changes`), and items only
//! change what each player is told to play. Where each track goes (its
//! folder, the master, nowhere) is decided there, not here.
//!
//! One player per track per kind of item it holds, from the kinds
//! registered in [`kinds`], its outputs routed by their media
//! (`project-graph`): sound to the track's fader, MIDI to the track's MIDI
//! outlet and instrument (the built-in click instrument on a track holding
//! the click), DMX to the lighting outlet, pictures to the track's video
//! outlet. What a player is told to play is what sounds: each item
//! through its takes and its track's lanes (`comping`), cut by its kind's
//! rule (`audio_item::comp::pieces`). Every action, from every front end,
//! comes through [`Engine::run`] as one `actions::Request`: any contract's
//! action by its stable name, refused by name when it's unknown, its
//! refusal naming its contract. ([`Engine::execute`] and [`EngineAction`]
//! are the same for the actions this engine runs, for code that already
//! holds one.)

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

mod automate;
pub mod colours;
mod effects;
mod heard;
mod meters;
mod mixdown;
mod peaks;
mod prepare;
mod taps;

pub use meters::{Meters, MixLevels};
pub use effects::{EffectStatus, Hosting, Made, Making, Unmade};
/// The registry of built-in effects: what each is, and making one alone (for tests that sweep them all).
pub mod registry {
    pub use crate::effects::{BLOCKS, ENGINES, built_ins, make, one_block};
}

use architect::{Traced, rt::BlockStats};
use audio::{Audio, AudioBuffer};
use audio_device::{AudioDevice, DeviceError, Status};
use audio_item::{AudioItemAction, AudioItemError};
use lighting_item::{LightingItemAction, LightingItemError};
use midi_item::{MidiItemAction, MidiItemError};
use audio_item_document::AudioItemDocument;
use audio_item_player::AudioItems;
use effect_slot::{EffectSlot, EffectSlotController};
use project_graph::Effect;
use graph::{Changes, Description, GraphError, NodeId};
use graph_engine::GraphController;
use video_item::{VideoItemAction, VideoItemError, keep_linked};
use item::{ItemKinds, ItemPlayer, Song};
use editing::{EditOutcome, Editor, service::EditorRef};
use media::{MediaStore, MediaStoreRef};
use click_instrument::ClickInstrument;
use dmx_out::DmxOutRef;
use metronome::Metronome;
use midi::Midi;
use midi_item_document::MidiItemDocument;
use midi_item_player::MidiItems;
use lighting_item_document::LightingItemDocument;
use lighting_item_player::{LightingItems, LightingSource};
use video_item_document::VideoItemDocument;
use video_item_player::VideoItems;
use null_device::NullDevice;
use offline_device::OfflineDevice;
use processor::Format;
use project::{Project, ProjectAction, ProjectError, ProjectRef, ProjectRefusal, ProjectState, lanes::Owner};
use plugin_host::{InstanceId, PluginHost, Reloading as _};
use project_graph::{Makes, Plays, Role};
use rpp_to_project::NotCarried;
use schemars::JsonSchema;
use room::RoomStore as _;
use session::SessionHost as _;
use session_history::{Opened, SessionError, SessionHistory};
use set_performance::Performer;
use account::Accounts as _;
use set_playback::SetPlayback as _;
use setlist::{SetPerformer as _, SetPerformerRef, SetlistStore as _, SetlistStoreRef};
use setlist_files::{FolderStore, Folders};
use sync::SharedDocumentRef;
use serde::{Deserialize, Serialize};
use sound_card::SoundCard;
use time::{Block, ClockRef, SampleRate};
use track::TrackId;
use automate::Fader;
use strip_fader::StripFader;
use transport::{Transport, TransportAction, TransportError, TransportRef, TransportState};

/// Where the engine's sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The computer's default sound card, playing as time passes.
    SoundCard,
    /// Nowhere until asked: [`Engine::render_wav`] renders as fast as it can.
    Offline,
    /// Nowhere, in real time: a clock of its own plays it as a sound card
    /// would, and keeps what it was handed ([`Engine::device_heard`]). For
    /// a machine with no sound card, and for tests that play.
    Null,
}

/// Where the lighting outlet's DMX goes, unless [`Engine::set_dmx_out`] says otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DmxOutput {
    /// Nowhere.
    #[default]
    Off,
    /// sACN and Art-Net on the network (`dmx-artnet`), each universe once
    /// it's patched to an output ([`Engine::dmx_out`]).
    Network,
}

/// How to build the engine.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub output: Output,
    pub rate: SampleRate,
    /// The longest block: the device's buffer, and what the graph is sized for.
    pub block_frames: u32,
    pub channels: u16,
    /// Input channels opened beside the output, for recording (none there:
    /// silent).
    pub inputs: u16,
    /// Offline only: the inputs hear the output this late (split as the
    /// device reports it), a cable from outputs to inputs, so recording is
    /// tested with no sound card. `None`: silent inputs.
    pub loopback: Option<audio_device::Latency>,
    pub bpm: f64,
    /// The most processors the graph holds: a fader per track, a player per
    /// kind of item a track holds, a MIDI outlet per track holding MIDI, and a few.
    pub capacity: usize,
    /// Where the lighting goes.
    pub dmx: DmxOutput,
    /// Null output only: called once on the device's real-time thread
    /// before its first block. A test marks the thread with it, to watch
    /// what that thread does (it never allocates).
    pub on_audio_thread: Option<fn()>,
    /// Threads the graph's independent processors run on beside the
    /// real-time one (`graph_engine::graph_with_workers`): `None` as many
    /// as suit the machine (`graph_engine::workers_for_this_machine`),
    /// `Some(0)` everything on the real-time thread. The sound is the same
    /// either way, bit for bit.
    pub workers: Option<usize>,
    /// Whether the workers are made real-time for the device's block (the
    /// device's audio workgroup or time-constraint on macOS, SCHED_FIFO or
    /// SCHED_RR on Linux): `None` when the output plays as time passes (a
    /// sound card, the null device), not offline. What they were given is
    /// in the audio health (`worker_priority`).
    pub realtime_workers: Option<bool>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            output: Output::SoundCard,
            rate: SampleRate::constant(48_000),
            block_frames: 256,
            channels: 2,
            inputs: 2,
            loopback: None,
            bpm: 120.0,
            capacity: 512,
            dmx: DmxOutput::Off,
            on_audio_thread: None,
            workers: None,
            realtime_workers: None,
        }
    }
}

/// Every action anyone can run on the engine, from any front end. As JSON
/// each is its own action, `{"action": "play"}`, `{"action": "set_mute", "id": 2, "muted": true}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EngineAction {
    Transport(TransportAction),
    Project(ProjectAction),
    AudioItem(AudioItemAction),
    MidiItem(MidiItemAction),
    /// An edit of the song's chart: its chart item's MIDI written again.
    Chart(chart::ChartAction),
    VideoItem(VideoItemAction),
    LightingItem(LightingItemAction),
}

/// Why an action was refused: its own contract's error.
#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error)]
#[serde(untagged)]
pub enum EngineError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    AudioItem(#[from] AudioItemError),
    #[error(transparent)]
    MidiItem(#[from] MidiItemError),
    #[error(transparent)]
    Chart(#[from] chart::ChartRefusal),
    #[error(transparent)]
    VideoItem(#[from] VideoItemError),
    #[error(transparent)]
    LightingItem(#[from] LightingItemError),
}

/// The JSON Schema of every action: the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EngineAction)
}

/// Every kind of item the engine plays, each with its parts. A kind with a
/// document part and no player fails the assembly's test. Video plays
/// through `video`: the system's decoder, the engine's frame pool.
pub fn kinds(media: &MediaStoreRef, rate: SampleRate, video: &VideoItems) -> ItemKinds {
    kinds_with(media, rate, &LightingSource::default(), video)
}

/// Video capture: the device frames come from, and the recorder.
struct Capture {
    /// None until one is given (`Engine::set_video_device`). A system one,
    /// AVFoundation's cameras and screens on macOS, isn't built: it needs
    /// the camera and screen-recording permissions a person grants the app.
    device: Option<Box<dyn video_device::VideoDevice>>,
    recorder: video_recorder::VideoRecorder,
}

/// Each track's video outlet, as a display reads it.
type Pictures = Arc<Mutex<BTreeMap<TrackId, video_outlet::Showing>>>;

/// Frames the engine's pool holds, and their size: what a picture is
/// decoded to (a quarter of HD; the display scales it).
pub const VIDEO_FRAMES: u32 = 96;
pub const VIDEO_SIZE: (u32, u32) = (480, 270);

/// The video kind's player part: the system's decoder (AVFoundation on
/// macOS; elsewhere none yet, and every video item shows black) decoding
/// into a pool of [`VIDEO_FRAMES`] frames of [`VIDEO_SIZE`].
pub fn video_items() -> std::io::Result<VideoItems> {
    let pool = Arc::new(video::FramePool::new(VIDEO_FRAMES, VIDEO_SIZE.0, VIDEO_SIZE.1));
    VideoItems::start(Arc::new(system_video_decoder::SystemDecoder::new()), pool)
}

/// [`kinds`], the lighting players finding what they play against in
/// `lighting` (the engine sets it from the project before they follow).
pub fn kinds_with(media: &MediaStoreRef, rate: SampleRate, lighting: &LightingSource, video: &VideoItems) -> ItemKinds {
    ItemKinds::default()
        .with_document(AudioItemDocument)
        .with_player(AudioItems {
            media: media.clone(),
            rate,
        })
        .with_document(MidiItemDocument)
        .with_player(MidiItems { rate })
        .with_document(LightingItemDocument)
        .with_player(LightingItems {
            rate,
            hz: show_player::DEFAULT_RATE_HZ,
            source: lighting.clone(),
        })
        .with_document(VideoItemDocument)
        .with_player(video.clone())
}

/// Everything the engine is made of, as the contracts' handles.
pub struct Engine {
    pub clock: ClockRef,
    pub transport: TransportRef,
    pub project: ProjectRef,
    /// The same document as `project`, for what only a session does: its
    /// folder made, opened and saved, text imported.
    session: SessionHistory,
    pub media: MediaStoreRef,
    /// The video kind's player part: its decoder, reader and frame pool.
    pub video: VideoItems,
    /// Video recorded into the session: the capture device and the recorder.
    capture: Mutex<Capture>,
    /// What capture writes files with: the system's writer.
    video_writer: Arc<system_video_writer::SystemWriter>,
    /// Each media file's peaks, built off the audio thread as audio items
    /// appear: what the arrangement draws waveforms from.
    pub peaks: media::PeakStoreRef,
    peak_builder: Arc<peaks::Builder>,
    /// Songs streamed in, the quality heard, songs prepared to share
    /// (`streaming-store`).
    pub streaming: media_streaming::StreamingRef,
    /// Computed edits and their reads, worked out against the project and
    /// its media (`editing-engine`).
    pub editor: EditorRef,
    /// Renders and listens, offline, through a copy of the song
    /// (`render-engine` over [`mixdown::EngineMixdown`]).
    pub listening: render::ListeningRef,
    /// The history's steps and marks, kept in the session beside the
    /// document (`session-history`).
    pub history: history::HistoryStoreRef,
    /// The song's versions, checkpoints and backups (`session-history`).
    pub files: project_file::ProjectFilesRef,
    /// The long work going on (renders, listens, edits worked out), and
    /// stopping it (`job-board`).
    pub jobs: jobs::JobsRef,
    /// How many performance readings were given, and where the last audio
    /// health reading left off.
    readings: Mutex<(u64, engine_readings::Health)>,
    /// What renders and listens play the song through.
    mixdown: Arc<mixdown::EngineMixdown>,
    /// Where relative media is found now, for the copies.
    media_folder: Arc<Mutex<String>>,
    pub config: Config,
    /// How many workers the graph runs on beside the real-time thread.
    workers: usize,
    /// What the audio callback's thread was given, as the health says it.
    audio_priority: Arc<Mutex<String>>,
    mix: Arc<Mutex<Mix>>,
    /// Every strip's levels, as readers read them.
    meters: Meters,
    device: Mutex<Device>,
    /// The songs and setlists, and the setlist being played, once
    /// [`Engine::open_setlists`] is told where they are.
    setlists: Mutex<Option<Setlists>>,
    /// Who one is (signed in or not), as the app hands it over
    /// ([`Engine::open_accounts`]): the app's, not made here.
    accounts: Mutex<Option<account::AccountsRef>>,
    /// The rooms, once the app says where they're kept ([`Engine::open_rooms`]).
    rooms: Mutex<Option<room::RoomStoreRef>>,
    /// The engine's part in its session (`session-host`): its document on
    /// a carrier, who is here, the sync lock and the connection. The frame
    /// loop (`apps/studio`'s hub) drives this handle; the dispatch serves
    /// `session.*`, `sync.*`, `connection.*` and `read.get_session`
    /// through `session_service`, the same host.
    session_host: session_host::Host,
    session_service: session::SessionHostRef,
    /// Each person's timeline presence (edit cursor, time selection, loop
    /// range, selection, razor areas) asked of the engine by a front end
    /// with no window of its own (an agent, the command line), by author:
    /// sent to everyone as that person's presence.
    timelines: Mutex<BTreeMap<session::Author, timeline::Timeline>>,
    /// The preset library: in memory until the app opens its folders.
    presets: Mutex<signal::PresetLibraryRef>,
    /// This device's settings (key bindings, stop behaviour, render-ahead,
    /// the output): in memory until the app says where its config is.
    settings: Mutex<device_settings::DeviceSettingsStoreRef>,
    /// Where play started, for a stop that returns there.
    play_started: Mutex<Option<f64>>,
    /// The computer's MIDI ports once opened, and the settings asked for
    /// before they were.
    midi: Mutex<MidiHost>,
    /// Control surfaces: their mappings, what each was sent, and what
    /// each has said and isn't handled yet.
    surfaces: Mutex<Hosted>,
    /// How the transport keeps time with the outside, and the clock it
    /// follows.
    link: Mutex<LinkHost>,
    /// Every document step applied through `run` and `run_batch`, numbered,
    /// for whoever follows it (`changes`).
    changes: Mutex<changes::ChangeLog>,
    applied: tokio::sync::broadcast::Sender<changes::Applied>,
    /// Where the lighting outlet's universes are offered, and the thread
    /// that offers them.
    dmx: dmx_outlet::Target,
    lights: dmx_outlet::Source,
    _forwarding: dmx_outlet::Forwarding,
    /// Each track's video outlet, as a display reads it.
    pictures: Pictures,
    /// Old Studio's golden template, read at start: what [`Engine::prepare`]
    /// prepares a project with.
    golden: golden_template::Golden,
    /// The recorder's control side, and the MIDI arriving for it.
    recorder: Arc<recorder::Recorder>,
    /// The clock `midi_now_us` reads before any MIDI ports are open.
    midi_clock: midi_ports::Clock,
}

/// The project's owner of a chain that a preset action names by number.
fn chain_owner(owner: signal::Owner) -> effect_chains::Owner {
    use effect_chains::Owner;
    match owner {
        signal::Owner::Track(id) => Owner::Track(TrackId(id)),
        signal::Owner::Input(id) => Owner::Input(TrackId(id)),
        signal::Owner::Item(id) => Owner::Item(item::ItemId(id)),
        signal::Owner::Master => Owner::Master,
        signal::Owner::Monitoring => Owner::Monitoring,
    }
}

/// The setlist store and the performer, as made by [`Engine::open_setlists`].
#[derive(Clone)]
struct Setlists {
    store: SetlistStoreRef,
    performer: Arc<Performer<SetStage>>,
}

/// The engine as playing a setlist needs it: handles on its own parts.
struct SetStage {
    session: SessionHistory,
    project: ProjectRef,
    transport: TransportRef,
    media: MediaStoreRef,
    rate: u32,
}

impl set_performance::Engine for SetStage {
    fn load(&self, folder: &Path) -> Result<(), String> {
        self.media.set_folder(folder.to_string_lossy().into_owned());
        self.session.open(folder).map(drop).map_err(|why| why.to_string())
    }

    fn project(&self) -> ProjectState {
        self.project.state()
    }

    fn change(&self, actions: Vec<ProjectAction>) -> Result<(), String> {
        self.project.execute_all(actions).map_err(|why| why.to_string())
    }

    fn locate(&self, seconds: f64, play: bool) -> Result<(), String> {
        // A hand-over starts the next song on its sample: no declick (its
        // old place is the song before).
        self.transport.execute(TransportAction::SeekNow { seconds }).map_err(|why| why.to_string())?;
        match play {
            // Already playing is playing: the state read back can lag on the offline output.
            true => match self.transport.execute(TransportAction::Play) {
                Ok(()) | Err(TransportError::AlreadyPlaying) => Ok(()),
                Err(why) => Err(why.to_string()),
            },
            false => Ok(()),
        }
    }

    fn stop(&self) {
        // Not playing is stopped.
        let _ = self.transport.execute(TransportAction::Stop);
    }

    fn rate(&self) -> u32 {
        self.rate
    }
}

enum Device {
    SoundCard(SoundCard),
    Offline(OfflineDevice),
    Null(NullDevice),
}

impl Device {
    fn as_device(&self) -> &dyn AudioDevice {
        match self {
            Device::SoundCard(card) => card,
            Device::Offline(offline) => offline,
            Device::Null(null) => null,
        }
    }
}

/// The graph, and the processors in it by what each is for.
struct Mix {
    graph: GraphController,
    /// Tracks' MIDI inputs: the taps made, and the ports they read.
    live: Live,
    /// Leading over MIDI: where to, and the clock node's ends once made.
    lead: Lead,
    kinds: ItemKinds,
    /// The graph as last applied (`project-graph`'s description), and the
    /// node each role is.
    applied: Description<Role>,
    nodes: BTreeMap<Role, NodeId>,
    /// The master's fader, into the outlet.
    master: Fader,
    faders: BTreeMap<TrackId, Fader>,
    /// Each send's level and pan, applied (a fader of its own).
    sends: BTreeMap<routing::SendId, Fader>,
    /// Every strip's meter, as readers read them.
    meters: Meters,
    players: BTreeMap<(TrackId, &'static str), Box<dyn ItemPlayer>>,
    /// What lighting items play against (the patch, fixture types, the
    /// show's cue lists), set from the project before players follow.
    lighting: LightingSource,
    /// The lighting outlet whose universes are sent, once the graph has one.
    lights: dmx_outlet::Source,
    /// Each track's video outlet, as a display reads it.
    pictures: Pictures,
    /// The rate the click instrument is made for.
    rate: SampleRate,
    /// Every effect node in the graph: a block of a plain chain, or a
    /// whole chain (`project_graph::effects`).
    effects: BTreeMap<Effect, EffectNode>,
    /// What makes hosted plug-ins' sound, when a host runs. Shared with
    /// the mixdown, whose copies of the song host instances of their own.
    hosting: Option<Arc<Hosting>>,
    /// What effects are made for: the longest block, and its channels.
    max_frames: u32,
    channels: u16,
    /// Changes made but not yet handed to the real-time side.
    uncommitted: bool,
    /// The device's input, as each track's input node reads it.
    input: device_input::InputReader,
    /// Each monitored track's input node, told which channel and when it's heard.
    inputs: BTreeMap<TrackId, device_input::TrackInputController>,
    /// The open live taps (`listen.open_live_tap`), each placed by
    /// `project_graph::place_taps` on every follow.
    taps: BTreeMap<project_graph::TapPlace, taps::Tapped>,
    /// How many effects have been made, ever: one made again (a processor
    /// changed, a chain run as one changed) counts again; a value moved
    /// live doesn't.
    made_effects: u64,
}

/// One effect node in the graph.
struct EffectNode {
    /// The block its effect was made from (its processor and state), its
    /// values as last followed.
    made: signal::Block,
    /// Bypass and wet; none for an effect that couldn't be made.
    controller: Option<EffectSlotController>,
    parameters: effects::Parameters,
    /// Its effect's latency (as its values last asked, or a hosted
    /// instance's as its host reports it): what the graph compensates
    /// while the slot is on; none while it's bypassed.
    latency: u32,
    /// Whether its slot is on, as last followed.
    on: bool,
    /// Frees what its audio side has finished with (on the report timer).
    collect: effects::Collect,
    /// The envelopes on its parameters, as last sent to its slot.
    lanes: Vec<(u32, Vec<curve::Point>)>,
    /// Its hosted instance, released when the slot goes.
    instance: Option<InstanceId>,
    status: EffectStatus,
}

/// What one effect node is, as reported.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectReport {
    /// Which: a block (its id), or a whole chain (its owner).
    #[serde(skip)]
    pub node: Effect,
    /// The block's id when it's one block (an `fx-chain` slot's number).
    pub slot: Option<u64>,
    /// Its processor (`fts:reverb`, `clap:…`; `fts:signal` for a chain).
    pub effect: String,
    #[serde(flatten)]
    pub status: EffectStatus,
}

/// One processor's meter, as reported: which processor, and its numbers.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessorMeter {
    /// "transport", "audio items", "track fader"; "graph" for the whole
    /// block and "wake-up lateness" for how late the device woke.
    pub name: &'static str,
    /// Which node in the graph, for names that repeat.
    pub node: Option<String>,
    pub latency_frames: u32,
    pub stats: BlockStats,
}

/// Why rendering didn't happen.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("rendering needs the offline output; this engine plays to the sound card")]
    NotOffline,
    #[error(transparent)]
    Device(#[from] DeviceError),
    #[error("the graph: {0}")]
    Graph(#[from] GraphError),
    #[error("writing the WAV: {0}")]
    Wav(#[from] hound::Error),
    #[error("the transport: {0}")]
    Transport(#[from] TransportError),
    #[error("the setlist: {0}")]
    Set(setlist::PerformError),
    #[error("the render: {0}")]
    Render(render::ListenError),
}

/// How a session folder opened, as the front ends say it (the app sees
/// no implementation's types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionOpened {
    /// Its history, as the text last saved from it says.
    History,
    /// Its history, and its text, edited since the save, imported on top.
    HistoryAndText,
    /// A history built from its text: there wasn't one.
    Text,
    /// A new, empty session.
    New,
}

impl SessionOpened {
    /// How it opened, and how many actions a text imported on top took.
    fn of(opened: Opened) -> (SessionOpened, usize) {
        match opened {
            Opened::History => (SessionOpened::History, 0),
            Opened::HistoryAndText { actions } => (SessionOpened::HistoryAndText, actions),
            Opened::Text => (SessionOpened::Text, 0),
            Opened::New => (SessionOpened::New, 0),
        }
    }
}

/// What opening a path did.
#[derive(Debug)]
pub enum Open {
    /// A session folder, opened by its rules: how, and how many actions a
    /// text imported on top took.
    Session(SessionOpened, usize),
    /// A file imported as one step, and what it holds that the project can't yet.
    Imported(Vec<NotCarried>),
}

impl Open {
    /// What wasn't carried: nothing, for a session.
    pub fn not_carried(self) -> Vec<NotCarried> {
        match self {
            Open::Session(..) => Vec::new(),
            Open::Imported(not_carried) => not_carried,
        }
    }
}

/// Why a project file didn't open, or a session didn't save or import.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("reading {path}: {why}")]
    Read { path: String, why: std::io::Error },
    #[error("{path} isn't a project description: {why}")]
    NotAProject { path: String, why: serde_json::Error },
    #[error("{path} isn't a REAPER project: {why}")]
    NotAReaperProject { path: String, why: String },
    #[error(transparent)]
    Refused(#[from] ProjectError),
    /// A song old Studio saved: opened only by importing it, a choice.
    #[error(
        "{path} is a song old Studio saved ({format}): import it into a new session folder with `project_file.import_old_session` (`{{\"from\": \"{path}\", \"to\": <new folder>}}`); the old song is left as it is"
    )]
    OldSession { path: String, format: String },
    #[error("importing {path}: {why}")]
    OldSessionUnread { path: String, why: old_session::OpenError },
}

/// Why preparing failed: the template's rule, or the project refusing a step.
#[derive(Debug, thiserror::Error)]
pub enum PrepareFailed {
    #[error(transparent)]
    Template(#[from] golden_template::PrepareError),
    #[error(transparent)]
    Refused(#[from] ProjectError),
}

pub use prepare::{ChartNote, ChartSource, PrepareOptions, PrepareReport};

/// Build the engine and open its output, with no plug-in host: every hosted
/// effect is unavailable (its sound passes through).
pub fn start(config: Config) -> Result<Engine, DeviceError> {
    start_hosting(config, None)
}

/// Build the engine and open its output, hosting plug-ins through `hosting`.
pub fn start_hosting(config: Config, hosting: Option<Hosting>) -> Result<Engine, DeviceError> {
    start_shared(config, hosting.map(Arc::new))
}

/// [`start_hosting`] with a host another engine shares (the mixdown's
/// copies of the song use the live engine's).
fn start_shared(config: Config, hosting: Option<Arc<Hosting>>) -> Result<Engine, DeviceError> {
    let format = Format {
        max_frames: config.block_frames,
        channels: config.channels,
        events: 64,
    };
    let workers = config.workers.unwrap_or_else(graph_engine::workers_for_this_machine);
    let (mut graph, mut player) = graph_engine::graph_with_workers(format, config.capacity, workers);
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(config.rate, config.bpm));
    let (master, master_processor) = StripFader::new(
        strip_fader::Settings {
            gain: 1.0,
            ..strip_fader::Settings::default()
        },
        config.rate,
    );
    let master = Fader::new(master);
    let meters = Meters::default();
    let nodes = wire(&mut graph, transport_processor, Metronome::new(config.rate), master_processor, &meters)
        .expect("the engine's own graph is a valid graph");
    let outlet = nodes[&Role::Outlet];
    // The recorder: its capture follows the transport's timeline; the
    // device's input reaches it on its tap. What's monitored is heard
    // through each track's input node (`Role::Input`), not the capture's
    // monitor, which is given nothing to play.
    let (recorder, capture, mut tap, mut record_midi) = recorder::recorder(
        recorder::Setup {
            rate: config.rate.hz(),
            inputs: config.inputs,
            block_frames: config.block_frames,
            headroom: RECORD_HEADROOM,
        },
        Arc::new(recorder::Disk),
    );
    let recorder = Arc::new(recorder);
    let capture = graph.add(capture).expect("the graph has room for the recorder");
    graph
        .connect(nodes[&Role::Transport], "timeline", capture, "timeline")
        .and_then(|()| graph.connect(capture, "monitor", outlet, "in"))
        .and_then(|()| graph.commit())
        .expect("the recorder follows the transport into the outlet");

    let (mut midi_in, midi_in_control) = midi_ports::live::midi_in();
    // The device's input for the tracks' input nodes, written before the graph runs.
    let (mut device_input, input) = device_input::device_input(usize::from(config.inputs), config.block_frames as usize);
    let period = std::time::Duration::from_secs_f64(f64::from(config.block_frames) / f64::from(config.rate.hz().max(1)));
    // The audio callback's thread: CoreAudio's is real-time already; on
    // Linux a sound card's (cpal's) isn't, and makes itself so on its first
    // block (old Studio's `promote_current_thread`).
    let promotes_itself = cfg!(target_os = "linux") && matches!(config.output, Output::SoundCard);
    let audio_priority = Arc::new(Mutex::new(String::from(match config.output {
        Output::SoundCard if promotes_itself => "not yet asked",
        Output::SoundCard => "the device's",
        Output::Null => "normal (the null device's clock)",
        Output::Offline => "offline (no real-time thread)",
    })));
    let said = audio_priority.clone();
    let mut asked = !promotes_itself;
    let callback = move |block: &Block, late_nanos: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
        if !asked {
            // Once, on the first block: the thread's own call.
            asked = true;
            let promoted = realtime_thread::promote_current(realtime_thread::Role::Audio, period, None);
            *said.lock().unwrap_or_else(PoisonError::into_inner) = promoted.granted.to_string();
        }
        tap.push(block.frames, input);
        device_input.write(block.frames, input);
        player.woke_late(late_nanos, block.budget_nanos());
        // MIDI that came in since the last block, handed to the tracks
        // whose input takes it, before the graph runs them; and every
        // message to the recorder, on its device frame, from its slot.
        midi_in.block_with(block.frames, block.rate.hz(), |slot, event| {
            let _ = record_midi.push(block.start + u64::from(event.offset), u16::try_from(slot).unwrap_or(u16::MAX), event.bytes);
        });
        // Never too long: the device's blocks are at most the graph's longest.
        let _ = player.process_into::<Audio>(block, outlet, out);
        // What nodes sent to the MIDI ports this block, stamped to it.
        midi_in.after(block.frames, block.rate.hz());
    };
    let device_config = audio_device::Config {
        rate: config.rate,
        block_frames: config.block_frames,
        channels: config.channels,
        inputs: config.inputs,
    };
    let mut device = match (config.output, config.loopback) {
        (Output::SoundCard, _) => Device::SoundCard(SoundCard::new()),
        (Output::Null, _) => Device::Null(config.on_audio_thread.map_or_else(NullDevice::new, NullDevice::starting_with)),
        (Output::Offline, None) => Device::Offline(OfflineDevice::new()),
        (Output::Offline, Some(latency)) => Device::Offline(OfflineDevice::with_input(
            audio_device::fake::Microphone::loopback(latency.input_frames + latency.output_frames),
            latency,
        )),
    };
    match &mut device {
        Device::SoundCard(card) => card.open(device_config, Box::new(callback))?,
        Device::Offline(offline) => offline.open(device_config, Box::new(callback))?,
        Device::Null(null) => null.open(device_config, Box::new(callback))?,
    }
    // The workers real-time for the device's block, in its workgroup where
    // it has one; each takes it from its own thread and says what it got.
    if config.realtime_workers.unwrap_or(matches!(config.output, Output::SoundCard | Output::Null)) {
        let workgroup = match config.output {
            Output::SoundCard => realtime_thread::Workgroup::of_default_output().map(Arc::new),
            Output::Null | Output::Offline => None,
        };
        graph.workers().set_priority(Some(graph_engine::WorkerPriority { period, workgroup }));
        // Each answers from its own thread; the engine starts once they
        // have, so its first health reading says what they got.
        graph.workers().settled(std::time::Duration::from_secs(2));
    }

    // Playing through a sound card, a long WAV file is read while it plays
    // (`media::Window`); rendering offline, every file is decoded whole, so
    // a render is the same however fast it runs.
    let store = media_store::FileStore::new(config.rate);
    let store = match config.output {
        Output::SoundCard | Output::Null => store.streaming(media_store::Streaming::at(config.rate)),
        Output::Offline => store,
    };
    let media: MediaStoreRef = Arc::new(Traced(store));
    // Rendering offline, lighting is evaluated inside its processors (the
    // same frames every render); playing, on the lighting tick's thread.
    let lighting = if matches!(config.output, Output::Offline) { LightingSource::offline() } else { LightingSource::default() };
    let video = video_items().map_err(|why| DeviceError::Driver(format!("the video reader couldn't start: {why}")))?;
    let video_writer = Arc::new(system_video_writer::SystemWriter::new());
    let lights = dmx_outlet::Source::default();
    let pictures = Pictures::default();
    let mix = Arc::new(Mutex::new(Mix {
        graph,
        live: Live {
            control: midi_in_control,
            ports: None,
            taps: BTreeMap::new(),
            recording: false,
            outs: BTreeMap::new(),
        },
        lead: Lead::default(),
        kinds: kinds_with(&media, config.rate, &lighting, &video),
        lighting,
        lights: lights.clone(),
        pictures: pictures.clone(),
        applied: project_graph::fixed(),
        nodes,
        master,
        faders: BTreeMap::new(),
        sends: BTreeMap::new(),
        meters: meters.clone(),
        players: BTreeMap::new(),
        rate: config.rate,
        effects: BTreeMap::new(),
        hosting,
        max_frames: config.block_frames,
        channels: config.channels,
        uncommitted: false,
        input,
        inputs: BTreeMap::new(),
        taps: BTreeMap::new(),
        made_effects: 0,
    }));
    // A peer no other engine has: two engines can share one session.
    let session = SessionHistory::new(session_history::fresh_peer());
    let following = mix.clone();
    session.on_change(move |project| following.lock().unwrap_or_else(PoisonError::into_inner).follow(project));

    let clock: ClockRef = Arc::new(Traced(system_clock::SystemClock::new()));
    let dmx = dmx_outlet::Target::default();
    if config.dmx == DmxOutput::Network {
        let network: DmxOutRef = Arc::new(Traced(dmx_artnet::service::ArtnetOut::new("Studio", dmx_artnet::BindAddrs::default())));
        dmx.set(Some(network));
    }
    #[expect(clippy::cast_precision_loss, reason = "a DMX rate is at most 44")]
    let forwarding = dmx_outlet::Forwarding::start(lights.clone(), dmx.clone(), clock.clone(), show_player::DEFAULT_RATE_HZ as f32);
    // Alone until it shares or connects (or the app attaches a carrier);
    // the network to do either is the app's (`set_session_network`).
    let session_host = session_host::Host::new(Arc::new(Traced(session.clone())), session_history::fresh_peer(), None, 0.0);
    let media_folder = Arc::new(Mutex::new(String::from(".")));
    let mixdown = Arc::new(mixdown::EngineMixdown {
        mix: Arc::clone(&mix),
        slept: Arc::default(),
        project: Arc::new(Traced(session.clone())),
        session: session.clone(),
        media_folder: media_folder.clone(),
        config,
    });
    let history: history::HistoryStoreRef = Arc::new(Traced(session.clone()));
    let files: project_file::ProjectFilesRef = Arc::new(Traced(session.clone()));
    let jobs: jobs::JobsRef = Arc::new(Traced(job_board::EngineJobs::new()));
    let live_taps = Arc::new(taps::EngineTaps {
        mix: Arc::clone(&mix),
        project: Arc::new(Traced(session.clone())),
        rate: config.rate.hz(),
    });
    let peaks: media::PeakStoreRef = Arc::new(Traced(peak_store::PeakFiles::new(media.clone()).with_jobs(jobs.clone())));
    let peak_builder = Arc::new(peaks::Builder::start(peaks.clone()));
    let streaming: media_streaming::StreamingRef = Arc::new(Traced(streaming_store::StreamingStore::new(".", media.clone(), peaks.clone())));
    {
        let builder = peak_builder.clone();
        session.on_change(move |project| builder.want(project));
    }
    Ok(Engine {
        clock,
        transport: Arc::new(Traced(transport)),
        project: Arc::new(Traced(session.clone())),
        session,
        editor: Arc::new(Traced(editing_engine::EditingEngine::new(media.clone()).with_jobs(jobs.clone()))),
        listening: Arc::new(Traced(
            render_engine::RenderEngine::new(mixdown.clone())
                .with_jobs(jobs.clone())
                .with_live_taps(live_taps),
        )),
        history,
        files,
        jobs,
        readings: Mutex::new((0, engine_readings::Health::default())),
        mixdown,
        media_folder,
        media,
        video: video.clone(),
        capture: Mutex::new(Capture {
            device: None,
            recorder: video_recorder::VideoRecorder::new(video_writer.clone()).map_err(|why| DeviceError::Driver(format!("the video writer couldn't start: {why}")))?,
        }),
        video_writer,
        peaks,
        peak_builder,
        streaming,
        config,
        workers,
        audio_priority,
        mix,
        meters,
        device: warmed(device),
        setlists: warmed(None),
        accounts: Mutex::new(None),
        rooms: Mutex::new(None),
        session_service: Arc::new(Traced(session_host.clone())),
        session_host,
        timelines: Mutex::default(),
        presets: Mutex::new(Arc::new(Traced(preset_library::PresetFiles::in_memory()))),
        settings: Mutex::new(Arc::new(Traced(device_settings_file::SettingsFile::in_memory(actions::is_action)))),
        play_started: Mutex::new(None),
        midi: Mutex::new(MidiHost::default()),
        surfaces: Mutex::new(Hosted {
            host: surface_host::SurfaceHost::new(actions::is_action),
            heard: BTreeMap::new(),
        }),
        link: Mutex::new(LinkHost::default()),
        changes: Mutex::new(changes::ChangeLog::default()),
        applied: tokio::sync::broadcast::Sender::new(1024),
        dmx,
        lights,
        _forwarding: forwarding,
        pictures,
        golden: golden_template::golden(),
        recorder,
        midi_clock: midi_ports::Clock::monotonic(),
    })
}

/// A mutex locked once already: on macOS std's first lock of a mutex
/// allocates its pthread mutex (`std::sys::sync::once_box::OnceBox::
/// initialize`, 64 bytes), and these are locked on the render path
/// (`Engine::render_into`, `Engine::render_part`), where nothing may
/// allocate. Linux's futex mutex needs no box.
fn warmed<T>(value: T) -> Mutex<T> {
    let lock = Mutex::new(value);
    drop(lock.lock().unwrap_or_else(PoisonError::into_inner));
    lock
}

/// How long the recorder's writer may fall behind, in seconds of every
/// input recording at once.
const RECORD_HEADROOM: f64 = 10.0;

/// The scan's helper (`clap-scan`): beside this program, or one folder up
/// (cargo puts tests in `deps/`).
fn scan_helper() -> PathBuf {
    let name = format!("clap-scan{}", std::env::consts::EXE_SUFFIX);
    let here = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).unwrap_or_default();
    let beside = here.join(&name);
    match (beside.exists(), here.parent()) {
        (false, Some(up)) if up.join(&name).exists() => up.join(&name),
        _ => beside,
    }
}

/// Leading over MIDI from the graph.
#[derive(Default)]
struct Lead {
    leading: midi_ports::lead::Leading,
    node: Option<(midi_ports::live::OutId, rtrb::Producer<midi_ports::lead::Leading>)>,
}

impl Lead {
    fn set(&mut self, leading: midi_ports::lead::Leading) {
        self.leading = leading;
        if let Some((_, tell)) = &mut self.node {
            let _ = tell.push(leading);
        }
    }
}

/// The MIDI ports, once open, and the settings asked for before.
#[derive(Default)]
struct MidiHost {
    ports: Option<Arc<midi_ports::MidiPorts>>,
    pending: midi_device::MidiState,
}

impl MidiHost {
    fn state(&self) -> midi_device::MidiState {
        use midi_device::MidiDevice as _;
        self.ports.as_ref().map_or_else(|| self.pending.clone(), |ports| ports.state())
    }
}

/// Every setting in `state` as the actions that make it.
fn settings_of(state: &midi_device::MidiState) -> Vec<midi_device::MidiDeviceAction> {
    use midi_device::MidiDeviceAction as A;
    let mut actions = Vec::new();
    for (port, input) in &state.inputs {
        actions.push(A::SetInputChannels { port: port.clone(), channels: input.channels });
        actions.push(A::MapInputChannel { port: port.clone(), to: input.map_to });
        actions.push(A::SetInputSync { port: port.clone(), clock: input.clock, transport: input.transport });
        actions.push(A::EnableInput { port: port.clone(), enabled: input.enabled });
    }
    for (port, output) in &state.outputs {
        actions.push(A::SetOutputSync { port: port.clone(), clock: output.clock, transport: output.transport });
        actions.push(A::EnableOutput { port: port.clone(), enabled: output.enabled });
    }
    actions
}

/// Control surfaces, and what each has said (stamped) not yet handled.
struct Hosted {
    host: surface_host::SurfaceHost,
    heard: BTreeMap<String, std::sync::mpsc::Receiver<(u64, Vec<u8>)>>,
}

/// The transport link and what follows a clock over MIDI.
#[derive(Default)]
struct LinkHost {
    link: transport_link::Link,
    clock: midi_sync::ClockFollower,
    mtc: midi_sync::MtcFollower,
    heard: Option<std::sync::mpsc::Receiver<(u64, Vec<u8>)>>,
    listening: Option<midi_device::PortId>,
}

/// Tracks' MIDI inputs: the control side of the audio thread's MIDI in.
struct Live {
    control: midi_ports::live::MidiInControl,
    ports: Option<Arc<midi_ports::MidiPorts>>,
    taps: BTreeMap<TrackId, (midi_ports::live::TapId, midi_ports::live::Route, Arc<std::sync::atomic::AtomicU8>)>,
    /// Tracks' MIDI outputs: each one's ring, where it sends, and where to
    /// tell it another.
    outs: BTreeMap<TrackId, (midi_ports::live::OutId, midi_ports::track_out::Sending, rtrb::Producer<midi_ports::track_out::Sending>)>,
    /// A recording is under way: an armed track on auto hears its input
    /// (the recording contract's `hears_input`), stopped or playing.
    recording: bool,
}

impl Live {
    /// What a track's input takes: `device` is the n-th MIDI input the
    /// computer lists (REAPER's device number), none every input; one that
    /// isn't open takes nothing.
    fn route(&self, strip: &mixer::Strip) -> midi_ports::live::Route {
        let (device, channel) = match strip.input {
            Some(mixer::Input::Midi { device, channel }) => (device, channel),
            _ => (None, None),
        };
        let slot = device.map(|n| {
            self.ports
                .as_ref()
                .and_then(|ports| {
                    let listed = ports.listed();
                    let port = listed.ports.iter().filter(|port| port.direction == midi_device::Direction::Input).nth(usize::from(n))?.id.clone();
                    ports.input_slot(&port)
                })
                .unwrap_or(usize::MAX)
        });
        midi_ports::live::Route { slot, channel }
    }

    /// When a track's input is heard: always when monitoring is on, while
    /// stopped when it's auto and the track is armed (tape style).
    fn heard(strip: &mixer::Strip, recording: bool) -> midi_ports::live::Heard {
        use midi_ports::live::Heard;
        match strip.monitoring {
            mixer::Monitoring::On => Heard::Always,
            mixer::Monitoring::Auto if strip.armed && recording => Heard::Always,
            mixer::Monitoring::Auto if strip.armed => Heard::WhileStopped,
            mixer::Monitoring::Auto | mixer::Monitoring::Off => Heard::Never,
        }
    }

    fn tap(&mut self, track: TrackId, project: &ProjectState) -> Option<midi_ports::live::LiveInput> {
        let strip = project.mixer.strip(track);
        let route = self.route(&strip);
        let (tap, node, hearing) = self.control.tap(route, Live::heard(&strip, self.recording))?;
        self.taps.insert(track, (tap, route, hearing));
        Some(node)
    }

    fn untap(&mut self, track: TrackId) {
        if let Some((tap, _, _)) = self.taps.remove(&track) {
            self.control.untap(tap);
        }
    }

    /// Where a track's MIDI goes out: `device` is the n-th MIDI output the
    /// computer lists (REAPER's device number); one that isn't open,
    /// nowhere.
    fn sending(&self, strip: &mixer::Strip) -> midi_ports::track_out::Sending {
        use midi_ports::track_out::Sending;
        let Some(mixer::MidiOutput { device, channel }) = strip.midi_output else {
            return Sending::default();
        };
        let slot = self.ports.as_ref().and_then(|ports| {
            let listed = ports.listed();
            let port = listed.ports.iter().filter(|port| port.direction == midi_device::Direction::Output).nth(usize::from(device))?.id.clone();
            ports.output_slot(&port).and_then(|slot| u16::try_from(slot).ok())
        });
        Sending { slot, channel }
    }

    fn out(&mut self, track: TrackId, project: &ProjectState) -> Option<midi_ports::track_out::TrackOut> {
        let sending = self.sending(&project.mixer.strip(track));
        let (out, to) = self.control.out()?;
        let (node, tell) = midi_ports::track_out::track_out(to, sending);
        self.outs.insert(track, (out, sending, tell));
        Some(node)
    }

    fn unout(&mut self, track: TrackId) {
        if let Some((out, _, _)) = self.outs.remove(&track) {
            self.control.unout(out);
        }
    }

    /// Each tap's route and hearing, and each output's port, as its strip
    /// says now.
    fn follow(&mut self, project: &ProjectState) {
        let outs: Vec<TrackId> = self.outs.keys().copied().collect();
        for track in outs {
            let sending = self.sending(&project.mixer.strip(track));
            let Some((_, held, tell)) = self.outs.get_mut(&track) else { continue };
            if *held != sending && tell.push(sending).is_ok() {
                *held = sending;
            }
        }
        let tracks: Vec<TrackId> = self.taps.keys().copied().collect();
        for track in tracks {
            let strip = project.mixer.strip(track);
            let route = self.route(&strip);
            let Some((tap, held, hearing)) = self.taps.get_mut(&track) else { continue };
            midi_ports::live::set_heard(hearing, Live::heard(&strip, self.recording));
            if *held != route && self.control.route(*tap, route) {
                *held = route;
            }
        }
    }
}

/// Add the engine's own processors, through the graph's meters, and
/// connect them as `project-graph`'s fixed part says. Returns the node each
/// is.
fn wire(
    graph: &mut GraphController,
    transport: transport_engine::TransportProcessor,
    metronome: Metronome,
    master: strip_fader::StripFaderProcessor,
    meters: &Meters,
) -> Result<BTreeMap<Role, NodeId>, GraphError> {
    let (master_meter, master_meter_processor) = strip_meter::StripMeter::new();
    meters.set_master(master_meter);
    let nodes = BTreeMap::from([
        (Role::Transport, graph.add(transport)?),
        (Role::Metronome, graph.add(metronome)?),
        (Role::Master, graph.add(master)?),
        (Role::Outlet, graph.add_outlet::<Audio>()?),
        (Role::MasterMeter, graph.add(master_meter_processor)?),
    ]);
    for connection in project_graph::fixed().connections() {
        graph.connect(nodes[&connection.from], connection.output, nodes[&connection.to], connection.input)?;
    }
    graph.commit()?;
    Ok(nodes)
}

/// Which input a track's input node takes and when it's heard, as its
/// strip says: always when monitoring is on; on auto (armed), while
/// recording, else while stopped (tape style, as a MIDI input's).
fn input_hearing(strip: &mixer::Strip, recording: bool) -> device_input::Hearing {
    use device_input::Heard;
    let channel = match strip.input {
        Some(mixer::Input::Audio { channel }) => channel,
        _ => 0,
    };
    let heard = match strip.monitoring {
        mixer::Monitoring::On => Heard::Always,
        mixer::Monitoring::Auto if strip.armed && recording => Heard::Always,
        mixer::Monitoring::Auto if strip.armed => Heard::WhileStopped,
        mixer::Monitoring::Auto | mixer::Monitoring::Off => Heard::Never,
    };
    device_input::Hearing { channel, heard }
}

impl Mix {
    /// Each track input node's channel and hearing, as its strip says now.
    fn follow_inputs(&mut self, project: &ProjectState) {
        for (track, controller) in &self.inputs {
            controller.follow(input_hearing(&project.mixer.strip(*track), self.live.recording));
        }
    }

    /// Each hosted effect's state as its host saves it now, by node: what
    /// a copy of the song loads into instances of its own.
    fn plugin_states(&self) -> Vec<(Effect, plugin_host::State)> {
        let Some(hosting) = &self.hosting else { return Vec::new() };
        self.effects
            .iter()
            .filter_map(|(id, node)| Some((*id, hosting.host.save_state(node.instance?).ok()?)))
            .collect()
    }

    /// Hosted plug-ins' latencies as their host reports them now: one that
    /// restarted for a new latency while it played (nothing in the project
    /// changed) is compensated from the commit here, its new instance
    /// playing from that block (`clap-host`'s swap waits for the grant).
    fn follow_hosted_latencies(&mut self) {
        let Some(hosting) = &self.hosting else { return };
        for (id, node) in &mut self.effects {
            let Some(instance) = node.instance else { continue };
            let Ok(now) = hosting.host.instance(instance) else { continue };
            node.latency = now.latency.0;
            let compensated = if node.on { node.latency } else { 0 };
            if let Some(at) = self.nodes.get(&Role::Effect(*id))
                && self.graph.latency_of(*at) != Some(compensated)
                && self.graph.set_latency(*at, compensated).is_ok()
            {
                self.uncommitted = true;
            }
        }
        if self.uncommitted && self.graph.commit().is_ok() {
            self.uncommitted = false;
        }
    }

    /// Follow the project: make the graph `project-graph` describes for it
    /// (only what changed), tell each fader its track's mix and each player
    /// its items.
    fn follow(&mut self, project: &ProjectState) {
        let plays: Vec<Plays> = self
            .kinds
            .players()
            .map(|part| Plays {
                kind: part.kind(),
                outputs: part.outputs(),
            })
            .collect();
        let hosting = self.hosting.as_deref();
        let takes = |block: &signal::Block| Some(effects::takes(block, hosting));
        let makes = Makes {
            players: &plays,
            effect: &takes,
            midi_out: &effects::midi_out,
            key_in: &effects::key_in,
        };
        let mut next = project_graph::describe(project, &makes);
        // The open live taps, by edges off the strips' nodes.
        project_graph::place_taps(&mut next, project, &makes, self.taps.keys().copied());
        // Leading a clock is the computer's setting, not the project's.
        if self.lead.leading.clock.is_some() || self.lead.leading.mtc.is_some() {
            next.connect(Role::Transport, "timeline", Role::ClockOut, "timeline");
        }
        // An effect given another processor (or state) is made again; so
        // is one run in a chain of its block whenever the block changes
        // (its values are in the chain it was made from).
        let remade: Vec<Role> = self
            .effects
            .iter()
            .filter(|(id, node)| {
                project_graph::effects::find(&project.effects, **id).is_some_and(|run| {
                    let alone = |block: &signal::Block| (!effects::by_its_processor(block)).then(|| effects::chain_of_one(block));
                    run.block.kind.processor() != node.made.kind.processor()
                        || run.block.state != node.made.state
                        || alone(&run.block) != alone(&node.made)
                })
            })
            .map(|(id, _)| Role::Effect(*id))
            .collect();
        if !remade.is_empty() {
            let gone = Changes {
                remove: remade,
                add: Vec::new(),
                disconnect: Vec::new(),
                connect: Vec::new(),
            };
            self.change(&gone, project).expect("removing nodes the graph holds");
            self.applied = self.applied.with(&gone);
            self.uncommitted = true;
        }
        let changes = self.applied.changes_to(&next);
        if !changes.is_empty() {
            self.change(&changes, project).expect("project-graph describes a graph that builds, and it has room");
            self.applied = next;
            self.uncommitted = true;
        }
        // Busy only while the real-time side hasn't run since several
        // changes; what's staged goes with the next commit.
        if self.uncommitted && self.graph.commit().is_ok() {
            self.uncommitted = false;
        }
        self.live.follow(project);
        self.master
            .follow(automate::master_settings(project), automate::master_lanes(project));
        self.follow_inputs(project);
        for (id, fader) in &mut self.faders {
            fader.follow(automate::track_settings(project, *id), automate::track_lanes(project, *id));
        }
        for (id, send) in &mut self.sends {
            send.follow(automate::send_settings(project, *id), automate::send_lanes(project, *id));
        }
        for (id, node) in &mut self.effects {
            let Some(run) = project_graph::effects::find(&project.effects, *id) else { continue };
            if let Some(controller) = &node.controller {
                controller.follow(run.on, run.wet);
                // Its automation, sent when it changed (a busy queue: the next follow).
                let lanes = match id {
                    Effect::Block(block) => automate::effect_lanes(project, *block),
                    Effect::Chain(_) => Vec::new(),
                };
                controller.collect();
                if lanes != node.lanes && controller.play(effect_slot::Lanes::new(lanes.clone())).is_ok() {
                    node.lanes = lanes;
                }
            }
            if run.block.params != node.made.params {
                if let Some(latency) = (node.parameters)(&run.block.params) {
                    node.latency = latency;
                }
                // New values wake an effect asleep.
                if let Some(controller) = &node.controller {
                    controller.touch();
                }
                node.made.params.clone_from(&run.block.params);
            }
            // A hosted plug-in's latency is its own: one that restarted
            // for a new latency reports it here (and on the report timer).
            if let (Some(instance), Some(hosting)) = (node.instance, &self.hosting)
                && let Ok(now) = hosting.host.instance(instance)
            {
                node.latency = now.latency.0;
            }
            node.on = run.on;
            // The latency compensated for the slot: its effect's while it's
            // on, none while it's bypassed (the old engine's rule). A change
            // is compensated from the commit below, the slot and the paths
            // around it moving on the same block.
            let compensated = if node.on { node.latency } else { 0 };
            if let Some(at) = self.nodes.get(&Role::Effect(*id))
                && self.graph.latency_of(*at) != Some(compensated)
                && self.graph.set_latency(*at, compensated).is_ok()
            {
                self.uncommitted = true;
            }
        }
        if self.uncommitted && self.graph.commit().is_ok() {
            self.uncommitted = false;
        }
        let envelopes = automate::item_envelopes(project);
        let song = Song {
            tempo: &project.tempo,
            timebases: &project.timebases,
            envelopes: &envelopes,
        };
        if self.players.keys().any(|(_, kind)| *kind == lighting_item::KIND) {
            let stage = show_cook::Stage::from_project(&project.patch, &project.fixtures, &project.show);
            self.lighting.set(stage, &project.show.lists);
        }
        for ((id, kind), player) in &self.players {
            let muted = plays
                .iter()
                .find(|plays| plays.kind == *kind)
                .is_some_and(|plays| project_graph::muted_with_its_fader(project, *id, plays));
            if muted {
                player.follow(&[], &song);
                continue;
            }
            let on_track = project.items.on(*id).filter(|item| item.kind == *kind);
            // What sounds: each item through its takes and the track's
            // lanes, cut by the kind's own rule (only audio has one yet).
            let sounding: Vec<item::Item> = if *kind == audio_item::KIND {
                let lanes = project.compings.get(Owner::Track(*id));
                audio_item::comp::pieces(on_track, lanes, |item| project.compings.get(Owner::Item(item)))
            } else {
                on_track.cloned().collect()
            };
            let items: Vec<&item::Item> = sounding.iter().filter(|item| self.kinds.plays(item)).collect();
            player.follow(&items, &song);
        }
    }

    /// Make `changes`: break, remove, add, connect.
    fn change(&mut self, changes: &Changes<Role>, project: &ProjectState) -> Result<(), GraphError> {
        for connection in &changes.disconnect {
            self.graph
                .disconnect(self.nodes[&connection.from], connection.output, self.nodes[&connection.to], connection.input)?;
        }
        for role in &changes.remove {
            if let Some(node) = self.nodes.remove(role) {
                self.graph.remove(node)?;
            }
            match *role {
                Role::Fader(track) => {
                    self.faders.remove(&track);
                }
                Role::MidiInput(track) => self.live.untap(track),
                Role::Input(track) => {
                    self.inputs.remove(&track);
                }
                // Its entry went when it closed: nothing holds its ring but the reader's.
                Role::LiveTap(_) => {}
                Role::MidiOutput(track) => self.live.unout(track),
                Role::ClockOut => {
                    if let Some((out, _)) = self.lead.node.take() {
                        self.live.control.unout(out);
                    }
                }
                Role::Player { track, kind } => {
                    self.players.remove(&(track, kind));
                }
                Role::Effect(slot) => {
                    let instance = self.effects.remove(&slot).and_then(|node| node.instance);
                    if let (Some(instance), Some(hosting)) = (instance, &self.hosting) {
                        // Gone from the graph already; a host that lost it has nothing to free.
                        let _ = hosting.host.release(instance);
                    }
                }
                Role::LightingOutlet => self.lights.set(None),
                Role::Send(send) => {
                    self.sends.remove(&send);
                }
                Role::Meter(track) => self.meters.remove(track),
                Role::Transport
                | Role::Metronome
                | Role::Master
                | Role::Outlet
                | Role::MasterMeter
                | Role::MidiOutlet(_)
                | Role::Click(_) => {}
                Role::VideoOutlet(track) => {
                    self.pictures.lock().unwrap_or_else(PoisonError::into_inner).remove(&track);
                }
            }
        }
        for role in &changes.add {
            let node = self.make(*role, project)?;
            self.nodes.insert(*role, node);
        }
        for connection in &changes.connect {
            self.graph
                .connect(self.nodes[&connection.from], connection.output, self.nodes[&connection.to], connection.input)?;
        }
        Ok(())
    }

    /// Make the processor for `role` and add it to the graph.
    fn make(&mut self, role: Role, project: &ProjectState) -> Result<NodeId, GraphError> {
        match role {
            Role::Fader(track) => {
                let (fader, processor) = StripFader::new(strip_fader::Settings::SILENT, self.rate);
                self.faders.insert(track, Fader::new(fader));
                self.graph.add(processor)
            }
            Role::Meter(track) => {
                let (meter, processor) = strip_meter::StripMeter::new();
                self.meters.insert(track, meter);
                self.graph.add(processor)
            }
            Role::Send(send) => {
                let (fader, processor) = StripFader::new(automate::send_settings(project, send), self.rate);
                self.sends.insert(send, Fader::new(fader));
                self.graph.add(processor)
            }
            Role::ClockOut => {
                let (out, to) = self.live.control.out().ok_or(GraphError::Full {
                    capacity: midi_ports::live::OUTS,
                })?;
                let (node, tell) = midi_ports::lead::clock_out(to, self.lead.leading);
                self.lead.node = Some((out, tell));
                self.graph.add(node)
            }
            Role::MidiOutput(track) => {
                let node = self.live.out(track, project).ok_or(GraphError::Full {
                    capacity: midi_ports::live::OUTS,
                })?;
                self.graph.add(node)
            }
            Role::MidiInput(track) => {
                let node = self.live.tap(track, project).ok_or(GraphError::Full {
                    capacity: midi_ports::live::TAPS,
                })?;
                self.graph.add(node)
            }
            Role::LiveTap(place) => {
                let tapped = self.taps.get_mut(&place).expect("a tap is placed only while it's open");
                let (node, reader) = live_tap::live_tap(tapped.keep);
                tapped.reader = Some(reader);
                self.graph.add(node)
            }
            Role::Input(track) => {
                let hearing = input_hearing(&project.mixer.strip(track), self.live.recording);
                let (controller, node) = device_input::TrackInput::new(self.input.clone(), hearing);
                self.inputs.insert(track, controller);
                self.graph.add(node)
            }
            Role::Player { track, kind } => {
                let part = self
                    .kinds
                    .players()
                    .find(|part| part.kind() == kind)
                    .expect("a player is described only for a kind that has one");
                let (processor, player) = part.player();
                self.players.insert((track, kind), player);
                self.graph.add_boxed(processor)
            }
            Role::MidiOutlet(_) => self.graph.add_outlet::<Midi>(),
            // The universes it holds are offered to the DMX output.
            Role::LightingOutlet => {
                let (outlet, processor) = dmx_outlet::DmxOutlet::pair();
                self.lights.set(Some(outlet));
                self.graph.add(processor)
            }
            // Its frames, kept stamped for a display (`Engine::picture_at`).
            Role::VideoOutlet(track) => {
                let (showing, outlet) = video_outlet::VideoOutlet::pair();
                self.pictures.lock().unwrap_or_else(PoisonError::into_inner).insert(track, showing);
                self.graph.add(outlet)
            }
            Role::Click(_) => self.graph.add(ClickInstrument::new(self.rate)),
            Role::Transport | Role::Metronome | Role::Master | Role::Outlet | Role::MasterMeter => {
                unreachable!("the engine's own processors are made once, by `wire`")
            }
            Role::Effect(id) => {
                let run = project_graph::effects::find(&project.effects, id).expect("an effect is described only for a node the project's chains have");
                let block = run.block.into_owned();
                let hosting = self.hosting.as_deref();
                let making = effects::Making {
                    rate: self.rate,
                    max_frames: self.max_frames,
                };
                self.made_effects += 1;
                let (processor, node) = match effects::make_caught(&block, hosting, making) {
                    Ok(made) => {
                        let latency = processor::Processor::latency(&*made.processor);
                        let (controller, processor) =
                            EffectSlot::with_most_latency(made.processor, self.rate, self.channels, run.on, run.wet, made.most_latency);
                        let status = EffectStatus::Ready {
                            name: processor::Processor::name(&processor),
                            latency,
                        };
                        (Box::new(processor) as Box<dyn processor::Processor>, EffectNode {
                            // Its values follow (a chain of it alone holds its own).
                            made: match effects::by_its_processor(&block) {
                                true => signal::Block { params: BTreeMap::new(), ..block },
                                false => block,
                            },
                            controller: Some(controller),
                            parameters: made.parameters,
                            latency,
                            on: run.on,
                            collect: made.collect,
                            lanes: Vec::new(),
                            instance: made.instance,
                            status,
                        })
                    }
                    Err(why) => {
                        tracing::warn!(node = ?id, effect = %block.kind.processor(), %why, "effect unavailable: its sound passes through");
                        (effects::unavailable(effects::takes(&block, hosting)), EffectNode {
                            made: block,
                            controller: None,
                            parameters: Box::new(|_| None),
                            latency: 0,
                            on: run.on,
                            collect: Box::new(|| {}),
                            lanes: Vec::new(),
                            instance: None,
                            status: EffectStatus::Unavailable { why },
                        })
                    }
                };
                self.effects.insert(id, node);
                self.graph.add_boxed(processor)
            }
        }
    }
}

impl Engine {
    /// Run any action. **Every** front end comes through here: the HTTP
    /// route, MCP, the command line, a test. An audio item's own action
    /// becomes the item action its contract says it is.
    pub fn execute(&self, action: EngineAction) -> Result<(), EngineError> {
        if let EngineAction::Transport(action) = action {
            return Ok(self.move_transport(action)?);
        }
        let mut actions = document_actions(&self.project.state(), &action)?;
        match actions.len() {
            1 => Ok(self.project.execute(actions.remove(0))?),
            _ => Ok(self.project.execute_all(actions)?),
        }
    }

    /// Run a batch: every step checked against the document the ones
    /// before it leave, then all of them as one step (one undo), or none
    /// and the step that was refused. `if_revision` guards it against a
    /// document that moved on.
    pub fn run_batch(&self, batch: actions::Batch) -> Result<u64, actions::BatchError> {
        use actions::{BatchError, Refusal};
        batch.check()?;
        let now = self.changes().revision();
        if let Some(expected) = batch.if_revision
            && expected != now
        {
            return Err(BatchError::Stale { expected, now });
        }
        let mut state = self.project.state();
        let mut all: Vec<ProjectAction> = Vec::new();
        let refused = |step: usize, why: Refusal| BatchError::Refused { step, why: Box::new(why) };
        for (step, action) in batch.actions.iter().enumerate() {
            let engine_action = engine_action_of(action).ok_or(BatchError::NotADocumentEdit {
                step,
                name: action.name().to_string(),
            })?;
            let mine = document_actions(&state, &engine_action).map_err(|why| refused(step, why.into()))?;
            state = state.apply_all(&mine).map_err(|why| refused(step, why.into()))?;
            all.extend(mine);
        }
        let last = batch.actions.len() - 1;
        self.project.execute_all(all).map_err(|why| refused(last, why.into()))?;
        let names = batch.actions.iter().map(|action| action.name().to_string());
        Ok(self.record(batch.by, names.collect(), batch.label))
    }

    fn changes(&self) -> std::sync::MutexGuard<'_, changes::ChangeLog> {
        self.changes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One document step by `by` that ran `names`: numbered, kept, told to
    /// every subscriber. Its revision.
    fn record(&self, by: session::Author, names: Vec<String>, label: Option<String>) -> u64 {
        use history::HistoryStore as _;
        self.history.record(history::NewStep {
            by: history::By {
                person: by.person.0,
                device: by.device.0,
            },
            action: names.first().cloned(),
            label: label.clone().unwrap_or_else(|| names.join(", ")),
            kind: if names.iter().any(|name| name.starts_with("history.")) { history::ChangeKind::Undo } else { history::ChangeKind::Song },
            when: history::When(now_seconds()),
            ..history::NewStep::default()
        });
        self.record_change(by, names, label)
    }

    /// A document step in the engine's change log only: one the history
    /// has kept itself (a restore).
    fn record_change(&self, by: session::Author, names: Vec<String>, label: Option<String>) -> u64 {
        let mut log = self.changes();
        let revision = log.revision();
        let (next, applied) = log.record(by, names, label);
        *log = next;
        for one in applied {
            // Nobody subscribed is not a failure.
            let _ = self.applied.send(one);
        }
        revision
    }

    /// Run any request, from any front end: an action of any contract,
    /// by name, and who it's by. What this engine holds runs; a read
    /// answers with what it read; anything else is refused as not served
    /// here, by name. Undo is the document's single history today, so the
    /// request's author isn't used yet (`actions::Request`).
    pub fn run(&self, request: actions::Request) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, ActionError, Refusal, read::ReadAction};
        let action = request.action;
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        let not_served = || {
            Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })
        };
        // A document step is numbered for whoever follows the document.
        let steps = action.is_document_edit() || matches!(action, Action::History(_));
        let ran = match &action {
            Action::Track(_)
            | Action::Item(_)
            | Action::Tempo(_)
            | Action::Marker(_)
            | Action::Routing(_)
            | Action::Mixer(_)
            | Action::Automation(_)
            | Action::Comping(_)
            | Action::Takes(_)
            | Action::Recording(_)
            | Action::Group(_)
            | Action::MixSnapshot(_)
            | Action::Timebase(_)
            | Action::Editing(_)
            | Action::Fixture(_)
            | Action::Patch(_)
            | Action::Show(_)
            | Action::Grouped(_)
            | Action::Effects(_)
            | Action::EffectsMove(_)
            | Action::TrackMarks(_)
            | Action::PointsOfInterest(_)
            | Action::MixVariants(_)
            | Action::CompHolds(_)
            | Action::SongKey(_)
            | Action::SongChart(_)
            | Action::VocalLeveling(_)
            | Action::AutomationItems(_)
            | Action::LiveTracks(_)
            | Action::History(_) => {
                let project = action.project().expect("each of these is a project action");
                // Through `execute`, so an item linked to another takes it along.
                self.execute(EngineAction::Project(project)).map(|()| None).map_err(Refusal::from)
            }
            // Stopping while recording ends the recording too (its takes in,
            // one step): a stop never leaves one running.
            Action::Transport(TransportAction::Stop) if self.recorder.state().recording() => self
                .run_recorder(recording::RecorderAction::StopRecording, request.by)
                .map_err(Refusal::Recording),
            Action::Transport(action) => self.move_transport(action.clone()).map(|()| None).map_err(Refusal::from),
            // The work going on: listed, and stopped where it can stop.
            // Songs streamed in, the quality heard, stems, and songs
            // prepared to share: this device's streaming store.
            // Video recorded into the session from the capture device.
            Action::VideoCapture(asked) => self.capture_video(asked).map_err(Refusal::VideoCapture),
            Action::Streaming(asked) => {
                use media_streaming::{Streaming as _, StreamingAction as Asked};
                let streaming = &self.streaming;
                match asked {
                    Asked::ReadStreams { song, top } => Ok(answer(serde_json::to_value(streaming.streams(song.clone(), *top)))),
                    Asked::ReadStreamQuality => Ok(answer(serde_json::to_value(streaming.quality()))),
                    Asked::SetStreamQuality { quality } => Ok(answer(serde_json::to_value(streaming.set_quality(*quality)))),
                    Asked::LoadMultitracks => Ok(answer(serde_json::to_value(streaming.load_multitracks()))),
                    Asked::PrepareForSharing(prepare) => streaming.prepare(prepare.clone()).map(|prepared| answer(serde_json::to_value(prepared))).map_err(Refusal::Streaming),
                }
            }
            Action::Jobs(asked) => {
                use jobs::Jobs as _;
                let answered = match asked {
                    jobs::JobsAction::ListJobs => Ok(jobs::JobsAnswer::Jobs(self.jobs.list())),
                    jobs::JobsAction::CancelJob { id } => self.jobs.cancel(*id).map(|()| jobs::JobsAnswer::Cancelled { id: *id }),
                };
                answered.map(|answered| answer(serde_json::to_value(answered))).map_err(Refusal::Jobs)
            }
            // The chart the song shows (its own, or generated from its
            // sections and tempo map), and where it is now or at `at`.
            Action::Read(ReadAction::GetChart) => Ok(answer(serde_json::to_value(self.chart().summary))),
            Action::Read(ReadAction::GetChartAt { at }) => {
                let at = at.unwrap_or_else(|| self.playhead());
                Ok(answer(serde_json::to_value(self.chart().at(at))))
            }
            // The engine's own readings, from its meters.
            Action::Read(ReadAction::GetPerformance { sort, limit }) => {
                let mut meter = self.performance();
                let order: Vec<performance_meter::TrackLoad> =
                    meter.tracks_by(*sort, limit.map(|limit| limit as usize)).into_iter().cloned().collect();
                meter.tracks = order;
                Ok(answer(serde_json::to_value(meter)))
            }
            Action::Read(ReadAction::GetAudioHealth) => Ok(answer(serde_json::to_value(self.audio_health()))),
            // The computer's MIDI ports: their settings, kept until the
            // ports open when they aren't yet.
            Action::MidiDevice(change) => self.midi_device(change).map(|state| answer(serde_json::to_value(state))),
            // Control surfaces: hosted, heard and shown in `surface_tick`.
            Action::ControlSurface(change) => self.control_surface(change).map(|surfaces| answer(serde_json::to_value(surfaces))),
            // Keeping time with the outside over MIDI.
            Action::TransportLink(change) => self.transport_link(change).map(|link| answer(serde_json::to_value(link))),
            // This device's settings: kept in its file, answered by group.
            Action::KeyBindings(keys) => self
                .change_settings(device_settings::DeviceAction::KeyBindings(keys.clone()))
                .map(|settings| answer(serde_json::to_value(settings.key_bindings))),
            Action::TransportPreferences(preference) => self
                .change_settings(device_settings::DeviceAction::Transport(*preference))
                .map(|settings| answer(serde_json::to_value(settings.transport))),
            Action::RenderAhead(ahead) => self
                .change_settings(device_settings::DeviceAction::RenderAhead(ahead.clone()))
                .map(|settings| answer(serde_json::to_value(settings.render_ahead))),
            Action::AudioOutput(output) => self
                .change_settings(device_settings::DeviceAction::Output(output.clone()))
                .map(|settings| answer(serde_json::to_value(settings.output))),
            // The cue list by hand: the cue the show's rule takes, played
            // over every lighting item from the next frame.
            Action::Hand(hand) => {
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                let next = self.project.state().show.hand(lighting.hand(), *hand).map_err(Refusal::from)?;
                lighting.take_hand(next);
                Ok(answer(serde_json::to_value(next)))
            }
            // Where the lights go out (WIRING.md 2): refused as not served
            // when no DMX output is configured.
            Action::DmxOutput(output) => match self.dmx_out() {
                Some(out) => {
                    use dmx_out::DmxOut as _;
                    out.execute(output.clone()).map(|()| None).map_err(Refusal::from)
                }
                None => Err(Refusal::Action(actions::ActionError::NotServed { name: action.name().to_string() })),
            },
            Action::DmxOutputRead(read) => match (self.dmx_out(), read) {
                (Some(out), dmx_out::OutputRead::ListOutputs) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.outputs())))
                }
                (Some(out), dmx_out::OutputRead::OutputStatus) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.status())))
                }
                (None, _) => Err(Refusal::Action(actions::ActionError::NotServed { name: action.name().to_string() })),
            },
            Action::AudioItem(action) => self.execute(EngineAction::AudioItem(action.clone())).map(|()| None).map_err(Refusal::from),
            Action::MidiItem(action) => self.execute(EngineAction::MidiItem(action.clone())).map(|()| None).map_err(Refusal::from),
            Action::Chart(action) => self.execute(EngineAction::Chart(action.clone())).map(|()| None).map_err(Refusal::from),
            Action::VideoItem(action) => self.execute(EngineAction::VideoItem(action.clone())).map(|()| None).map_err(Refusal::from),
            Action::LightingItem(action) => self.execute(EngineAction::LightingItem(action.clone())).map(|()| None).map_err(Refusal::from),
            Action::Read(ReadAction::GetProject) => Ok(answer(serde_json::to_value(self.project.state()))),
            Action::Read(ReadAction::GetTransport) => Ok(answer(serde_json::to_value(self.transport.state()))),
            Action::Read(ReadAction::ListActions) => Ok(answer(Ok(catalog()))),
            // Songs, setlists and playing one: once the app said where they are.
            Action::Setlist(change) => self.setlist_store().ok_or_else(not_served).and_then(|store| store.execute(change.clone()).map(|()| None).map_err(Refusal::Setlist)),
            Action::Library(change) => {
                self.setlist_store().ok_or_else(not_served).and_then(|store| store.change_library(change.clone()).map(|()| None).map_err(Refusal::Setlist))
            }
            // Set playback: the performer's, which loads and plays the set's songs.
            Action::SetPlayback(act) => self.set_playback().ok_or_else(not_served).and_then(|set| set.execute(*act).map(|()| None).map_err(Refusal::SetPlayback)),
            Action::Perform(act) => self.performer().ok_or_else(not_served).and_then(|performer| performer.perform(act.clone()).map(|()| None).map_err(Refusal::Perform)),
            Action::Read(ReadAction::GetSetlists) => self.setlist_store().ok_or_else(not_served).map(|store| answer(serde_json::to_value(store.setlists()))),
            Action::Read(ReadAction::GetSetlist { setlist }) => self
                .setlist_store()
                .ok_or_else(not_served)
                .and_then(|store| store.resolve(setlist.clone()).map_err(Refusal::Setlist))
                .map(|resolved| answer(serde_json::to_value(resolved))),
            Action::Read(ReadAction::GetLibrary { query }) => self.setlist_store().ok_or_else(not_served).map(|store| {
                let library = store.library();
                match query {
                    Some(query) => answer(serde_json::to_value(library.search(query).collect::<Vec<_>>())),
                    None => answer(serde_json::to_value(&library)),
                }
            }),
            Action::Read(ReadAction::GetSetlistProblems) => self.setlist_store().ok_or_else(not_served).map(|store| answer(serde_json::to_value(store.problems()))),
            Action::Read(ReadAction::GetSetPerformance) => self.performer().ok_or_else(not_served).map(|performer| answer(serde_json::to_value(performer.performance()))),
            Action::Read(ReadAction::GetFollowedSong) => self.performer().ok_or_else(not_served).map(|performer| answer(serde_json::to_value(performer.followed()))),
            // Who one is: the app's accounts, handed over.
            Action::Account(act) => self.accounts().ok_or_else(not_served).and_then(|accounts| accounts.execute(act.clone()).map(|()| None).map_err(Refusal::Account)),
            Action::Read(ReadAction::GetAccount) => self.accounts().ok_or_else(not_served).map(|accounts| answer(serde_json::to_value(accounts.state()))),
            // Two mixes compared: a variant's, a snapshot's, or the mix as it stands.
            Action::MixRead(query) => {
                let state = self.project.state();
                let mix = mix_snapshot::Mix {
                    tracks: &state.tracks,
                    mixer: &state.mixer,
                    routing: &state.routing,
                    effects: &state.effects,
                };
                let differences = query.answer(&state.mix_variants, &state.snapshots, mix).map_err(Refusal::MixRead)?;
                Ok(answer(serde_json::to_value(differences)))
            }
            // The project's effects, its signal chains as they are.
            Action::EffectsRead(query) => {
                let answered = query.answer(&self.project.state().effects).map_err(|why| Refusal::Effects(why))?;
                Ok(answer(serde_json::to_value(answered)))
            }
            // Recording: started from where the transport is, stopped as one
            // step of takes.
            Action::Recorder(step) => self.run_recorder(*step, request.by).map_err(Refusal::Recording),
            // A hosted plug-in's lifecycle, through the host (refused as not
            // served when none runs).
            Action::PluginHost(step) => {
                let host = self.plugin_host().ok_or_else(not_served)?;
                host.execute(step.clone()).map(|()| None).map_err(Refusal::PluginHost)
            }
            // A track's effects and an effect's parameters listed, and a
            // rebuilt bundle reloaded under its instances.
            Action::PluginQuery(query) => self.plugin_query(query).map(|listed| listed.map(Some)).unwrap_or_else(|| Err(not_served())),
            // The rooms: plain files in the configured folder, once the app
            // said where (`open_library`).
            Action::Room(act) => self.rooms().ok_or_else(not_served).and_then(|rooms| rooms.execute(act.clone()).map(|()| None).map_err(Refusal::Room)),
            Action::Read(ReadAction::GetRooms) => self.rooms().ok_or_else(not_served).map(|rooms| answer(serde_json::to_value(rooms.rooms()))),
            // Who is here, the lock and the connection: the session host's.
            Action::Session(act) => self.session_service.act(request.by, act.clone()).map(|()| None).map_err(Refusal::Session),
            Action::Sync(act) => self.session_service.sync(*act).map(|()| None).map_err(Refusal::Sync),
            // Answered with the connection after it (sharing: its invite).
            Action::Connection(act) => self
                .session_service
                .connect(act.clone())
                .map(|()| answer(serde_json::to_value(self.session_service.status())))
                .map_err(Refusal::Connection),
            Action::Read(ReadAction::GetSession) => Ok(answer(serde_json::to_value(self.session_service.session()))),
            // A person's presence in the arrangement (edit cursor, time
            // selection, loop range, selection, razor areas), asked by a
            // front end with no window: kept for them and sent to everyone.
            Action::Timeline(act) if act.is_presence() => self.timeline_presence(request.by, act),
            // One window's own: its view (zoom, scroll, folds, heights,
            // snap, follow), the arrangement's style and page, its
            // workspace, docks and windows, and reads that need them.
            Action::Timeline(_)
            | Action::Workspace(_)
            | Action::Dock(_)
            | Action::Windows(_)
            | Action::Arrangement(_)
            | Action::Read(ReadAction::ResolveSpan { .. }) => Err(Refusal::Action(ActionError::WindowsOwn {
                name: action.name().to_string(),
            })),
            // The song as a REAPER project, beside its own file.
            Action::ProjectExport(project_export::ExportAction::ExportProject { request }) => {
                self.export_project(request).map(|exported| answer(serde_json::to_value(exported))).map_err(Refusal::ProjectExport)
            }
            // A block's offline analysis waits on the audio arriving at a
            // block inside Signal, which nothing taps yet (mixdown.rs).
            Action::Analysis(_) => Err(Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })),
            // What the render engine doesn't do yet (each with its reason there).
            Action::Listen(_) if render_engine::waiting(&action.name().to_string()).is_some() => Err(Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })),
            // Presets: a save keeps the owner's chain in the library; a load
            // changes that chain as one step of the project.
            Action::Presets(preset) => {
                use signal::PresetLibrary as _;
                let library = self.presets.lock().unwrap_or_else(PoisonError::into_inner).clone();
                let state = self.project.state();
                let owner = preset.owner().map(chain_owner);
                let chain = owner.map_or_else(
                    || signal::Chain::serial("", Vec::new()),
                    |owner| state.effects.chain(owner).cloned().unwrap_or_else(|| effect_chains::new_chain(owner)),
                );
                let changed = library.apply(chain, preset.clone()).map_err(Refusal::Presets)?;
                match owner.filter(|_| preset.loads()) {
                    Some(owner) => {
                        let mut after = state.clone();
                        let others = state.effects.chains().iter().filter(|owned| owned.owner != owner).cloned();
                        after.effects = effect_chains::EffectChains::from_parts(
                            others.chain([effect_chains::OwnedChain { owner, chain: changed.clone() }]),
                            |_| true,
                        );
                        let actions = session_text::changes(&state, &after);
                        if !actions.is_empty() {
                            self.project.execute_all(actions).map_err(Refusal::from)?;
                            self.record(request.by, vec![action.name().to_string()], None);
                        }
                        Ok(answer(serde_json::to_value(changed)))
                    }
                    None => Ok(answer(serde_json::to_value(library.presets()))),
                }
            }
            // The history's own actions: a restore moves the document as one step.
            Action::ProjectHistory(step) => {
                use history::HistoryStore as _;
                let by = history::By {
                    person: request.by.person.0,
                    device: request.by.device.0,
                };
                let revision = self.history.apply(step.clone(), by, history::When(now_seconds())).map_err(Refusal::ProjectHistory)?;
                if matches!(step, history::HistoryAction::RestoreHistory { .. }) {
                    self.record_change(request.by, vec![action.name().to_string()], None);
                }
                Ok(answer(serde_json::to_value(revision)))
            }
            Action::ProjectHistoryRead(query) => {
                use history::HistoryStore as _;
                Ok(answer(serde_json::to_value(self.history.answer(query.clone()))))
            }
            // An old Studio song: imported into a new session folder, by
            // choice; opened any other way, refused with the import offered.
            Action::ProjectFile(project_file::ProjectFileAction::ImportOldSession { from, to }) => {
                if from.trim().is_empty() || to.trim().is_empty() {
                    return Err(Refusal::ProjectFile(project_file::ProjectFileError::ImportWhere));
                }
                let report = self.import_old_session(Path::new(from), Path::new(to)).map_err(|why| {
                    Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                        path: from.clone(),
                        why: why.to_string(),
                    })
                })?;
                self.record_change(request.by, vec![action.name().to_string()], None);
                Ok(answer(serde_json::to_value(project_file::FileDone::Imported(report))))
            }
            Action::ProjectFile(
                project_file::ProjectFileAction::OpenSession { path: Some(path), .. } | project_file::ProjectFileAction::NewSession(project_file::NewSong { from: Some(path), .. }),
            ) if old_session::find(Path::new(path)).is_some() => {
                let format = old_session::find(Path::new(path)).map(|found| found.format.name().to_owned()).unwrap_or_default();
                Err(Refusal::ProjectFile(project_file::ProjectFileError::OldSession { path: path.clone(), format }))
            }
            // The song's files: what opens or makes a session finds its media there.
            Action::ProjectFile(file) => {
                use project_file::ProjectFiles as _;
                let done = self.files.run(file.clone(), project_file::When(now_seconds())).map_err(Refusal::ProjectFile)?;
                if let Some(folder) = self.session.folder() {
                    self.media_in(&folder);
                }
                Ok(answer(serde_json::to_value(done)))
            }
            Action::ProjectFileRead(query) => {
                use project_file::ProjectFiles as _;
                Ok(answer(serde_json::to_value(self.files.read(query.clone()))))
            }
            // Comp analysis: worked out by the editing engine against the
            // project and its media; a proposal's comping actions answered,
            // for the caller to apply as one step.
            Action::CompAnalysis(analysis) => {
                analysis.action.check().map_err(Refusal::CompAnalysis)?;
                let state = self.project.state();
                let analysed = editing_engine::EditingEngine::new(self.media.clone())
                    .with_jobs(self.jobs.clone())
                    .analyse_comps(&self.song(), Some(analysis.group), state.comp_holds.get(&analysis.group), &analysis.action)
                    .map_err(Refusal::Edit)?;
                let actions: Vec<serde_json::Value> = analysed
                    .actions
                    .into_iter()
                    .map(|(track, action)| {
                        serde_json::to_value(project::lanes::LaneAction {
                            owner: Owner::Track(track),
                            action,
                        })
                        .expect("our own values serialize")
                    })
                    .collect();
                let mut value = serde_json::to_value(analysed.answer).expect("our own values serialize");
                value["actions"] = serde_json::Value::Array(actions);
                Ok(Some(value))
            }
            // Renders and listens: worked out offline on a copy of the song.
            Action::Listen(listen) => self.listen(listen.clone()).map(Some).map_err(Refusal::Listen),
            // What the editing engine doesn't work out yet (each with its reason there).
            Action::Edit(_) | Action::EditRead(_) if editing_engine::waiting(&action.name().to_string()).is_some() => {
                Err(Refusal::Action(ActionError::NotServed {
                    name: action.name().to_string(),
                }))
            }
            // A computed edit: worked out against the project and its media,
            // applied as one step, answered with what it came to.
            Action::Edit(edit) => {
                let outcome = self.editor.edit(self.song(), edit.clone()).map_err(Refusal::Edit)?;
                let actions = outcome_actions(&outcome);
                if !actions.is_empty() {
                    self.project.execute_all(actions).map_err(Refusal::from)?;
                    self.record(request.by, vec![action.name().to_string()], None);
                }
                Ok(answer(serde_json::to_value(&outcome)))
            }
            Action::EditRead(query) => {
                let answered = self.editor.read(self.song(), query.clone()).map_err(Refusal::Edit)?;
                Ok(answer(serde_json::to_value(answered)))
            }
            // What happened since a revision: this engine's change log.
            Action::Watch(changes::WatchQuery::ChangesSince { since }) => Ok(answer(serde_json::to_value(self.changes().since(*since)))),
        };
        if steps && ran.is_ok() {
            self.record(request.by, vec![action.name().to_string()], None);
        }
        ran
    }

    /// Keep songs and setlists in `folders` (the app's configuration,
    /// handed down) and play setlists from them. Replaces any before.
    pub fn open_setlists(&self, folders: Folders) {
        let store: SetlistStoreRef = Arc::new(Traced(FolderStore::new(folders)));
        let stage = SetStage {
            session: self.session.clone(),
            project: self.project.clone(),
            transport: self.transport.clone(),
            media: self.media.clone(),
            rate: self.config.rate.hz(),
        };
        let performer = Arc::new(Performer::new(stage, store.clone()));
        *self.setlists.lock().unwrap_or_else(PoisonError::into_inner) = Some(Setlists { store, performer });
    }

    fn set(&self) -> Option<Setlists> {
        self.setlists.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The app's configuration handed over: songs and setlists kept in its
    /// folders, who one is from its local person (`account-local`: no
    /// account server, no network). The accounts, for the app. To sign in
    /// at the auth server, `account_auth::AuthAccounts` goes here instead
    /// (features/setlists/WIRING.md, section 3).
    pub fn open_library(&self, config: &studio_config::Config) -> account::AccountsRef {
        self.open_setlists(Folders {
            songs: config.songs.clone(),
            setlists: config.setlists.clone(),
        });
        *self.presets.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(Traced(preset_library::PresetFiles::open(
            Some(&config.presets),
            config.factory_presets.as_deref(),
        )));
        if let Some(path) = &config.device_settings {
            *self.settings.lock().unwrap_or_else(PoisonError::into_inner) =
                Arc::new(Traced(device_settings_file::SettingsFile::open(Some(path), actions::is_action)));
        }
        let accounts: account::AccountsRef = Arc::new(Traced(account_local::LocalAccount::new(config.person.as_deref())));
        self.open_accounts(accounts.clone());
        self.open_rooms(&config.rooms);
        self.host_plugins(config.plugin_folders.clone());
        accounts
    }

    /// Keep the rooms as files in `folder` (`room-files`). Replaces any before.
    pub fn open_rooms(&self, folder: &std::path::Path) {
        *self.rooms.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(Traced(room_files::RoomFiles::new(folder))));
    }

    fn rooms(&self) -> Option<room::RoomStoreRef> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Host CLAP plug-ins (`clap-host`) found in `folders` (the app's
    /// `plugin_folders`), scanned out of process by the `clap-scan` beside
    /// this program (a scan without it fails, saying so: a plug-in is never
    /// scanned inside the engine). Plug-ins' own editor windows stay shut:
    /// they need the app's main thread. A host already set (a test's) is
    /// kept. Every slot that was unavailable is made again, now that a host
    /// may have its plug-in. The instruments' own plug-in loading
    /// (`plugin_instance::HostedPlugin::load`) goes through the same host
    /// (the first engine to host plug-ins installs it, for the process).
    pub fn host_plugins(&self, folders: Vec<PathBuf>) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if mix.hosting.is_some() {
            return;
        }
        let host = clap_host::ClapHost::new(clap_host::Setup {
            folders,
            helper: Some(scan_helper()),
            editors: false,
        });
        plugin_instance::hosted::install_loader(host.loader());
        mix.hosting = Some(Arc::new(effects::clap(&host)));
        for node in mix.effects.values_mut() {
            if matches!(node.status, EffectStatus::Unavailable { .. }) {
                node.made.kind = signal::BlockKind::Signal(String::new());
            }
        }
        mix.follow(&self.project.state());
    }

    /// Start, stop or toggle recording (`recording::RecorderAction`).
    /// Start records the armed tracks from the playhead (the punch's start,
    /// the loop's; playing from the pre-roll before it, the loop going
    /// round); stop stops the transport and puts the takes in the project
    /// as one step, moved earlier by the device's round trip and the
    /// project's own offset, on the lanes the take-lane policy gives. What
    /// it answers: the start (where playback went) or the takes.
    pub fn run_recorder(&self, action: recording::RecorderAction, by: session::Author) -> Result<Option<serde_json::Value>, recording::RecordingError> {
        use recording::RecorderAction as A;
        let action = match (action, self.recorder.state().recording()) {
            (A::ToggleRecording, false) => A::StartRecording,
            (A::ToggleRecording, true) => A::StopRecording,
            (action, _) => action,
        };
        let state = self.project.state();
        let json = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            A::StartRecording | A::ToggleRecording => {
                let at = self.playhead();
                let armed: Vec<recorder::Armed> = state
                    .mixer
                    .strips()
                    .filter(|(_, strip)| strip.armed)
                    .filter_map(|(track, strip)| {
                        Some(recorder::Armed {
                            track,
                            name: state.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default(),
                            // An armed track with no input chosen records the
                            // sound card's first input (REAPER's default for a
                            // new track): arming is enough to record.
                            input: strip.input.unwrap_or(mixer::Input::Audio { channel: 0 }),
                        })
                    })
                    .collect();
                let signature = state.tempo.signature_at(time::Seconds(at));
                let bar_beats = f64::from(signature.numerator) * 4.0 / f64::from(signature.denominator.max(1));
                let beats = state.tempo.beats_at(time::Seconds(at));
                let measure_seconds = state.tempo.seconds_at(time::Beats(beats.0 + bar_beats)).0 - at;
                let folder = PathBuf::from(self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone());
                let start = self
                    .recorder
                    .start(recorder::StartContext {
                        settings: &state.recording,
                        armed,
                        at,
                        measure_seconds,
                        folder: &folder,
                    })
                    .map_err(recording::RecordingError::from)?;
                self.hear_while_recording(true, &state);
                if let recording::RecordMode::Loop { start: from, end } = state.recording.mode {
                    let _ = self.move_transport(TransportAction::SetLoopRange { start: from, end });
                    let _ = self.move_transport(TransportAction::SetLooping { on: true });
                }
                use transport::Transport as _;
                let playing = self.transport.sent().playing;
                if !playing || start.play_from < at {
                    let _ = self.move_transport(TransportAction::Seek { seconds: start.play_from });
                }
                if !playing {
                    let _ = self.move_transport(TransportAction::Play);
                }
                Ok(json(serde_json::to_value(start.play_from)))
            }
            A::StopRecording => {
                let latency = self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().status().latency;
                // What was heard while recording came out late by the
                // device's output latency and by the graph's (the plug-in
                // latency it compensates): the take moves earlier by both.
                let graph = self.latency().unwrap_or(0);
                let compensation = recording::Compensation {
                    input_frames: latency.input_frames,
                    output_frames: latency.output_frames.saturating_add(graph),
                    manual_frames: state.recording.offset_frames,
                };
                let mut next_item = state.items.all().iter().map(|item| item.id.0).max().unwrap_or(0);
                let mut next_lane = state
                    .compings
                    .all()
                    .iter()
                    .flat_map(|owned| owned.comping.lanes().iter().map(|lane| lane.id.0))
                    .max()
                    .unwrap_or(0);
                let lanes = |track: TrackId| state.compings.get(Owner::Track(track)).cloned().unwrap_or_default();
                let items = |track: TrackId| state.items.on(track).cloned().collect::<Vec<_>>();
                // A MIDI input's device number, as the MIDI ports have it open.
                let ports = self.midi_ports();
                let midi_slot = |device: u8| -> Option<u16> {
                    let ports = ports.as_ref()?;
                    let listed = ports.listed();
                    let port = listed.ports.iter().filter(|port| port.direction == midi_device::Direction::Input).nth(usize::from(device))?.id.clone();
                    ports.input_slot(&port).and_then(|slot| u16::try_from(slot).ok())
                };
                let ticks = |seconds: f64| (state.tempo.beats_at(time::Seconds(seconds)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
                let stopped = self.recorder.stop(recorder::StopContext {
                    compensation,
                    policy: state.recording.lanes,
                    lanes: &lanes,
                    items: &items,
                    next_item: &mut || {
                        next_item += 1;
                        item::ItemId(next_item)
                    },
                    next_lane: &mut || {
                        next_lane += 1;
                        comping::LaneId(next_lane)
                    },
                    ticks: &ticks,
                    midi_slot: &midi_slot,
                });
                let _ = self.move_transport(TransportAction::Stop);
                self.hear_while_recording(false, &state);
                let done = stopped.map_err(recording::RecordingError::from)?;
                let actions: Vec<ProjectAction> = done
                    .actions
                    .iter()
                    .map(|action| match action {
                        recorder::TakeAction::Lanes { track, action } => ProjectAction::Lanes(project::lanes::LaneAction {
                            owner: Owner::Track(*track),
                            action: action.clone(),
                        }),
                        recorder::TakeAction::Item(action) => ProjectAction::Item(action.clone()),
                    })
                    .collect();
                if !actions.is_empty() {
                    self.project.execute_all(actions).map_err(|why| recording::RecordingError::Write {
                        path: done.media.join(", "),
                        why: why.to_string(),
                    })?;
                    self.record(by, vec!["recorder.stop_recording".into()], Some("Record".into()));
                }
                Ok(json(serde_json::to_value(serde_json::json!({
                    "takes": done.takes,
                    "media": done.media,
                    "dropped_frames": done.dropped,
                    "lost": done.lost,
                }))))
            }
        }
    }

    /// Armed MIDI tracks on auto hear their input while recording.
    fn hear_while_recording(&self, recording: bool, state: &ProjectState) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.live.recording = recording;
        mix.live.follow(state);
        mix.follow_inputs(state);
    }

    /// Whether a recording is under way, and where.
    pub fn recorder_state(&self) -> recording::Recorder {
        self.recorder.state()
    }

    fn plugin_host(&self) -> Option<plugin_host::PluginHostRef> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.hosting.as_ref().map(|hosting| Arc::clone(&hosting.host))
    }

    /// FX_LIST, FX_PARAMS and FX_RELOAD (`plugin_host::PluginQuery`), or
    /// `None` with no host running.
    fn plugin_query(&self, query: &plugin_host::PluginQuery) -> Option<Result<serde_json::Value, actions::Refusal>> {
        use plugin_host::{EffectListing, ParameterListing, PluginError, PluginQuery, keeps};
        let (host, reloading, instances) = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let hosting = mix.hosting.as_ref()?;
            let instances: BTreeMap<u64, InstanceId> = mix
                .effects
                .iter()
                .filter_map(|(id, node)| match id {
                    Effect::Block(block) => Some((*block, node.instance?)),
                    Effect::Chain(_) => None,
                })
                .collect();
            (Arc::clone(&hosting.host), hosting.reloading.clone(), instances)
        };
        let json = |value: Result<serde_json::Value, serde_json::Error>| value.expect("our own values serialize");
        let state = self.project.state();
        let refused = actions::Refusal::PluginHost;
        Some(match query {
            // A plain chain's blocks, each by its number; a chain run whole
            // has no slots to list.
            PluginQuery::ListEffects { track } => {
                let chain = state.effects.chain(effect_chains::Owner::Track(TrackId(*track)));
                let plain = chain.and_then(|chain| Some((chain, project_graph::effects::plain(chain)?)));
                let blocks = plain.iter().flat_map(|(chain, layer)| layer.blocks.iter().map(move |block| (chain, layer, block)));
                let listed: Vec<EffectListing> = blocks
                    .enumerate()
                    .filter_map(|(place, (chain, layer, block))| {
                        let id = block.id.parse::<u64>().ok()?;
                        let instance = instances.get(&id).copied();
                        let described = host.describe(block.kind.processor()).ok();
                        let name = match (block.name.is_empty(), described) {
                            (false, _) => block.name.clone(),
                            (true, Some(described)) => described.name,
                            (true, None) => block.kind.processor().to_string(),
                        };
                        let parameters = match instance {
                            Some(instance) => host.parameters(instance).map_or(block.params.len(), |listed| listed.len()),
                            None => effects::parameters_of(block).map_or(block.params.len(), |listed| listed.len()),
                        };
                        Some(EffectListing {
                            slot: id,
                            place: place as u32 + 1,
                            name,
                            on: !chain.is_block_off(layer, block),
                            parameters: parameters as u32,
                            instance,
                        })
                    })
                    .collect();
                Ok(json(serde_json::to_value(listed)))
            }
            PluginQuery::ListEffectParameters { slot, filter, choices } => {
                let numbered = |block: &signal::Block| -> Vec<(u32, f64)> {
                    block
                        .params
                        .iter()
                        .filter_map(|(key, value)| Some((project_graph::effects::numbered(key)?, *value)))
                        .collect()
                };
                match (state.effects.block(*slot), instances.get(slot)) {
                    (None, _) => Err(refused(PluginError::NoSuchPlugin { id: format!("slot {slot}") })),
                    // A hosted plug-in: its own parameters, values and text.
                    (Some(_), Some(instance)) => host.parameters(*instance).map_err(refused).and_then(|parameters| {
                        let listed = parameters.iter().enumerate().filter(|(_, parameter)| keeps(filter.as_deref(), &parameter.name)).map(|(index, parameter)| {
                            let value = host.value(*instance, parameter.id.clone())?;
                            let text = host.value_text(*instance, parameter.id.clone(), value)?;
                            Ok(ParameterListing::of(index as u32, parameter, value, text, *choices))
                        });
                        listed.collect::<Result<Vec<_>, PluginError>>().map_err(refused).map(|listed| json(serde_json::to_value(listed)))
                    }),
                    // A built-in effect: its contract's parameters, by name, each
                    // holding the slot's value (or the contract's default).
                    (Some((_, _, block)), None) if effects::parameters_of(block).is_some() => {
                        let contract = effects::parameters_of(block).unwrap_or_default();
                        let listed: Vec<ParameterListing> = contract
                            .iter()
                            .enumerate()
                            .filter(|(_, parameter)| keeps(filter.as_deref(), &parameter.name))
                            .map(|(index, parameter)| {
                                // By its number (normalized), or by its id (plain).
                                let by_name = || block.params.get(&signal::parameter_key(&parameter.id)).map(|plain| parameter.normalize(*plain).get());
                                let value = block
                                    .params
                                    .get(&index.to_string())
                                    .copied()
                                    .or_else(by_name)
                                    .map_or_else(|| parameter.normalize(parameter.default), parameters::Normalized::new);
                                let text = parameter.text(parameter.plain(value));
                                ParameterListing::of(index as u32, parameter, value, text, *choices)
                            })
                            .collect();
                        Ok(json(serde_json::to_value(listed)))
                    }
                    // A signal chain: the values its slot holds, by number.
                    (Some((_, _, block)), None) => {
                        let listed: Vec<ParameterListing> = numbered(block)
                            .into_iter()
                            .map(|(index, value)| ParameterListing {
                                index,
                                id: parameters::ParameterId::Number(index),
                                name: format!("Parameter {index}"),
                                value: format!("{value:.3}"),
                                normalized: parameters::Normalized::new(value),
                                choices: Vec::new(),
                            })
                            .filter(|listed| keeps(filter.as_deref(), &listed.name))
                            .collect();
                        Ok(json(serde_json::to_value(listed)))
                    }
                }
            }
            PluginQuery::ReloadPlugin { path } => match reloading {
                Some(reloading) => reloading
                    .reload(path.clone())
                    .map(|report| json(serde_json::to_value(report)))
                    .map_err(actions::Refusal::PluginQuery),
                None => Err(actions::Refusal::PluginQuery(plugin_host::ReloadError::NotABundle { path: path.clone() })),
            },
        })
    }

    /// What each meter measures, and its numbers: the graph's, the wake-up
    /// lateness, each track's effects and players.
    fn readings(&self) -> Vec<engine_readings::Reading> {
        use engine_readings::Part;
        let state = self.project.state();
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let roles: BTreeMap<NodeId, &Role> = mix.nodes.iter().map(|(role, node)| (*node, role)).collect();
        let of_track = |track: TrackId| track.0;
        mix.graph
            .meters()
            .into_iter()
            .map(|meter| {
                let part = match meter.node.and_then(|node| roles.get(&node)) {
                    None if meter.meter.name() == "wake-up lateness" => Part::Lateness,
                    None if meter.node.is_none() => Part::Graph,
                    Some(Role::Effect(effect)) => match match effect {
                        Effect::Block(id) => state.effects.block(*id).map(|(owner, ..)| owner),
                        Effect::Chain(owner) => Some(*owner),
                    } {
                        Some(effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track)) => Part::Effect { track: of_track(track) },
                        Some(effect_chains::Owner::Item(item)) => {
                            state.items.get(item).map_or(Part::Other, |item| Part::Effect { track: of_track(item.track) })
                        }
                        _ => Part::Other,
                    },
                    Some(
                        Role::Player { track, .. }
                        | Role::MidiInput(track)
                        | Role::MidiOutput(track)
                        | Role::Fader(track)
                        | Role::Click(track)
                        | Role::MidiOutlet(track)
                        | Role::VideoOutlet(track),
                    ) => {
                        Part::Media { track: of_track(*track) }
                    }
                    _ => Part::Other,
                };
                engine_readings::Reading {
                    part,
                    stats: meter.meter.stats(),
                    latency_frames: meter.meter.latency_frames(),
                }
            })
            .collect()
    }

    fn reading_device(&self) -> engine_readings::Device {
        engine_readings::Device {
            block_frames: self.config.block_frames,
            rate_hz: self.config.rate.hz(),
            xruns: self.device_status().xruns,
        }
    }

    /// The performance meter now (`read.get_performance`): the graph's
    /// load, each track's effects and items, of one core.
    pub fn performance(&self) -> performance_meter::PerformanceMeter {
        let readings = self.readings();
        let version = {
            let mut counts = self.readings.lock().unwrap_or_else(PoisonError::into_inner);
            counts.0 += 1;
            counts.0
        };
        let state = self.project.state();
        let tracks: Vec<engine_readings::Track> = state
            .tracks
            .all()
            .iter()
            .map(|track| engine_readings::Track {
                id: track.id.0,
                name: track.name.clone(),
            })
            .collect();
        let song = self.song_title();
        let cores = std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(u32::MAX));
        engine_readings::meter(version, &song, &tracks, &readings, self.reading_device(), cores)
    }

    /// The song's title: its session folder's name, or none yet.
    /// Write the song as `request` asks (a REAPER project) beside its
    /// session's text file, so its media paths still find the audio; what
    /// the file can't hold is said in the answer (`project-to-rpp`).
    fn export_project(&self, request: &project_export::ExportRequest) -> Result<project_export::Exported, project_export::ExportError> {
        let opened_from = self.session.text_file();
        let name = opened_from.as_ref().and_then(|file| file.file_name()).map(|name| name.to_string_lossy().into_owned());
        let file = project_export::file_name(request, &self.song_title(), name.as_deref())?;
        let folder = self.session_folder().ok_or(project_export::ExportError::NoFile)?;
        let state = self.project.state();
        let written = project_to_rpp::write(&state);
        let path = folder.join(&file);
        std::fs::write(&path, &written.text).map_err(|why| project_export::ExportError::Unwritable { why: why.to_string() })?;
        Ok(project_export::Exported {
            file: path.display().to_string(),
            tracks: u32::try_from(state.tracks.len()).unwrap_or(u32::MAX),
            chained: Vec::new(),
            not_written: written.not_written.iter().map(ToString::to_string).collect(),
        })
    }

    fn song_title(&self) -> String {
        self.session_folder()
            .and_then(|folder| folder.file_name().map(|name| name.to_string_lossy().into_owned()))
            .unwrap_or_default()
    }

    /// The cue taken by hand over the lighting items, if one is.
    pub fn hand(&self) -> Option<(show::CueListId, show::CueId)> {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.hand()
    }

    /// The lights as they leave the engine: every universe the lighting
    /// outlet last published (what DMX out sends), as the stage reads them.
    /// None when the project has no lighting.
    pub fn lights(&self) -> Option<dmx_outlet::Lights> {
        self.lights.lights()
    }

    /// The chart the song shows: its own, or, when it has none that reads,
    /// the one its chart item's MIDI holds, or failing that the one generated from its sections, tempo map and key, its bars
    /// holding the chords its MIDI sounds (`heard`).
    pub fn chart(&self) -> chart_reader::Read {
        let state = self.project.state();
        let notes = heard::heard(&state);
        let title = self.song_title();
        let chart_item = state
            .items
            .all()
            .iter()
            .find(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart))
            .and_then(midi_item::MidiItem::of);
        chart_reader::shown_with(
            &state.chart,
            &chart_reader::Song {
                title: &title,
                regions: state.marks.regions(),
                tempo: &state.tempo,
                key: state.key.key(),
                notes: &notes,
            },
            chart_item.as_ref(),
        )
    }

    /// Where the transport is, seconds, once what was sent is applied.
    fn playhead(&self) -> f64 {
        use transport::Transport as _;
        let state = self.transport.sent();
        state.rate.seconds(state.position_at(self.transport.now())).0
    }

    /// Blocks a streamed clip couldn't play since the engine started (the
    /// reader hadn't reached where it plays yet): each heard as that
    /// clip's silence for a block. Always 0 offline, where nothing streams.
    pub fn media_underruns(&self) -> u64 {
        self.media.underruns()
    }

    /// The workers as the health reads them: how many, the priority they
    /// were given (each the same said once, with how many), the audio
    /// thread's, and their waits.
    fn worker_reading(&self) -> engine_readings::Workers {
        let reading = self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.workers().reading();
        let mut groups: Vec<(String, usize)> = Vec::new();
        for granted in &reading.granted {
            let said = granted.as_ref().map_or_else(|| "normal (not asked)".to_string(), ToString::to_string);
            match groups.iter_mut().find(|(group, _)| *group == said) {
                Some((_, count)) => *count += 1,
                None => groups.push((said, 1)),
            }
        }
        engine_readings::Workers {
            count: u32::try_from(reading.workers).unwrap_or(u32::MAX),
            priority: groups.iter().map(|(said, count)| format!("{said} ×{count}")).collect::<Vec<_>>().join(", "),
            audio_priority: self.audio_priority.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            waits: reading.waits,
            longest_wait_ns: reading.longest_wait_ns,
        }
    }

    /// How the real-time thread kept up since the last time this was
    /// asked (`read.get_audio_health`); `None` when no block ran since.
    pub fn audio_health(&self) -> Option<performance_meter::AudioHealth> {
        let readings = self.readings();
        let device = self.reading_device();
        let mut counts = self.readings.lock().unwrap_or_else(PoisonError::into_inner);
        let workers = self.worker_reading();
        let (health, next) = counts.1.read_with(&readings, device, &workers);
        counts.1 = next;
        health
    }

    /// MIDI coming in from `ports` from now on: the audio thread reads
    /// them, and each track whose input names one of them hears it.
    pub fn open_midi(&self, ports: Arc<midi_ports::MidiPorts>) {
        use midi_device::MidiDevice as _;
        {
            let mut midi = self.midi.lock().unwrap_or_else(PoisonError::into_inner);
            for action in settings_of(&midi.pending) {
                // A port that won't open keeps its settings and says why;
                // the rest go on.
                let _ = ports.execute(action);
            }
            midi.ports = Some(ports.clone());
        }
        {
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(reader) = ports.take_reader() {
                mix.live.control.give_reader(reader, ports.clock().clone());
            }
            if let Some(writer) = ports.take_writer() {
                mix.live.control.give_writer(writer);
            }
            mix.live.ports = Some(ports);
            mix.live.follow(&self.project.state());
        }
        self.listen_surfaces();
        self.relink();
    }

    /// The computer's own MIDI ports (CoreMIDI, ALSA, WinMM), stamped by a
    /// monotonic clock, opened and taken up ([`open_midi`](Self::open_midi)):
    /// what the app does at start. Refused, with why, where they won't open.
    pub fn open_system_midi(&self) -> Result<(), String> {
        let ports = midi_ports::MidiPorts::new("Studio", midi_ports::Clock::monotonic()).map_err(|why| why.to_string())?;
        self.open_midi(Arc::new(ports));
        Ok(())
    }

    /// The MIDI ports' clock now, in microseconds: what [`link_tick`](Self::link_tick)
    /// is handed. Before any ports open, a monotonic clock of the engine's.
    pub fn midi_now_us(&self) -> u64 {
        match self.midi_ports() {
            Some(ports) => ports.clock().now_us(),
            None => self.midi_clock.now_us(),
        }
    }

    fn midi_ports(&self) -> Option<Arc<midi_ports::MidiPorts>> {
        self.midi.lock().unwrap_or_else(PoisonError::into_inner).ports.clone()
    }

    /// A MIDI port's settings changed: on the ports once open (tracks'
    /// inputs routed again), else kept for when they are.
    fn midi_device(&self, change: &midi_device::MidiDeviceAction) -> Result<midi_device::MidiState, actions::Refusal> {
        use midi_device::MidiDevice as _;
        let state = {
            let mut midi = self.midi.lock().unwrap_or_else(PoisonError::into_inner);
            match &midi.ports {
                Some(ports) => ports.execute(change.clone()).map_err(actions::Refusal::MidiDevice)?,
                None => midi.pending = midi.pending.apply(change).map_err(actions::Refusal::MidiDevice)?,
            }
            midi.state()
        };
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).live.follow(&self.project.state());
        Ok(state)
    }

    /// The surfaces changed by the contract's rule; a surface on MIDI
    /// ports is heard on its input and its output turned on.
    fn control_surface(&self, change: &control_surface::SurfaceAction) -> Result<control_surface::Surfaces, actions::Refusal> {
        let surfaces = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted.host.apply(change).map_err(actions::Refusal::ControlSurface)?;
            if let control_surface::SurfaceAction::RemoveSurface { id } = change {
                hosted.heard.remove(id);
            }
            hosted.host.surfaces().clone()
        };
        if matches!(change, control_surface::SurfaceAction::AddSurface { .. }) {
            self.listen_surfaces();
        }
        Ok(surfaces)
    }

    /// Hear every surface on MIDI that isn't heard yet, and turn its
    /// output on.
    fn listen_surfaces(&self) {
        use midi_device::MidiDevice as _;
        let Some(ports) = self.midi_ports() else { return };
        let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
        let surfaces: Vec<control_surface::Surface> = hosted.host.surfaces().all().to_vec();
        for surface in surfaces {
            if let Some(output) = &surface.output {
                let _ = ports.execute(midi_device::MidiDeviceAction::EnableOutput {
                    port: midi_device::PortId(output.clone()),
                    enabled: true,
                });
            }
            let Some(input) = &surface.input else { continue };
            if hosted.heard.contains_key(&surface.id) {
                continue;
            }
            let (to, heard) = std::sync::mpsc::channel();
            if ports.listen(&midi_device::PortId(input.clone()), to).is_ok() {
                hosted.heard.insert(surface.id.clone(), heard);
            }
        }
    }

    /// What `bytes` from surface `surface` do: each call it makes run
    /// through the dispatch every front end uses. The refusals, if any.
    pub fn surface_bytes(&self, surface: &str, bytes: &[u8]) -> Vec<actions::Refusal> {
        let state = self.project.state();
        let calls = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).host.input(surface, bytes, &state);
        calls
            .into_iter()
            .filter_map(|call| {
                let action = match actions::Action::from_value(call.to_value()) {
                    Ok(action) => action,
                    Err(why) => return Some(actions::Refusal::Action(why)),
                };
                self.run(actions::Request { by: session::Author::LOCAL, action }).err()
            })
            .collect()
    }

    /// What surface `surface` must be sent to show the project now: only
    /// what changed since it was last sent.
    pub fn surface_feedback(&self, surface: &str) -> Vec<Vec<u8>> {
        let state = self.project.state();
        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).host.feedback(surface, &state)
    }

    /// What surface `surface`'s meters must show at `now_us`: each strip's
    /// track's peak now (the louder side), from the engine's strip meters;
    /// nothing between the host's meter frames (10 a second) or while no
    /// level rose.
    pub fn surface_meters(&self, surface: &str, now_us: u64) -> Vec<Vec<u8>> {
        let state = self.project.state();
        let levels = self.levels();
        let peak = |track: TrackId| levels.track(track).map(|l| f64::from(l.peak_left.max(l.peak_right)));
        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).host.meters(surface, &state, now_us, peak)
    }

    /// Once every few milliseconds, from the app's control loop: what
    /// every surface said, run; what each must show, sent.
    pub fn surface_tick(&self) {
        use midi_device::MidiDevice as _;
        let heard: Vec<(String, Vec<Vec<u8>>)> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted.heard.iter().map(|(id, from)| (id.clone(), from.try_iter().map(|(_, bytes)| bytes).collect())).collect()
        };
        for (id, messages) in &heard {
            for bytes in messages {
                for refused in self.surface_bytes(id, bytes) {
                    tracing::debug!(surface = %id, %refused, "a surface's call was refused");
                }
            }
        }
        let Some(ports) = self.midi_ports() else { return };
        let outputs: Vec<(String, String)> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted.host.surfaces().all().iter().filter_map(|s| s.output.clone().map(|out| (s.id.clone(), out))).collect()
        };
        let now_us = ports.clock().now_us();
        for (id, output) in outputs {
            for message in self.surface_feedback(&id).into_iter().chain(self.surface_meters(&id, now_us)) {
                let _ = ports.send(midi_device::PortId(output.clone()), message);
            }
        }
    }

    /// The link changed by the contract's rule, then followed or led.
    fn transport_link(&self, change: &transport_link::LinkAction) -> Result<transport_link::Link, actions::Refusal> {
        let link = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            host.link = host.link.apply(change).map_err(actions::Refusal::TransportLink)?;
            host.link.clone()
        };
        self.relink();
        Ok(link)
    }

    /// Follow or lead as the link says: hear the port a MIDI clock is
    /// followed from; lead MIDI clock and timecode to their ports from
    /// the graph.
    fn relink(&self) {
        use midi_device::MidiDevice as _;
        use transport_link::{Mode, Output, Source};
        let ports = self.midi_ports();
        let link = self.link.lock().unwrap_or_else(PoisonError::into_inner).link.clone();
        let follow = match &link.mode {
            Mode::Follow { source: Source::MidiClock { port } | Source::Mtc { port } } => Some(midi_device::PortId(port.clone())),
            _ => None,
        };
        {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            if host.listening != follow {
                if let (Some(ports), Some(old)) = (&ports, host.listening.take()) {
                    ports.unlisten(&old);
                }
                host.heard = None;
                host.clock = midi_sync::ClockFollower::new();
                host.mtc = midi_sync::MtcFollower::new();
                if let (Some(ports), Some(port)) = (&ports, &follow) {
                    let (to, heard) = std::sync::mpsc::channel();
                    if ports.listen(port, to).is_ok() {
                        host.heard = Some(heard);
                        host.listening = Some(port.clone());
                    }
                }
            }
        }
        let mut leading = midi_ports::lead::Leading {
            frame_rate: link.frame_rate,
            offset: link.offset,
            ..midi_ports::lead::Leading::NOWHERE
        };
        if let (Mode::Lead { outputs }, Some(ports)) = (&link.mode, &ports) {
            let slot_of = |port: &str| {
                let port = midi_device::PortId(port.to_string());
                let _ = ports.execute(midi_device::MidiDeviceAction::EnableOutput { port: port.clone(), enabled: true });
                ports.output_slot(&port).and_then(|slot| u16::try_from(slot).ok())
            };
            for output in outputs {
                match output {
                    Output::MidiClock { port } => leading.clock = slot_of(port),
                    Output::Mtc { port } => leading.mtc = slot_of(port),
                    Output::Link { .. } | Output::Studio | Output::ArtNet | Output::Ltc { .. } => {}
                }
            }
        }
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.lead.set(leading);
        mix.follow(&self.project.state());
    }

    /// Once every few milliseconds, from the app's control loop: what the
    /// followed clock said, and the transport moved to keep with it (a
    /// start or stop, a locate past a tick or a frame, the tempo).
    /// `now_us` is the MIDI ports' clock.
    pub fn link_tick(&self, now_us: u64) {
        use transport::Transport as _;
        use transport_link::{Mode, Source};
        let (heard, mtc) = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            let messages: Vec<(u64, Vec<u8>)> = host.heard.as_ref().map(|from| from.try_iter().collect()).unwrap_or_default();
            let mtc = matches!(host.link.mode, Mode::Follow { source: Source::Mtc { .. } });
            if !matches!(host.link.mode, Mode::Follow { source: Source::MidiClock { .. } | Source::Mtc { .. } }) {
                return;
            }
            for (at, bytes) in &messages {
                if mtc {
                    host.mtc.message(*at, bytes);
                } else {
                    host.clock.message(*at, bytes);
                }
            }
            let heard = if mtc { host.mtc.heard(now_us) } else { host.clock.heard(now_us) };
            (heard, mtc.then_some(host.link.offset))
        };
        let state = self.transport.sent();
        let seconds = self.playhead();
        let ours = midi_sync::Ours {
            playing: state.playing,
            position: match mtc {
                // Timecode is the outside clock's seconds: ours less the offset.
                Some(offset) => seconds - offset,
                None => seconds * state.bpm / 60.0,
            },
            bpm: state.bpm,
        };
        let actions = match mtc {
            Some(offset) => midi_sync::correction(&heard, ours, 1.0 / 30.0, |outside| outside + offset, false),
            None => {
                let bpm = heard.rate.unwrap_or(state.bpm);
                midi_sync::correction(&heard, ours, midi_sync::LOCATE_BEYOND_BEATS, |beats| beats * 60.0 / bpm, true)
            }
        };
        for action in actions {
            let _ = self.move_transport(action);
        }
    }

    /// This device's settings now.
    pub fn device_settings(&self) -> device_settings::DeviceSettings {
        use device_settings::DeviceSettingsStore as _;
        self.settings.lock().unwrap_or_else(PoisonError::into_inner).settings()
    }

    /// Change one group of this device's settings and keep it. A file that
    /// couldn't be read or written is said on the span; the change holds
    /// while the engine runs either way. Taking a new output or
    /// render-ahead up (opening the device again) waits on the engine
    /// reopening its device.
    fn change_settings(&self, action: device_settings::DeviceAction) -> Result<device_settings::DeviceSettings, actions::Refusal> {
        use device_settings::DeviceSettingsStore as _;
        let store = self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let settings = store.change(action).map_err(actions::Refusal::KeyBindings)?;
        if let Some(trouble) = store.trouble() {
            tracing::warn!(%trouble, "device settings not kept in their file");
        }
        Ok(settings)
    }

    /// Move the transport, and keep where play started: a stop goes back
    /// there when this device's stop behaviour says so.
    fn move_transport(&self, action: transport::TransportAction) -> Result<(), transport::TransportError> {
        use transport::Transport as _;
        // As it will be once what's already sent is applied: a stop right
        // after play is a stop while playing.
        let before = self.transport.sent();
        let here = self.playhead();
        // The transport takes a play rate; the item players read a sample
        // a frame and don't follow one yet: refused rather than heard wrong.
        if let transport::TransportAction::SetPlayRate { rate } = action
            && rate != 1.0
        {
            return Err(transport::TransportError::PlayRateNotPlayed { rate });
        }
        let stopping = matches!(action, transport::TransportAction::Stop) && before.playing;
        let mut started = self.play_started.lock().unwrap_or_else(PoisonError::into_inner);
        let next = transport::play_started(*started, &action, here, before.playing);
        self.transport.execute(action)?;
        *started = next;
        if stopping && let Some(back) = transport::after_stop(self.device_settings().transport.stop, *started) {
            self.transport.execute(back)?;
        }
        Ok(())
    }

    /// Answer account actions and `get_account` from `accounts`: who one
    /// is, the app's (a local person, or an account server's). Replaces
    /// any before.
    pub fn open_accounts(&self, accounts: account::AccountsRef) {
        *self.accounts.lock().unwrap_or_else(PoisonError::into_inner) = Some(accounts);
    }

    fn accounts(&self) -> Option<account::AccountsRef> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The songs and setlists, once [`open_setlists`](Self::open_setlists) said where.
    pub fn setlist_store(&self) -> Option<SetlistStoreRef> {
        self.set().map(|set| set.store)
    }

    /// The setlist being played, and playing one.
    pub fn performer(&self) -> Option<SetPerformerRef> {
        self.set().map(|set| -> SetPerformerRef { Arc::new(Traced(set.performer)) })
    }

    /// Set playback, the setlist's songs one after another: the same
    /// performer, once [`open_setlists`](Self::open_setlists) said where.
    pub fn set_playback(&self) -> Option<set_playback::SetPlaybackRef> {
        self.set().map(|set| -> set_playback::SetPlaybackRef { Arc::new(Traced(set.performer)) })
    }

    /// A listening request answered by the render engine.
    fn listen(&self, action: render::ListenAction) -> Result<serde_json::Value, render::ListenError> {
        use render::{ListenAction as A, Listening as _};
        let value = |v: Result<serde_json::Value, serde_json::Error>| v.expect("our own values serialize");
        let listening = &self.listening;
        Ok(match action {
            A::Listen(request) => value(serde_json::to_value(listening.listen(request)?)),
            A::ListenHits(request) => value(serde_json::to_value(listening.listen_hits(request)?)),
            A::AlignMics(request) => value(serde_json::to_value(listening.align_mics(request)?)),
            A::MeasureMix(request) => value(serde_json::to_value(listening.measure_mix(request)?)),
            A::MeasureSections => value(serde_json::to_value(listening.measure_sections()?)),
            A::RenderPoints(request) => value(serde_json::to_value(listening.render_points(request)?)),
            A::RenderMix(request) => value(serde_json::to_value(listening.render_mix(request)?)),
            A::OpenLiveTap { point, keep_s } => value(serde_json::to_value(listening.open_live_tap(point, keep_s)?)),
            A::CloseLiveTap { point } => serde_json::Value::Bool(listening.close_live_tap(point)),
            A::ReadLiveTaps(request) => value(serde_json::to_value(listening.read_live_taps(request))),
            A::ReadListenCache => value(serde_json::to_value(listening.listen_cache())),
            A::SetListenCacheLimit { limit_mb } => value(serde_json::to_value(listening.set_listen_cache_limit(limit_mb))),
            A::ForgetListenCache => value(serde_json::to_value(listening.forget_listen_cache())),
            A::ReadTrackSamples(request) => value(serde_json::to_value(listening.track_samples(request)?)),
            A::ReadTrackPeaks(request) => value(serde_json::to_value(listening.track_peaks(request)?)),
        })
    }

    /// The song as the editor reads it: the project as it is now, each
    /// track's lanes, its regions as the sections a `where` names.
    fn song(&self) -> editing::Song {
        let state = self.project.state();
        editing::Song {
            lanes: state
                .compings
                .all()
                .iter()
                .filter_map(|owned| match owned.owner {
                    Owner::Track(track) => Some((track, owned.comping.clone())),
                    Owner::Item(_) => None,
                })
                .collect(),
            sections: state
                .marks
                .regions()
                .iter()
                .filter(|region| !region.name.is_empty())
                .map(|region| editing::Section {
                    name: region.name.clone(),
                    span: editing::Span {
                        from: region.start,
                        to: region.end,
                    },
                })
                .collect(),
            editing: state.editing,
            tracks: state.tracks,
            items: state.items,
            tempo: state.tempo,
        }
    }

    /// Open `path`: a session folder (or the `.session` file in one), by
    /// the session's rules; or a REAPER project (`.rpp`) or the JSON
    /// description of one, imported into the session open now as one step.
    /// Media is found from the folder. Gives back how a session opened, or
    /// what an imported file holds that the project can't yet. A song old
    /// Studio saved is refused, nothing written, with the import offered
    /// ([`OpenError::OldSession`], [`import_old_session`](Self::import_old_session)).
    pub fn open(&self, path: &Path) -> Result<Open, OpenError> {
        refuse_old(path)?;
        let is = |extension: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension));
        if path.is_dir() || is(session_history::EXTENSION) {
            let folder = if path.is_dir() { path } else { path.parent().unwrap_or(Path::new(".")) };
            self.media_in(folder);
            let (how, actions) = SessionOpened::of(self.session.open(folder)?);
            return Ok(Open::Session(how, actions));
        }
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|why| OpenError::Read { path: shown.clone(), why })?;
        let (building, not_carried) = if is("rpp") {
            let file = rpp::parse_project_text(&text).map_err(|why| OpenError::NotAReaperProject {
                path: shown,
                why: why.to_string(),
            })?;
            let opened = rpp_to_project::open(&file);
            (opened.actions, opened.not_carried)
        } else {
            let opened: ProjectState = serde_json::from_str(&text).map_err(|why| OpenError::NotAProject { path: shown, why })?;
            (opened.building_actions(), Vec::new())
        };
        self.media_in(path.parent().unwrap_or(Path::new("")));
        let mut actions = self.project.state().clearing_actions();
        actions.extend(building);
        self.project.execute_all(actions)?;
        Ok(Open::Imported(not_carried))
    }

    /// Prepare the project open now with the golden template, as old Studio
    /// did on opening a song (`engine_core::prepare`, organize on): its
    /// tracks filed into the template's folders and buses, their chains,
    /// the kit's and vocals' returns, the levels it finds by listening, its
    /// guide; as one step, so one undo takes it back. A project prepared
    /// already takes no step. No chart: [`prepare_with`](Self::prepare_with)
    /// lays one.
    pub fn prepare(&self) -> Result<PrepareReport, PrepareFailed> {
        self.prepare_with(PrepareOptions::default())
    }

    /// [`prepare`](Self::prepare), as `options` say: the song's chart laid
    /// over it first (its tempo map, sections, key and song markers, then
    /// the guide over its sections; `PrepareOptions::beside` for the `.kf`
    /// beside the file opened), the guide with the options given.
    pub fn prepare_with(&self, options: PrepareOptions) -> Result<PrepareReport, PrepareFailed> {
        let state = self.project.state();
        let prepared = prepare::actions(&state, &self.golden, &self.media, &options, &self.song_title())?;
        let actions = prepared.actions.len();
        if actions > 0 {
            self.project.execute_all(prepared.actions)?;
        }
        Ok(PrepareReport {
            actions,
            chart: prepared.chart,
            notes: prepared.notes,
        })
    }

    /// The guide's generated tracks muted, or heard again, as one step:
    /// how many changed. Old Studio's prepare with its guide muted is what
    /// the references' prepared set rendered.
    pub fn mute_guide(&self, muted: bool) -> Result<usize, PrepareFailed> {
        let actions = golden_template::mute_guide(&self.project.state(), muted);
        let changed = actions.len();
        if changed > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(changed)
    }

    /// The guide written again for the song as it is now (after its
    /// sections or tempo changed), as one step: never by itself. How many
    /// actions it took.
    pub fn regenerate_guide(&self) -> Result<usize, PrepareFailed> {
        let actions = prepare::regenerate_guide(&self.project.state(), &self.golden, &self.media)?;
        let count = actions.len();
        if count > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(count)
    }

    /// Tracks renamed since `before` (their names then: [`colours::names`])
    /// take their new name's colour from the golden template, unless their
    /// colour was chosen by hand: one step, announced like any edit. How many
    /// tracks were recoloured.
    pub fn recolour_renamed(&self, before: &[(track::TrackId, String)]) -> Result<usize, project::ProjectError> {
        self.recolour(before, false)
    }

    /// Every track with no colour coloured by its name (the template's
    /// rules): what a project built from names alone (a fixture) is given.
    pub fn colour_by_names(&self) -> Result<usize, project::ProjectError> {
        self.recolour(&[], true)
    }

    fn recolour(&self, before: &[(track::TrackId, String)], new_too: bool) -> Result<usize, project::ProjectError> {
        let Ok(template) = self.golden.template() else { return Ok(0) };
        let actions = colours::recolour(before, &self.project.state(), &template, new_too);
        let count = actions.len();
        if count > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(count)
    }

    /// Make a new, empty session in `folder` and open it. Refused if the
    /// folder holds a session already.
    pub fn new_session(&self, folder: &Path) -> Result<SessionOpened, OpenError> {
        refuse_old(folder)?;
        let (how, _) = SessionOpened::of(self.session.create(folder)?);
        self.media_in(folder);
        Ok(how)
    }

    /// Import the song old Studio saved at `from` (its song folder, a file
    /// in it, or its Styx folder) into a new session at `to`: made there,
    /// built from it as one step (one undo takes it back to empty), and
    /// saved. The old song is only read, and left as it was. Refused, before
    /// anything is written, when `from` isn't an old song or `to` holds a
    /// session already. Gives what it came to, and what it holds that the
    /// project can't yet.
    pub fn import_old_session(&self, from: &Path, to: &Path) -> Result<project_file::ImportReport, OpenError> {
        let opened = old_session::open(from, to).map_err(|why| OpenError::OldSessionUnread {
            path: from.display().to_string(),
            why,
        })?;
        self.session.create(to)?;
        self.media_in(to);
        let actions = opened.actions.len();
        if actions > 0 {
            self.project.execute_all(opened.actions)?;
        }
        let file = self.save()?;
        let not_carried = opened
            .not_carried
            .iter()
            .map(|entry| project_file::NotCarriedNote {
                place: entry.place.to_string(),
                what: serde_json::to_value(&entry.what)
                    .ok()
                    .and_then(|value| value.get("what")?.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                said: entry.what.to_string(),
            })
            .collect();
        Ok(project_file::ImportReport {
            format: opened.format.name().to_owned(),
            title: opened.title,
            folder: to.display().to_string(),
            file: file.display().to_string(),
            actions: u32::try_from(actions).unwrap_or(u32::MAX),
            not_carried,
        })
    }

    /// Write the session's text, `<folder>/<name>.session`. Gives the file.
    pub fn save(&self) -> Result<std::path::PathBuf, OpenError> {
        Ok(self.session.save()?)
    }

    /// Import session text from `file`: what differs from the project now,
    /// as one undo step. Gives how many actions it took.
    pub fn import(&self, file: &Path) -> Result<usize, OpenError> {
        Ok(self.session.import(file)?)
    }

    /// The session's document as the other copies of it see it (a window,
    /// another device): what it has, what another copy lacks, and taking in
    /// what arrived. What it takes in is kept in the session's history and
    /// played, like any step; what the engine is told (command line, HTTP,
    /// MCP) is in what it has.
    /// The engine's part in its session: the frame loop drives it (taking
    /// in, heartbeats, announcing what the engine was told), and the
    /// dispatch serves the session's actions through the same host.
    pub fn session_host(&self) -> SessionHost {
        self.session_host.clone()
    }

    /// Where the engine's session host gets carriers to share and connect
    /// over (the app's: a relay on 127.0.0.1). Until then both are refused.
    pub fn set_session_network(&self, network: Arc<dyn carrier::Network>) {
        self.session_host.set_network(network);
    }

    pub fn shared(&self) -> SharedDocumentRef {
        Arc::new(Traced(self.session.clone()))
    }

    /// The session folder open, if one is.
    pub fn session_folder(&self) -> Option<std::path::PathBuf> {
        self.session.folder()
    }

    /// Load each hosted effect's `state` (by node) into this engine's own
    /// instance of it: a copy of the song starting where the live one is.
    /// A state an instance refuses leaves it as it was made (its block's).
    fn load_plugin_states(&self, states: Vec<(Effect, plugin_host::State)>) {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(hosting) = &mix.hosting else { return };
        for (id, state) in states {
            if let Some(instance) = mix.effects.get(&id).and_then(|node| node.instance) {
                let _ = hosting.host.load_state(instance, state);
            }
        }
    }

    /// `act` on `by`'s timeline presence, and sent to everyone as theirs
    /// (their pointer and playhead kept). Refused for someone not in the
    /// session: a presence is a person's (join first).
    fn timeline_presence(&self, by: session::Author, act: &timeline::TimelineAction) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let mut timelines = self.timelines.lock().unwrap_or_else(PoisonError::into_inner);
        let next = timelines.get(&by).cloned().unwrap_or_default().apply(act).map_err(actions::Refusal::Timeline)?;
        let session = self.session_service.session();
        let device = session.device(by).ok_or(actions::Refusal::Session(session::SessionError::NotHere { author: by }))?;
        let presence = session::Presence {
            timeline: next.presence.clone(),
            ..device.presence.clone()
        };
        let at_ms = device.heard_ms;
        self.session_service
            .act(by, session::SessionAction::SetPresence { presence, at_ms })
            .map_err(actions::Refusal::Session)?;
        timelines.insert(by, next);
        Ok(None)
    }

    /// Find media in `folder`: a session's whose host is another process
    /// on this machine (a joined window's engine opens no folder of its
    /// own). Items name media relative to their session's folder, so
    /// without this a joined engine looks in its working folder and finds
    /// nothing. It reads what's there and builds peaks the host hasn't.
    pub fn use_media_of(&self, folder: &Path) {
        self.media_in(folder);
    }

    fn media_in(&self, folder: &Path) {
        let folder = folder.to_string_lossy().into_owned();
        let folder = if folder.is_empty() { ".".into() } else { folder };
        self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&folder);
        self.media.set_folder(folder.clone());
        video_decoder::VideoDecoder::set_folder(&*self.video.decoder, &folder);
        video_decoder::writer::VideoEncoder::set_folder(&*self.video_writer, &folder);
        media::PeakStore::set_folder(&*self.peaks, folder);
        self.peak_builder.forget();
        self.peak_builder.want(&self.project.state());
    }

    /// What every effect slot in the graph is: playing (its processor's
    /// name and latency) or unavailable (and why), in slot order.
    /// How many workers the graph runs its independent processors on
    /// beside the real-time thread (`Config::workers`, or the machine's).
    #[must_use]
    pub const fn workers(&self) -> usize {
        self.workers
    }

    /// How many blocks this engine's effects have slept through, all told
    /// (`effect_slot`'s sleep).
    pub fn effects_slept(&self) -> u64 {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects.values().filter_map(|node| node.controller.as_ref()).map(EffectSlotController::slept).sum()
    }

    /// How many blocks effects slept through in this engine's renders and
    /// listens, all told (old Studio's `offline_stats.slept`).
    pub fn rendered_asleep(&self) -> u64 {
        self.mixdown.slept.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn effects(&self) -> Vec<EffectReport> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects
            .iter()
            .map(|(id, node)| EffectReport {
                node: *id,
                slot: match id {
                    Effect::Block(block) => Some(*block),
                    Effect::Chain(_) => None,
                },
                effect: node.made.kind.processor().to_string(),
                status: node.status.clone(),
            })
            .collect()
    }

    /// Every meter, in the order things run: the whole graph, each
    /// processor, how late the device woke.
    pub fn meters(&self) -> Vec<ProcessorMeter> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.graph
            .meters()
            .into_iter()
            .map(|meter| ProcessorMeter {
                name: meter.meter.name(),
                node: meter.node.map(|node| node.to_string()),
                latency_frames: meter.meter.latency_frames(),
                stats: meter.meter.stats(),
            })
            .collect()
    }

    /// Report every meter and the device's xruns as metrics, free what the
    /// real-time side has finished with, and compensate a hosted plug-in's
    /// new latency. Call it every few seconds.
    pub fn report(&self) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.follow_hosted_latencies();
        mix.graph.collect();
        for effect in mix.effects.values() {
            (effect.collect)();
        }
        mix.graph.report();
        drop(mix);
        let status = self.device_status();
        tracing::info!(
            { telemetry::metric::DEVICE_XRUNS } = status.xruns,
            frames = status.frames,
            "device report"
        );
    }

    /// What the output is called, and what it's doing.
    pub fn device_name(&self) -> String {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().name()
    }

    /// Where the lighting goes from now on: an output service (the network,
    /// or an in-memory one in a test), or nowhere.
    pub fn set_dmx_out(&self, out: Option<DmxOutRef>) {
        self.dmx.set(out);
    }

    /// The DMX output the lighting goes to: its outputs listed, a universe
    /// patched to one (`dmx_out::OutputAction`).
    pub fn dmx_out(&self) -> Option<DmxOutRef> {
        self.dmx.get()
    }

    /// Offer the lighting outlet's universes to the DMX output now, stamped
    /// `at` seconds (what the forwarding thread does a few dozen times a
    /// second). Whether there was anything to offer.
    pub fn send_lights(&self, at: f64) -> bool {
        let offered = self.lights.lights().is_some() && self.dmx.get().is_some();
        dmx_outlet::forward_once(&self.lights, &self.dmx, at);
        offered
    }

    pub fn device_status(&self) -> Status {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().status()
    }

    /// What the null device has played (frames, the loudest sample), when
    /// it's the output ([`Output::Null`]).
    pub fn device_heard(&self) -> Option<null_device::Heard> {
        match &*self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::Null(null) => Some(null.heard()),
            Device::SoundCard(_) | Device::Offline(_) => None,
        }
    }

    /// Record video from `device` from now on (a camera, a capture card, a
    /// screen; a test's fake). Whatever was open closes, and a recording
    /// running is stopped without its items.
    pub fn set_video_device(&self, device: Box<dyn video_device::VideoDevice>) {
        let mut capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = capture.device.as_mut() {
            open.close();
        }
        let _ = capture.recorder.apply(&video_item::RecordAction::DisarmVideoCapture);
        capture.device = Some(device);
    }

    /// The project's picture edit at `rate` frames a second, as a list to
    /// hand to an editor (`video_edit_list::cmx3600` writes it as an EDL):
    /// what's on top frame by frame, a picture with its linked sound on
    /// channel B. A video item whose media hasn't been looked at is probed
    /// here (the document isn't changed); one the decoder can't read (no
    /// decoder on this platform, a file that's gone) is left out, and said.
    pub fn edit_list(&self, title: &str, rate: video::FrameRate) -> video_edit_list::EditList {
        use video_decoder::VideoDecoder as _;
        let state = self.project.state();
        let items: Vec<item::Item> = state
            .items
            .all()
            .iter()
            .map(|item| {
                let Some(mut video) = video_item::VideoItem::of(item).filter(|video| video.info.is_none()) else {
                    return item.clone();
                };
                video.info = self.video.decoder.probe(&video.source).ok();
                item::Item { data: video.to_data(), ..item.clone() }
            })
            .collect();
        let tracks: Vec<TrackId> = state.tracks.all().iter().map(|track| track.id).collect();
        video_edit_list::edit_list(title, &items, &tracks, rate)
    }

    /// Where video recording is.
    pub fn video_capture_state(&self) -> video_item::recording::RecordState {
        self.capture.lock().unwrap_or_else(PoisonError::into_inner).recorder.state()
    }

    /// A video capture action: arming opens the source, disarming closes it;
    /// starting opens the file (the system's writer); stopping finishes it
    /// and puts its video item on its track, one step, and says which.
    fn capture_video(&self, action: &video_item::RecordAction) -> Result<Option<serde_json::Value>, video_decoder::writer::CaptureError> {
        use video_decoder::writer::CaptureError;
        use video_item::RecordAction as Asked;
        let mut capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner);
        let Capture { device, recorder } = &mut *capture;
        match action {
            Asked::ArmVideoCapture { source, format } => {
                let Some(device) = device.as_mut() else {
                    return Err(CaptureError::Device {
                        error: video_device::VideoDeviceError::NoSuchSource { id: source.clone() },
                    });
                };
                recorder.apply(action)?;
                if let Err(error) = device.open(source, *format, recorder.callback()) {
                    let _ = recorder.apply(&Asked::DisarmVideoCapture);
                    return Err(CaptureError::Device { error });
                }
                Ok(None)
            }
            Asked::DisarmVideoCapture => {
                recorder.apply(action)?;
                if let Some(device) = device.as_mut() {
                    device.close();
                }
                Ok(None)
            }
            Asked::StopVideoCapture => {
                let Some(ran) = recorder.apply(action)? else { return Ok(None) };
                let id = item::ItemId(self.project.state().items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1);
                let actions: Vec<ProjectAction> = ran.finish(id, None).into_iter().map(ProjectAction::from).collect();
                if actions.is_empty() {
                    return Ok(Some(serde_json::json!({ "written": 0 })));
                }
                self.project
                    .execute_all(actions)
                    .map_err(|why| CaptureError::Encode { error: video_decoder::writer::EncodeError::Failed { file: ran.file.clone(), why: why.to_string() } })?;
                Ok(Some(serde_json::json!({
                    "item": id.0,
                    "file": ran.file.0,
                    "written": ran.written,
                    "dropped": ran.dropped,
                    "repeated": ran.repeated,
                })))
            }
            Asked::StartVideoCapture { .. } | Asked::RealignVideoCapture { .. } => recorder.apply(action).map(|_| None),
        }
    }

    /// The clock frame being heard now: what the device has played, less
    /// its output latency (offline, what has been rendered). What a
    /// display shows the picture of (`video_outlet`'s rule).
    pub fn heard_frame(&self) -> u64 {
        let status = self.device_status();
        status.frames.saturating_sub(u64::from(status.latency.output_frames))
    }

    /// The picture showing at clock frame `heard`: the top track (in the
    /// project's order) whose video outlet has a frame in effect then that
    /// isn't black. Read its pixels from [`Engine::video_pool`].
    pub fn picture_at(&self, heard: u64) -> Option<video::FrameHandle> {
        let pictures = self.pictures.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let black = self.video.black;
        self.project.state().tracks.all().iter().find_map(|track| pictures.get(&track.id)?.at(heard).filter(|frame| Some(*frame) != black))
    }

    /// The frames pictures are decoded into.
    pub fn video_pool(&self) -> &Arc<video::FramePool> {
        self.video.reader.pool()
    }

    /// Hand the real-time side any graph change still waiting.
    fn commit(&self) -> Result<(), GraphError> {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if mix.uncommitted {
            mix.graph.commit()?;
            mix.uncommitted = false;
        }
        Ok(())
    }

    /// Every strip's levels after its fader (peak, hold, RMS, clips), read
    /// at the caller's pace: keep the handle and call
    /// [`Meters::levels`] (or [`Meters::track`], [`Meters::master`]) as often
    /// as it draws. Never waits on the audio thread.
    #[must_use]
    pub fn levels(&self) -> Meters {
        self.meters.clone()
    }

    /// How late the graph's output is behind its sources, frames: the
    /// latency it compensates (its effects' that aren't bypassed, along the
    /// longest path), as the project now has it.
    ///
    /// # Errors
    ///
    /// The graph couldn't take the project's latest changes.
    pub fn latency(&self) -> Result<u32, GraphError> {
        self.commit()?;
        Ok(self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.latency())
    }

    /// Render the next `frames` frames into `samples`, interleaved. With
    /// room for them already, the rendering thread allocates nothing. Only
    /// the offline output renders.
    pub fn render_into(&self, frames: u64, samples: &mut Vec<f32>) -> Result<(), RenderError> {
        let Some(set) = self.set() else {
            return self.render_part(frames, samples);
        };
        // A setlist's hand-over is made on its frame: rendered up to it,
        // the next song loaded, rendered on from it.
        let now = self.device_status().frames;
        set.performer.render(now, frames, |part| self.render_part(part, samples)).map_err(|why| match why {
            set_performance::RenderError::Render(why) => why,
            set_performance::RenderError::Perform(why) => RenderError::Set(why),
        })
    }

    /// Offline only: from now on the inputs hear `channels` (one list of
    /// samples per input, at the engine's rate), round and round, in place
    /// of the loopback: an instrument at the inputs, so a track monitoring
    /// its input plays through its chain live with no sound card.
    pub fn play_at_inputs(&self, channels: Vec<Vec<f32>>) -> Result<(), RenderError> {
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        offline.hear(audio_device::fake::Microphone::looping(channels))?;
        Ok(())
    }

    /// How many effects the engine has made, ever: what a change that
    /// should move a value live (and not make its effect again) is held to.
    pub fn effects_made(&self) -> u64 {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).made_effects
    }

    /// The signal presets the engine keeps (the user's and the factory's),
    /// for a front end's list: what a save added is there at once.
    pub fn presets(&self) -> signal::Presets {
        use signal::PresetLibrary as _;
        self.presets.lock().unwrap_or_else(PoisonError::into_inner).presets()
    }

    fn render_part(&self, frames: u64, samples: &mut Vec<f32>) -> Result<(), RenderError> {
        // Changes still waiting for the real-time side are taken by the
        // blocks rendered now: refusing to render would wait for ever.
        match self.commit() {
            Ok(()) | Err(GraphError::Busy { .. }) => {}
            Err(other) => return Err(other.into()),
        }
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        offline.render_into(frames, samples)?;
        Ok(())
    }

    /// Render the whole song as a 32-bit float WAV file, as the old
    /// engine's `MIX_RENDER` did: from the song's start to its end
    /// ([`ProjectState::song_frames`]), the project only (no metronome),
    /// through the render service on a copy of the song, so playback isn't
    /// touched. Gives the file and how many frames it holds.
    pub fn render_song_wav(&self) -> Result<(Vec<u8>, u64), RenderError> {
        // The render service's whole-song master, through a copy of the
        // song: playback isn't touched.
        let renders = render_engine::RenderEngine::new(self.mixdown.clone()).with_jobs(self.jobs.clone());
        let mut files = renders.render_samples(&render::RenderRequest::default()).map_err(RenderError::Render)?;
        let (_, samples) = files.pop().ok_or(RenderError::Render(render::ListenError::Render(render::RenderError::NothingToRender)))?;
        let rendered = offline_device::Rendered {
            config: audio_device::Config {
                rate: self.config.rate,
                block_frames: self.config.block_frames,
                channels: self.config.channels,
                inputs: 0,
            },
            start: 0,
            samples,
        };
        let frames = rendered.samples.len() as u64 / u64::from(self.config.channels.max(1));
        let mut wav = std::io::Cursor::new(Vec::new());
        offline_device::write_wav(&rendered, &mut wav)?;
        Ok((wav.into_inner(), frames))
    }

    /// Render the next `frames` frames as a 32-bit float WAV file, as fast
    /// as the machine can. Only the offline output renders.
    pub fn render_wav(&self, frames: u64) -> Result<Vec<u8>, RenderError> {
        self.commit()?;
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        let rendered = offline.render(frames)?;
        let mut wav = std::io::Cursor::new(Vec::new());
        offline_device::write_wav(&rendered, &mut wav)?;
        Ok(wav.into_inner())
    }
}


/// A refusal of [`Engine::execute`], naming its contract.
impl From<EngineError> for actions::Refusal {
    fn from(why: EngineError) -> actions::Refusal {
        match why {
            EngineError::Transport(why) => why.into(),
            EngineError::Project(why) => why.into(),
            EngineError::AudioItem(why) => why.into(),
            EngineError::MidiItem(why) => why.into(),
            EngineError::Chart(why) => why.into(),
            EngineError::VideoItem(why) => why.into(),
            EngineError::LightingItem(why) => why.into(),
        }
    }
}

/// An edit's outcome as the project's actions, in the order the editing
/// contract applies them: comping, then items, then editing.
fn outcome_actions(outcome: &EditOutcome) -> Vec<ProjectAction> {
    let comping = outcome.comping.iter().map(|(track, action)| {
        ProjectAction::Lanes(project::lanes::LaneAction {
            owner: Owner::Track(*track),
            action: action.clone(),
        })
    });
    let items = outcome.items.iter().cloned().map(ProjectAction::Item);
    let editing = outcome.editing.iter().cloned().map(ProjectAction::Editing);
    comping.chain(items).chain(editing).collect()
}

/// Every action there is, as the command line and MCP list them: its
/// name, its effect, the permission it needs, and the schema of what it
/// takes (its contract's variant).
/// A device's part in its session (`session-host`): a window's for its
/// person, the engine's for no one. Named here, the one assembly that names
/// it.
pub type SessionHost = session_host::Host;

/// The person a window's session host is.
pub type Me = session_host::Me;

/// A window's session host: `me` on the copy `shared` (its author's peer
/// on the carrier), sharing and connecting over `network`.
pub fn window_host(shared: SharedDocumentRef, me: Me, now_ms: f64, network: Arc<dyn carrier::Network>) -> SessionHost {
    let peer = me.author.peer();
    session_host::Host::new(shared, peer, Some(me), now_ms).with_network(network)
}

pub fn catalog() -> serde_json::Value {
    let entries: Vec<serde_json::Value> = actions::CATALOG
        .iter()
        .map(|entry| {
            serde_json::json!({
                "name": entry.name.to_string(),
                "action": entry.name.action,
                "contract": entry.name.contract,
                "effect": entry.effect,
                "needs": entry.needs,
            })
        })
        .collect();
    serde_json::Value::Array(entries)
}

/// A song old Studio saved at `path`, refused: opening one is importing it.
fn refuse_old(path: &Path) -> Result<(), OpenError> {
    match old_session::find(path) {
        Some(found) => Err(OpenError::OldSession {
            path: path.display().to_string(),
            format: found.format.name().to_owned(),
        }),
        None => Ok(()),
    }
}

/// An `open` that can't happen is the project's refusal.
impl From<OpenError> for EngineError {
    fn from(why: OpenError) -> EngineError {
        match why {
            OpenError::Refused(refused) => EngineError::Project(refused),
            other => EngineError::Project(ProjectError::Project(ProjectRefusal::Unreadable { why: other.to_string() })),
        }
    }
}

impl From<PrepareFailed> for EngineError {
    fn from(why: PrepareFailed) -> EngineError {
        match why {
            PrepareFailed::Refused(refused) => EngineError::Project(refused),
            other => EngineError::Project(ProjectError::Project(ProjectRefusal::Unreadable { why: other.to_string() })),
        }
    }
}

/// The document actions an engine action is, against `state`: an item
/// linked to another takes it along; an item kind's edit is the item
/// actions its contract says. (A transport action isn't one.)
fn document_actions(state: &ProjectState, action: &EngineAction) -> Result<Vec<ProjectAction>, EngineError> {
    Ok(match action {
        EngineAction::Transport(_) => Vec::new(),
        // An item linked to another (a picture and its sound) takes it along.
        EngineAction::Project(ProjectAction::Item(action)) => keep_linked(&state.items, action).into_iter().map(Into::into).collect(),
        EngineAction::Project(action) => vec![action.clone()],
        EngineAction::AudioItem(action) => action.to_item_actions(&state.items)?.into_iter().map(ProjectAction::from).collect(),
        // A MIDI edit is the item actions its contract says, against the
        // items and the tempo map as they are.
        EngineAction::MidiItem(action) => action.to_item_actions(&state.items, &state.tempo)?.into_iter().map(ProjectAction::from).collect(),
        // A chart edit is its chart item's MIDI written again, the song laid
        // out by the chart (`chart_editing`).
        EngineAction::Chart(action) => chart_editing::edit_song(state, action)?,
        EngineAction::VideoItem(action) => action.to_item_actions(&state.items)?.into_iter().map(Into::into).collect(),
        // A lighting item's edit is its item's data, as its contract says.
        EngineAction::LightingItem(action) => action.to_item_actions(&state.items)?.into_iter().map(Into::into).collect(),
    })
}

/// The engine action a batch's step is, when it edits the document.
fn engine_action_of(action: &actions::Action) -> Option<EngineAction> {
    use actions::Action;
    Some(match action {
        Action::AudioItem(action) => EngineAction::AudioItem(action.clone()),
        Action::MidiItem(action) => EngineAction::MidiItem(action.clone()),
        Action::Chart(action) => EngineAction::Chart(action.clone()),
        Action::VideoItem(action) => EngineAction::VideoItem(action.clone()),
        Action::LightingItem(action) => EngineAction::LightingItem(action.clone()),
        other => EngineAction::Project(other.project()?),
    })
}

/// The engine is a follower of its own document.
impl changes::Changes for Engine {
    fn since(&self, since: Option<u64>) -> changes::Happened {
        self.changes().since(since)
    }

    fn applied(&self) -> architect::Subscription<changes::Applied> {
        use tokio_stream::StreamExt;
        Box::pin(tokio_stream::wrappers::BroadcastStream::new(self.applied.subscribe()).filter_map(Result::ok))
    }
}

/// Seconds since 1970, for the history's steps and the song's files.
fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}
