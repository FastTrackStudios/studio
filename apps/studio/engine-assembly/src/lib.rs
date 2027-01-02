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
#![expect(
    clippy::result_large_err,
    reason = "OpenError and the session's errors say where and why a song did not open"
)]

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, TryLockError},
};

mod automate;
mod effects;
mod elsewhere;
pub mod freeze;
pub use render_engine::delivery;
mod dropouts;
mod guard;
mod idle;
pub mod load_feed;
pub use guard::BufferGuard;
mod meters;
mod mixdown;
pub use mixdown::{audition::info_of as loop_info_of, left_out_of_exports};
mod monitor;
mod parts;
mod peaks;
mod quiet;
pub mod rig;
mod song_analysis;
mod song_differences;
mod song_transport;
mod sound_path;
pub use sound_path::traced as sound_traced;
mod stop;
mod taps;

pub use elsewhere::Away;
pub use load_feed::LOADING_AUDIO;
pub use parts::at_windows::{AtWindow, Edit, STILL_ON_ITS_WAY};
pub use parts::chart_piano::ChartPiano;
pub(crate) use parts::devices::Device;
pub use parts::devices::{at_startup, on_saved_output};
pub use parts::gain_staging::gain_staged;
pub use parts::health::{Outside, ProcessorMeter};
pub(crate) use parts::hosting::Hosted;
pub use parts::hosting::{EffectOff, EffectReport, Settling};
pub use parts::import_export::song_name;
pub use parts::in_place::OnceInPlace;
pub(crate) use parts::leaving::Windows;
pub use parts::leaving::{ANOTHER_SONG_IN_IT, CAME_LATE, NOT_IN_THE_SONG, NOT_OF_THE_SONG, NOT_THERE_IN_TIME, Unkept, UntitledHome};
pub use parts::lighting::{LightingHold, desk_steps, venue_steps};
pub use parts::macros::Macros;
pub use parts::media::{kinds, kinds_with};
pub use parts::media_finding::relinked;
pub(crate) use parts::midi::MidiHost;
pub use parts::mix::SilentPlugin;
pub use parts::mix::monitor::{LowLatency, MonitorRoute, PartLate};
pub(crate) use parts::mix::{Live, Mix, wire};
pub use parts::playing::NotPlayed;
pub use parts::project::{WorkedOut, allowed, edit_report, notes_gone, unless_compared, with_following_edits, worked_out};
pub(crate) use parts::recording::RECORD_HEADROOM;
pub use parts::render::RenderError;
pub use parts::session::{
    Me, Open, OpenError, SessionHost, SessionOpened, is_session_folder, refuse_in_another_songs_folder, song_it_is_beside, window_host,
};
pub use parts::setlists::{HeardNow, Readiness, RolledOn};
pub(crate) use parts::setlists::{Rolled, Setlists};
pub use parts::songs::FoundSong;
pub use parts::transport::Leader;
pub(crate) use parts::transport::{Lead, LinkHost};
pub(crate) use parts::video::Pictures;

/// Who asked for an action [`Engine::run`] hands a part: its request's author.
#[derive(Clone, Copy)]
pub(crate) struct Asked {
    pub(crate) by: session::Author,
}

pub(crate) use effects::{EffectStatus, Hosting};
pub use meters::{Meters, MixLevels};
/// The registry of built-in effects: what each is, and making one alone (for tests that sweep them all).
pub mod registry {
    pub use crate::effects::{BLOCKS, built_ins, make, one_block};
}

use architect::{Traced, rt::BlockStats};
use audio::{Audio, AudioBuffer};
use audio_device::{AudioDevice, DeviceError, Status};
use audio_item::{AudioItemAction, AudioItemError};
use audio_item_document::AudioItemDocument;
use audio_item_player::AudioItems;
use click_instrument::ClickInstrument;
use dmx_out::DmxOutRef;
use editing::{EditOutcome, service::EditorRef};
use effect_slot::{EffectSlot, EffectSlotController};
use graph::{Changes, Description, GraphError, NodeId};
use graph_engine::GraphController;
use item::{ItemKinds, ItemPlayer, Song};
use lighting_item::{LightingItemAction, LightingItemError};
use lighting_item_document::LightingItemDocument;
use lighting_item_player::{LightingItems, LightingSource};
use media::{MediaStore, MediaStoreRef};
use midi::Midi;
use midi_item::{MidiItemAction, MidiItemError};
use midi_item_document::MidiItemDocument;
use midi_item_player::MidiItems;
use null_device::NullDevice;
use offline_device::OfflineDevice;
use plugin_host::{InstanceId, PluginHost, Reloading as _};
use processor::Format;
use project::{Project, ProjectAction, ProjectError, ProjectRef, ProjectRefusal, ProjectState, lanes::Owner};
use project_graph::Effect;
use project_graph::{Makes, Plays, Role};
use project_import::NotCarried;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use session_history::{Opened, SessionError, SessionHistory};
pub use session_history::{Pending, folder_for, song_file};
use set_performance::Performer;
use setlist::{SetPerformer as _, SetPerformerRef, SetlistStore as _, SetlistStoreRef};
use setlist_files::{FolderStore, Folders};
use sound_card::SoundCard;
pub use stop::Stop;
use sync::SharedDocumentRef;
use video_item::{VideoItemAction, VideoItemError, keep_linked};
use vocal_tuning::{Tuner as _, TunerRef, TuningAction};
/// The rate `output` (empty: the system's default output) runs at now,
/// if it's there: what an engine on it should run at.
#[must_use]
pub fn output_rate(output: &str) -> Option<u32> {
    sound_card::output_rate(output)
}
use strip_fader::StripFader;
use strip_fader::strips::{self, Fader};
use time::{Block, ClockRef, SampleRate};
use track::TrackId;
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

/// How long the finished sound waits for whoever sends it on: longer than a
/// thread that isn't real-time is ever held up, and all that a listener's
/// buffer holds, so one who comes back lost nothing.
const OUTGOING_SECONDS: usize = 4;

/// Where the lighting outlet's DMX goes, unless [`Engine::set_dmx_out`] says otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DmxOutput {
    /// Nowhere.
    #[default]
    Off,
    /// The outputs' sender (`dmx-artnet`): sACN and Art-Net on the network
    /// and USB serial ports, each universe once it's patched to an output
    /// ([`Engine::dmx_out`]).
    Sender,
}

/// The block an offline render plays in: four times the live one. A
/// render's every block crosses into each sandboxed plug-in's process and
/// back, so fewer, longer blocks cost fewer crossings for the same sound
/// (the Coco mix's whole song, sandboxed: 471 s in 256-frame blocks, 184 s
/// in 1024-frame ones on airlock; 480 s and 274 s on Voyager, the renders
/// alike to −21.7 dB, the floor its reverbs leave between two renders).
pub const OFFLINE_BLOCK_FRAMES: u32 = 1024;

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
    /// Null output only: the frames of what it plays to keep, from its
    /// first (`device_heard().tape()`); 0 none. A test listens to a play
    /// in real time with it.
    pub tape_frames: usize,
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
    /// Buffer Guard ([`guard`]): the tracks nothing live touches rendered
    /// ahead in blocks of their own. `None`: the engine has none (every
    /// offline render, and the mixdown's copies); `Some`: it can, from when
    /// the render-ahead setting turns it on (`render_ahead.set_render_ahead`).
    pub buffer_guard: Option<BufferGuard>,
    /// The sound card's devices (a rig's interface), when not the system's
    /// defaults: chosen once at launch, so held for the process.
    pub sound_card: Option<&'static sound_card::Choice>,
    /// A sound card that isn't there yet, or refuses, is waited for
    /// ([`Engine::keep_device`]) instead of the engine not starting.
    pub waits_for_card: bool,
    /// The transport on the first block: `None`, stopped at the start at
    /// [`bpm`](Self::bpm). The mixdown's copies start already playing from
    /// their render's start, so no play is started and nothing fades in
    /// (play's fade-in, [`transport::DECLICK_FRAMES`], is for what's heard
    /// live): a render is the song's samples from its first frame.
    pub transport: Option<TransportState>,
    /// Whether a setlist opened has every song made ready ahead (its
    /// session, lights, players and media whole in memory: going to a song
    /// waits on as little as it can), a desktop's way. `false` holds only
    /// the song it plays, each loaded when it's gone to: a phone's, which
    /// iOS stops for its memory long before a set's worth of songs is in it.
    pub prepare_set: bool,
    /// Whether what is worked out from a song's recordings is kept beside
    /// them (`Media/Peaks`): their waveforms, for a window that draws them,
    /// and what its tuned takes were heard to be. `false`: playing a song
    /// writes nothing near it.
    pub keep_beside_media: bool,
    /// Another app on this computer has the song open and plays its sound:
    /// this engine runs its lights in time with it, and neither loads nor
    /// makes anything of its sound (no media, no effect, no plug-in).
    pub heard_beside: bool,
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
            tape_frames: 0,
            workers: None,
            realtime_workers: None,
            buffer_guard: None,
            sound_card: None,
            waits_for_card: false,
            transport: None,
            prepare_set: true,
            keep_beside_media: true,
            heard_beside: false,
        }
    }
}

/// Every action anyone can run on the engine, from any front end. As JSON
/// each is its own action, `{"action": "play"}`, `{"action": "set_mute", "id": 2, "muted": true}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum EngineAction {
    Transport(TransportAction),
    Project(ProjectAction),
    AudioItem(AudioItemAction),
    /// An edit of a take's notes: its audio item's fields.
    Tuning(vocal_tuning::TuningAction),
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
    Tuning(#[from] vocal_tuning::TuningError),
    #[error(transparent)]
    MidiItem(#[from] MidiItemError),
    /// Refused by a part (a registered feature), or for want of one.
    #[error(transparent)]
    Refused(Box<actions::Refusal>),
    #[error(transparent)]
    VideoItem(#[from] VideoItemError),
    #[error(transparent)]
    LightingItem(#[from] LightingItemError),
}

/// The JSON Schema of every action: the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EngineAction)
}

/// Everything the engine is made of, as the contracts' handles.
pub struct Engine {
    /// No edits and no background work while it's on (`parts::show_mode`).
    /// First, so the work goes on, and ends, before what waits for it goes.
    show_mode: parts::show_mode::ShowModeHere,
    #[cfg(target_os = "linux")]
    _code: Option<realtime_thread::resident::Code>,
    pub clock: ClockRef,
    pub transport: TransportRef,
    pub project: ProjectRef,
    /// The same document as `project`, for what only a session does: its
    /// folder made, opened and saved, text imported.
    session: SessionHistory,
    pub media: MediaStoreRef,
    /// The media store's ended loads as of the mix's last follow for them
    /// (`wait_for_media`).
    media_followed: Arc<std::sync::atomic::AtomicU64>,
    /// Hears takes and plays them tuned.
    pub tuner: TunerRef,
    /// How many takes heard the mix has followed, as for media.
    takes_followed: Arc<std::sync::atomic::AtomicU64>,
    /// What opening a session is doing right now (`loading`'s progress):
    /// what the splash, a window's in-place view and an agent read.
    pub loading: load_feed::Feed,
    /// Gives back the memory a song left behind.
    free_pages: Arc<parts::free_pages::FreePages>,
    /// The same store, as itself: what its reader holds.
    streamed: Arc<Traced<media_store::FileStore>>,
    /// The app's video, once registered ([`Engine::register_video`]): the
    /// video kind's player, its frames, capture into the session.
    video: std::sync::RwLock<Option<Arc<dyn video_making::Video>>>,
    /// The frames pictures are read from with no video registered: one, black.
    no_video: Arc<video::FramePool>,
    /// Each media file's peaks, built off the audio thread as audio items
    /// appear: what the arrangement draws waveforms from.
    pub peaks: media::PeakStoreRef,
    peak_builder: Arc<peaks::Builder>,
    levels: Arc<render_engine::levels::Levels>,
    /// Songs streamed in, the quality heard, songs prepared to share
    /// (`streaming-store`).
    pub streaming: media_streaming::StreamingRef,
    /// Computed edits and their reads, worked out against the project and
    /// its media (`editing-engine`).
    pub editor: EditorRef,
    /// Renders and listens, offline, through a copy of the song
    /// (`render-engine` over [`mixdown::EngineMixdown`]).
    pub listening: render::ListeningRef,
    /// What renders with trial changes are made by (`parts::trial`).
    trials: render_engine::Trials,
    /// What gets a sleeping mix going again.
    pub(crate) wake: Arc<idle::Wake>,
    /// The live taps (`listen.open_live_tap`), for reading a tap's samples.
    pub live_taps: Arc<dyn render::LiveTapping>,
    /// The finished sound as it leaves, with its place in the song, for
    /// whoever hears it on another machine.
    pub outgoing: live_tap::Outgoing,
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
    dropouts: Arc<std::sync::atomic::AtomicU64>,
    sound_clock: Option<Arc<graph_engine::SoundClock>>,
    resident: Option<realtime_thread::resident::Budget>,
    sound_source: Arc<std::sync::atomic::AtomicU64>,
    sound_watch: Mutex<parts::health::standstill::Watch>,
    effect_load: Mutex<parts::health::EffectLoad>,
    /// What renders and listens play the song through.
    mixdown: Arc<mixdown::EngineMixdown>,
    /// The bounces made (`parts::bounce`).
    bounces: render_engine::bounce::Bounces,
    album: render_engine::album::Album,
    pub audition: render_engine::audition::Audition,
    pads: Arc<parts::setlists::pads::Pads>,
    monitor_pair: monitor::Control,
    /// Renders and listens of songs that aren't open, by folder: each over
    /// that song's document, made when first asked (`parts::songs`).
    song_listening: Mutex<BTreeMap<PathBuf, (SessionHistory, render::ListeningRef)>>,
    /// Where relative media is found now, for the copies.
    media_folder: Arc<Mutex<String>>,
    /// What looking for the open song's missing media came to, and how many
    /// times it has been looked for.
    media_finding: Mutex<(u64, media_finding::Finding)>,
    /// The whole show recorded, whatever song is open (`parts::show_recording`).
    show_recording: parts::show_recording::ShowRecordingHere,
    /// Whose turn it is, standing by for another computer (`parts::standby`).
    standby: parts::standby::StandbyHere,
    /// The show written down as it goes (`parts::show_log`).
    show_log: Mutex<parts::show_log::ShowLogging>,
    /// The cue line as last looked at (`parts::calls`).
    calls: Mutex<parts::calls::CallsHere>,
    /// What plays from the clip grid (`parts::clips`).
    clips: Mutex<parts::clips::ClipsHere>,
    /// The project file the open song was imported from, until it's saved
    /// in a folder of its own.
    imported_from: Mutex<Option<PathBuf>>,
    /// What that file holds that the project doesn't, in words.
    not_imported: Mutex<Arc<Vec<String>>>,
    /// The song open, while it plays media from the folder it was brought from.
    brought: Mutex<Option<parts::session::Brought>>,
    /// What a song keeps as it's left, and where one with no folder goes.
    leaving: Arc<parts::leaving::Leaving>,
    pub config: Config,
    /// How many workers the graph runs on beside the real-time thread.
    workers: usize,
    /// Ends the effect library's watcher thread when the engine is dropped,
    /// or another library is opened ([`Engine::open_effect_library`]).
    effect_watch: Mutex<Option<parts::lighting::WatchStop>>,
    /// What the audio callback's thread was given, as the health says it.
    audio_priority: Arc<Mutex<String>>,
    /// Buffer Guard, when the engine has it.
    guard: Option<Guard>,
    mix: Arc<Mutex<Mix>>,
    /// How songs are heard now, read without the mix's lock (`Mix::hearing_now`).
    hearing_now: Arc<Mutex<setlist::Hearing>>,
    /// The mix against its reference, read without the mix's lock.
    compared_now: Arc<Mutex<reference_compare::Compared>>,
    /// How it renders: what its plug-in host is made for.
    rendering: effect_making::Rendering,
    /// Automation written by hand: the writer, and what faders hold.
    writing: Arc<parts::writing::Writing>,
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
    /// The windows' copies of the song ([`Engine::has_window`]).
    windows: Mutex<Vec<Arc<parts::at_windows::AtWindow>>>,
    session_service: session::SessionHostRef,
    /// What pairing the session open with its venue dropped and found
    /// (`patch_import.pairing`): a session that copied a venue in, opened,
    /// is paired and its copy dropped (features/lighting/WIRING.md).
    paired: Mutex<Option<Result<show_import::pairing::Migration, show_import::pairing::PairError>>>,
    /// Looking whether something else wrote the song's file.
    looking_outside: Arc<std::sync::atomic::AtomicBool>,
    /// What the session just opened had of its drums' markers moved to hit
    /// items (`show_import::drum_markers`; read with
    /// `lighting_item_read.drum_hits`'s `opened`).
    drums_moved: Mutex<Option<show_import::drum_markers::Migration>>,
    /// The fixtures under test (`playback.test_fixture`): held above the
    /// show, as bytes laid over the outlet's frame, until released.
    fixture_tests: Mutex<playback::Tests>,
    /// The stage frozen (`playback.freeze`): every fixture's bytes as they
    /// were when it froze and the level its intensity is held at, laid
    /// over the outlet's frame under the fixtures under test.
    frozen: Mutex<Option<(Vec<parts::lighting::Frozen>, f32)>>,
    /// What a desk press reads of the project (the desk, the lighting
    /// items' press starts, the tempo), kept while a batch of presses is
    /// held (`hold_lighting_builds`): read once for the batch, not cloned
    /// whole for each press. Any other action lets it go.
    press_reads: std::sync::Arc<Mutex<parts::lighting::PressReads>>,
    /// Whether the transport was playing when the control loop last
    /// looked: a start lets go of a freeze (`let_freeze_go_on_play`).
    played_when_looked: std::sync::atomic::AtomicBool,
    /// The steps taken through `run`, in order, that undo takes back: a
    /// paired session's rig edits are the venue's files, outside the
    /// document's history, so undo reaches them here
    /// (`parts::lighting::VenueSteps`).
    venue_steps: Mutex<parts::lighting::VenueSteps>,
    /// The session's opens the on-open steps have run for
    /// ([`Engine::song_opened_if_new`]).
    songs_seen: Mutex<u64>,
    /// The open the mix followed from its song's own folder as it came in
    /// place ([`Engine::open`]): the on-open steps needn't have it follow again.
    followed_open: std::sync::atomic::AtomicU64,
    /// Who waits for the song being opened to be in place.
    in_place: parts::in_place::InPlace,
    /// The comments on the mix as each asker last saw them.
    looks: Mutex<parts::review::Looks>,
    /// Each person's timeline presence (edit cursor, time selection, loop
    /// range, selection, razor areas) asked of the engine by a front end
    /// with no window of its own (an agent, the command line), by author:
    /// sent to everyone as that person's presence.
    timelines: Mutex<BTreeMap<session::Author, timeline::Timeline>>,
    /// The preset library: in memory until the app opens its folders.
    presets: Mutex<signal::PresetLibraryRef>,
    /// This device's settings (key bindings, stop behaviour, render-ahead,
    /// the output): in memory until the app says where its config is.
    plugin_roots: Mutex<Vec<std::path::PathBuf>>,
    settings: Mutex<device_settings::DeviceSettingsStoreRef>,
    /// Where this device's macros in files are.
    macro_folder: Mutex<Option<std::path::PathBuf>>,
    /// Where play started, for a stop that returns there.
    play_started: Arc<Mutex<Option<f64>>>,
    playback_end: Mutex<Option<parts::transport::PlaybackEnd>>,
    /// A seek's pre-roll under way: the play it ends in, until it plays or
    /// another transport action takes it back.
    pub(crate) preroll: Arc<Mutex<parts::transport::Preroll>>,
    /// Where to land a setlist's song an outside player went to.
    pub(crate) switch_to: Arc<Mutex<Option<f64>>>,
    pub(crate) land_on: Arc<Mutex<Option<u64>>>,
    /// Nothing to roll on into at the end the playhead is near: not asked
    /// again until it's away from it ([`Engine::roll_on`]).
    pub(crate) roll_refused: std::sync::atomic::AtomicBool,
    /// The next song isn't made ready: gone to at this one's end, not before.
    pub(crate) roll_waits: std::sync::atomic::AtomicBool,
    /// The frame the next song lands on, the set having gone to it by
    /// itself ([`Engine::roll_on`]); `u64::MAX` while it's being opened.
    pub(crate) rolls_in_at: std::sync::atomic::AtomicU64,
    /// The entry an outside player went to that isn't here, and when it was asked for.
    pub(crate) entry_refused: Mutex<Option<(u64, std::time::Instant)>>,
    /// The last time the set went on by itself ([`Engine::rolled`]).
    pub(crate) rolled: Mutex<Option<Rolled>>,
    /// Its patches still to be sent ahead of it.
    pub(crate) patches_ahead: Mutex<Vec<parts::patches::Ahead>>,
    /// Whether that song's levels wait for it ([`Engine::roll_on`]).
    pub(crate) levels_wait: std::sync::atomic::AtomicBool,
    /// The open song's tempo, meter and click, the transport's too.
    pub(crate) song_transport: Arc<song_transport::SongTransport>,
    /// The output chosen last time, while it isn't there ([`Engine::keep_device`]).
    /// And since when it's been there and refused.
    pub(crate) absent_output: Mutex<Option<(audio_device::OutputChoice, Option<std::time::Instant>)>>,
    /// When the sound card open went, while it's gone.
    pub(crate) device_lost_at: Mutex<Option<std::time::Instant>>,
    /// The person allowed the input, not opened since.
    pub(crate) input_allowed: Arc<std::sync::atomic::AtomicBool>,
    /// The inputs' loudest samples, for a meter.
    pub(crate) input_peaks: device_input::InputReader,
    /// The device last looked at: how long the computer had been on and
    /// awake then ([`Engine::keep_device`]).
    pub(crate) looked_awake: Mutex<parts::devices::Awake>,
    /// Who started the recording under way: its stop by the post-roll is theirs.
    pub(crate) recording_by: Mutex<Option<parts::recording::RecordingBy>>,
    /// Takes a window is putting in its copy, till they're seen in this one.
    pub(crate) handed: Mutex<Option<parts::recording::Handed>>,
    /// The song being recorded into: its folder, and which document it was
    /// (`SessionHistory::which`): another since, or not.
    pub(crate) recording_in: Mutex<Option<parts::recording::SongOf>>,
    /// See [`Engine::recording_step`].
    pub(crate) recording_step: Arc<Mutex<()>>,
    /// The song on another machine, when it is, and what's told to the
    /// device's callback of it ([`Engine::go_elsewhere`]).
    pub(crate) elsewhere: Arc<elsewhere::Elsewhere>,
    pub(crate) mouth: Mutex<elsewhere::Mouth>,
    /// The computer's MIDI ports once opened, and the settings asked for
    /// before they were.
    midi: Mutex<MidiHost>,
    /// Control surfaces: their mappings, what each was sent, and what
    /// each has said and isn't handled yet.
    surfaces: Mutex<Hosted>,
    /// What the network's surfaces are timed from.
    surfaces_since: std::time::Instant,
    /// How the transport keeps time with the outside, and the clock it
    /// follows.
    link: Arc<Mutex<LinkHost>>,
    /// Every document step applied through `run` and `run_batch`, numbered,
    /// for whoever follows it (`changes`).
    changes: Mutex<changes::ChangeLog>,
    /// The song's version at each of the last revisions, oldest first
    /// ([`Engine::unless_changed_since`](parts::project)).
    versions: Mutex<std::collections::VecDeque<(u64, sync::Version)>>,
    applied: tokio::sync::broadcast::Sender<changes::Applied>,
    /// Where the lighting outlet's universes are offered, and the thread
    /// that offers them.
    dmx: dmx_outlet::Target,
    lights: dmx_outlet::Source,
    /// The mix's own, to read without waiting for the mix.
    lighting: LightingSource,
    _forwarding: dmx_outlet::Forwarding,
    /// Each track's video outlet, as a display reads it.
    pictures: Pictures,
    /// The recorder's control side, and the MIDI arriving for it.
    recorder: Arc<recorder::Recorder>,
    /// The clock `midi_now_us` reads before any MIDI ports are open.
    midi_clock: midi_ports::Clock,
    /// The features the app's assembly registered ([`Engine::register`]):
    /// their actions run there, and are refused by name without them.
    parts: std::sync::RwLock<BTreeMap<engine_part::PartName, Arc<dyn engine_part::Part>>>,
    /// REAPER projects and old Studio's songs, read and written, when the
    /// app's assembly gave them ([`Engine::register_import`]).
    importing: std::sync::RwLock<Option<Arc<dyn project_import::Importing>>>,
}

/// Buffer Guard's control side: what it shares with the block and the
/// thread rendering ahead (stopped when the engine is dropped).
struct Guard {
    shared: Arc<guard::Shared>,
    counters: Arc<render_ahead_player::Counters>,
    _thread: render_ahead_player::AheadThread,
}

/// Build the engine and open its output, with no plug-in host: every hosted
/// effect is unavailable (its sound passes through).
pub fn start(config: Config) -> Result<Engine, DeviceError> {
    start_hosting(config, None)
}

/// [`start`], the app's built-in effects registered at once
/// ([`Engine::register_effects`]).
pub fn start_with_effects(config: Config, built_ins: effects::BuiltInsRef) -> Result<Engine, DeviceError> {
    start_shared(config, None, built_ins, None)
}

/// Build the engine and open its output, hosting plug-ins through `hosting`.
pub fn start_hosting(config: Config, hosting: Option<Hosting>) -> Result<Engine, DeviceError> {
    start_with(config, hosting, Arc::new(effect_making::NoBuiltIns))
}

/// Build the engine and open its output, hosting plug-ins through
/// `hosting`, making the app's built-in effects with `built_ins`.
pub fn start_with(config: Config, hosting: Option<Hosting>, built_ins: effects::BuiltInsRef) -> Result<Engine, DeviceError> {
    let engine = start_shared(config, hosting.map(Arc::new), built_ins, None)?;
    engine.watch_catalog();
    Ok(engine)
}

/// How many events (MIDI, timeline) one port carries a block: the graph's,
/// and the buffers a processor runs another on.
pub(crate) const EVENTS_PER_BLOCK: u32 = 64;

thread_local! {
    // layout:allow(static) whether this thread, a sound card's, asked to be real-time: a card opened again calls from another
    static PROMOTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`start_hosting`] with a host another engine shares (the mixdown's
/// copies of the song use the live engine's), and what it has heard of the
/// song's takes.
fn start_shared(
    config: Config,
    hosting: Option<Arc<Hosting>>,
    built_ins: effects::BuiltInsRef,
    tuner: Option<TunerRef>,
) -> Result<Engine, DeviceError> {
    start_output(config, hosting, built_ins, tuner, None)
}

struct Standby {
    project: ProjectRef,
    resident: Option<realtime_thread::resident::Budget>,
    monitor: monitor::Control,
    choice: Option<sound_card::Choice>,
    outgoing: live_tap::Outgoing,
    source: Arc<std::sync::atomic::AtomicU64>,
    number: u64,
}

fn start_output(
    config: Config,
    hosting: Option<Arc<Hosting>>,
    built_ins: effects::BuiltInsRef,
    tuner: Option<TunerRef>,
    standby: Option<Standby>,
) -> Result<Engine, DeviceError> {
    // The graph's blocks: the device's, or the guard's where longer.
    let format = Format {
        max_frames: config
            .buffer_guard
            .map_or(config.block_frames, |guard| guard.block.max(config.block_frames)),
        channels: if matches!(config.output, Output::Offline) {
            config.channels
        } else {
            2
        },
        events: EVENTS_PER_BLOCK,
    };
    let workers = config.workers.unwrap_or_else(graph_engine::workers_for_this_machine);
    let (mut graph, mut player) = graph_engine::graph_with_workers(format, config.capacity, workers);
    let sound_clock = (!matches!(config.output, Output::Offline)).then(|| player.watch_sound());
    let callback_clock = sound_clock.clone();
    let resident = sound_clock.as_ref().map(|_| {
        let budget = standby
            .as_ref()
            .and_then(|other| other.resident.clone())
            .unwrap_or_else(|| realtime_thread::resident::Budget::new(realtime_thread::resident::LIVE_BYTES));
        graph.keep_audio_resident(budget.clone());
        budget
    });
    graph.set_event_block_frames(
        config
            .buffer_guard
            .map_or(config.block_frames, |guard| guard.block.min(config.block_frames)),
    );
    let (transport, transport_processor) =
        transport_engine::transport(config.transport.unwrap_or(TransportState::new(config.rate, config.bpm)));
    let (master, master_processor) = StripFader::new(
        strip_fader::Settings {
            gain: 1.0,
            ..strip_fader::Settings::default()
        },
        config.rate,
    );
    let master = Fader::new(master);
    let elsewhere = Arc::<elsewhere::Elsewhere>::default();
    let meters = Meters::of(elsewhere.clone());
    // The click follows the project's tempo map (`Mix::follow`).
    let (metronome, metronome_processor) = metronome::metronome(config.rate);
    let nodes = wire(
        &mut graph,
        transport_processor,
        metronome_processor,
        master_processor,
        &meters,
        f64::from(config.rate.hz()),
    )
    .expect("the engine's own graph is a valid graph");
    let outlet = nodes[&Role::Outlet];
    // The recorder: its capture follows the transport's timeline; the
    // device's input reaches it on its tap. What's monitored is heard
    // through each track's input node (`Role::Input`), not the capture's
    // monitor, which is given nothing to play.
    let (show_recorder, mut show_tap) = recorder::show::show_recorder(config.rate.hz(), Arc::new(recorder::Disk));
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
    let input_peaks = input.clone();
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
    // Buffer Guard: the player of what's rendered ahead, and the thread
    // rendering it, over the graph's ahead pass.
    let guard = config.buffer_guard.map(|settings| {
        let shared = Arc::new(guard::Shared::default());
        let control = Arc::new(render_ahead_player::Control::default());
        let counters = Arc::new(render_ahead_player::Counters::default());
        let (ahead_player, rings) = render_ahead_player::Player::sized(
            control.clone(),
            counters.clone(),
            config.block_frames as usize,
            // A lane per live input fed from ahead: fewer than the graph's
            // processors, and the graph grows with a project, so room for
            // 4,096 at least (about 4 MB at 128 frames): the window never
            // grows on the device's thread.
            config.capacity.max(4_096),
            0,
            128,
        );
        let ahead = guard::EngineAhead {
            pass: player.ahead_pass(workers),
            shared: shared.clone(),
            transport: transport.clone(),
            transport_slot: nodes[&Role::Transport].slot(),
            guard: settings.block as usize,
            rate: config.rate,
            clock: 0,
            scratch: Vec::new(),
            taken: 0,
            holding: false,
        };
        let mut prefs = render_ahead_player::Prefs::at(config.rate.hz());
        let window = (u64::from(settings.window_ms) * u64::from(config.rate.hz()) / 1_000) as usize;
        prefs.depth = window.max(settings.block as usize);
        prefs.floor = prefs.floor.min(prefs.depth);
        prefs.chunk = settings.block as usize;
        let guard_period = std::time::Duration::from_secs_f64(f64::from(settings.block) / f64::from(config.rate.hz().max(1)));
        let thread = render_ahead_player::AheadThread::start(
            Box::new(ahead),
            rings,
            control,
            counters.clone(),
            prefs,
            config.rate.hz(),
            Box::new(move || {
                let _ = realtime_thread::promote_current(realtime_thread::Role::Ahead, guard_period, None);
            }),
        );
        if let Some(waker) = thread.thread() {
            let _ = shared.waker.set(waker);
        }
        let guarded = guard::Guarded::new(
            shared.clone(),
            ahead_player,
            nodes[&Role::Transport],
            matches!(config.output, Output::Offline),
        );
        (shared, counters, thread, guarded)
    });
    let (guard, mut guarded) = match guard {
        Some((shared, counters, thread, guarded)) => (
            Some(Guard {
                shared,
                counters,
                _thread: thread,
            }),
            Some(guarded),
        ),
        None => (None, None),
    };
    let recovery_project = standby.as_ref().map(|other| other.project.clone());
    let (monitor_pair, mut listening) = match &standby {
        Some(other) => (other.monitor.clone(), other.monitor.listening(config.rate.hz())),
        None => monitor::pair(config.rate.hz()),
    };
    let live_output = !matches!(config.output, Output::Offline);
    let (album, mut album_monitor) = render_engine::album::album(config.rate.hz());
    let (audition, mut browser_monitor) = render_engine::audition::pair(config.rate.hz());
    let (pad, mut pad_deck) = render_engine::pad::pad(config.rate.hz());
    let (mut outgoing_tap, outgoing, sound_source, number, choice) = match standby {
        Some(other) => (
            other.outgoing.replacement(),
            other.outgoing,
            other.source,
            other.number,
            other.choice,
        ),
        None => {
            let (tap, outgoing) = live_tap::outgoing(config.rate.hz() as usize * OUTGOING_SECONDS);
            (tap, outgoing, Arc::default(), 0, None)
        }
    };
    let source = sound_source.clone();
    let listeners = outgoing.clone();
    let mut next = None;
    let mut fade = 0;
    let transport_node = nodes[&Role::Transport];
    let (mouth, mut ears) = elsewhere::ears(config.block_frames);
    let wake = Arc::new(idle::Wake::default());
    let mut idle = idle::Idle::new(nodes[&Role::Transport], capture, wake.clone(), meters.clone());
    let mut gaps = dropouts::Dropouts::default();
    let keep_alive = Arc::<std::sync::atomic::AtomicU16>::default();
    let mut tone = parts::standby::Tone {
        output: keep_alive.clone(),
        turn: 0.0,
        rate: f64::from(config.rate.hz()),
    };
    let dropouts = gaps.count.clone();
    let driver = gaps.driver.clone();
    let ahead = guard.as_ref().map(|g| g.counters.clone());
    let callback = move |block: &Block, late_nanos: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
        if let Some(clock) = &callback_clock {
            clock.enter();
        }
        if promotes_itself && !PROMOTED.replace(true) {
            // Once a thread, on its first block: its own call. A card opened
            // again runs this on another one.
            let promoted = realtime_thread::promote_current(realtime_thread::Role::Audio, period, None);
            *said.lock().unwrap_or_else(PoisonError::into_inner) = promoted.granted.to_string();
        }
        tap.push(block.frames, input);
        device_input.write(block.frames, input);
        player.woke_late(late_nanos, block.budget_nanos());
        // MIDI that came in since the last block, handed to the tracks
        // whose input takes it, before the graph runs them; and every
        // message to the recorder, on its device frame, from its slot.
        let mut midi = false;
        midi_in.block_with(block.frames, block.rate.hz(), |slot, event| {
            midi = true;
            let _ = record_midi.push(
                block.start + u64::from(event.offset),
                u16::try_from(slot).unwrap_or(u16::MAX),
                event.bytes,
            );
        });
        // Never too long: the device's blocks are at most the graph's longest.
        let pumped = idle.pump(&mut player, block, input, midi, guarded.as_ref());
        match pumped {
            graph_engine::Pumped::Clock => {
                for channel in out.channels_mut() {
                    channel[..block.frames as usize].fill(0.);
                }
            }
            graph_engine::Pumped::Whole => {
                player.read_outlet::<Audio>(block, outlet, out);
                if let Some(guard) = guarded.as_mut() {
                    guard.follow(&player, block);
                }
            }
            graph_engine::Pumped::Nothing => match guarded.as_mut() {
                Some(guarded) => guarded.block(&mut player, block, outlet, out),
                None => {
                    let _ = player.process_into::<Audio>(block, outlet, out);
                }
            },
        }
        // Never play half of an unavailable stereo pair on a mono card.
        if format.channels == 2 && out.channels() == 1 {
            out.channel_mut(0)[..block.frames as usize].fill(0.);
        }
        if pumped != graph_engine::Pumped::Clock {
            player.mix_device_outputs(out, block.frames);
            idle.heard(&player, block, out);
        }
        ears.process(block, out);
        pad_deck.process(out, block.start, block.frames as usize);
        album_monitor.process(out, block.frames as usize);
        browser_monitor.process(out, block.frames as usize);
        // The finished sound, before this room's own level, dim and mono. No
        // one listening (a render never has anyone), this is one load.
        let timeline = player.output::<transport::Timeline>(transport_node, 0);
        // Check after processing. A callback returning after a long wait
        // must never play its stale block over the replacement device.
        if source.load(std::sync::atomic::Ordering::Acquire) == number {
            let mut sent = *block;
            if number != 0 || fade != 0 || next.is_some() {
                sent.start = next.unwrap_or_else(|| listeners.end_frame());
                next = Some(sent.start + u64::from(sent.frames));
            }
            if fade != 0 {
                let length = fade.min(block.frames as usize);
                for channel in out.channels_mut() {
                    for (index, sample) in channel[..length].iter_mut().enumerate() {
                        *sample *= 1.0 - (fade - index) as f32 / 128.0;
                    }
                }
                fade -= length;
            }
            outgoing_tap.push(&sent, out, timeline.into_iter().flat_map(|events| events.iter()), player.latency());
            show_tap.block(block.start, block.frames, input, out);
        } else {
            fade = 128;
            next = None;
            for channel in out.channels_mut() {
                channel[..block.frames as usize].fill(0.);
            }
        }
        if live_output {
            listening.process(out, block.frames as usize)
        }
        tone.block(out, block.frames as usize);
        if live_output {
            let short = ahead.as_ref().map_or(0, |c| c.underruns.load(std::sync::atomic::Ordering::Relaxed));
            let playing = guarded.as_ref().is_some_and(guard::Guarded::playing);
            let sounding = (0..out.channels()).any(|ch| {
                out.channel(ch)[..block.frames as usize]
                    .iter()
                    .any(|s| s.abs() > processor::sleep::SILENCE)
            });
            gaps.block(late_nanos > block.budget_nanos(), sounding, short, playing);
        }
        // What nodes sent to the MIDI ports this block, stamped to it.
        midi_in.after(block.frames, block.rate.hz());
        if let Some(clock) = &callback_clock {
            clock.finish();
        }
    };
    let device_config = audio_device::Config {
        rate: config.rate,
        block_frames: config.block_frames,
        channels: config.channels,
        inputs: config.inputs,
    };
    let mut device = match (config.output, config.loopback) {
        (Output::SoundCard, _) => Device::SoundCard(
            choice
                .or_else(|| config.sound_card.cloned())
                .map_or_else(SoundCard::new, SoundCard::choosing)
                .with_xruns(driver)
                .asks_first()
                .all_outputs(),
        ),
        (Output::Null, _) => Device::Null(
            config
                .on_audio_thread
                .map_or_else(NullDevice::new, NullDevice::starting_with)
                .with_tape(config.tape_frames),
        ),
        (Output::Offline, None) => Device::Offline(OfflineDevice::new()),
        (Output::Offline, Some(latency)) => Device::Offline(OfflineDevice::with_input(
            audio_device::fake::Microphone::loopback(latency.input_frames + latency.output_frames),
            latency,
        )),
    };
    match &mut device {
        Device::SoundCard(card) if config.waits_for_card => card.open_or_wait(device_config, Box::new(callback))?,
        Device::SoundCard(card) => card.open(device_config, Box::new(callback))?,
        Device::Offline(offline) => offline.open(device_config, Box::new(callback))?,
        Device::Null(null) => null.open(device_config, Box::new(callback))?,
    }
    // Rendering offline, blocks follow each other with no gap: a worker's
    // watch for the next job is kept short, so it parks while the job waits
    // on a sandboxed plug-in instead of holding the core that one needs.
    if matches!(config.output, Output::Offline) {
        graph.workers().set_watch(graph_engine::OFFLINE_WATCH);
    }
    // The workers real-time for the device's block, in its workgroup where
    // it has one; each takes it from its own thread and says what it got.
    if config
        .realtime_workers
        .unwrap_or(matches!(config.output, Output::SoundCard | Output::Null))
    {
        let workgroup = match config.output {
            Output::SoundCard => realtime_thread::Workgroup::of_default_output().map(Arc::new),
            Output::Null | Output::Offline => None,
        };
        graph
            .workers()
            .set_priority(Some(graph_engine::WorkerPriority { period, workgroup }));
        // Each answers from its own thread; the engine starts once they
        // have, so its first health reading says what they got.
        graph.workers().settled(std::time::Duration::from_secs(2));
    }

    // A long WAV file is read while it plays (`media::Window`); rendering
    // offline, the render waits for what isn't read yet, so it's the same
    // however fast it runs. (Offline used to decode every file whole: the
    // Coco mix's hundred 15-minute files came to 24 GB.)
    let store = media_store::FileStore::new(config.rate);
    let store = match config.output {
        Output::SoundCard | Output::Null => store.streaming(media_store::Streaming::at(config.rate)),
        Output::Offline => store.streaming(media_store::Streaming::offline(config.rate)),
    };
    let store = if let Some(budget) = resident.clone() {
        store.resident(budget)
    } else {
        store
    };
    let store = Arc::new(Traced(store));
    let streamed = store.clone();
    // Each file loaded is reported to the load going on, by name.
    let board = job_board::EngineJobs::new();
    let jobs: jobs::JobsRef = Arc::new(Traced(board.clone()));
    let feed = load_feed::Feed::telling(jobs.clone());
    let media: MediaStoreRef = Arc::new(load_feed::Reporting {
        inner: editing_engine::with_glue_files(
            store,
            audio_item_player::glue::render,
            |rate| Arc::new(media_store::FileStore::new(rate)),
            Some(jobs.clone()),
        ),
        feed: feed.clone(),
        folder: Mutex::new(PathBuf::from(".")),
    });
    // Rendering offline, lighting is evaluated inside its processors (the
    // same frames every render); playing, on the lighting tick's thread.
    let lighting = if matches!(config.output, Output::Offline) {
        LightingSource::offline()
    } else {
        LightingSource::default()
    };
    let lights = dmx_outlet::Source::default();
    let pictures = Pictures::default();
    let keep_pitch = audio_item_player::KeepPitch::default();
    let tuner = tuner.unwrap_or_else(|| {
        let made = if config.keep_beside_media {
            vocal_tuning_engine::TakeTuner::with_jobs
        } else {
            vocal_tuning_engine::TakeTuner::writing_nothing
        };
        Arc::new(Traced(made(media.clone(), jobs.clone())))
    });
    let hearing_now = Arc::new(Mutex::new(setlist::Hearing::Stems));
    let compared_now = Arc::new(Mutex::new(reference_compare::Compared::default()));
    let rendering = if matches!(config.output, Output::Offline) {
        effect_making::Rendering::Offline
    } else {
        effect_making::Rendering::Live
    };
    let lighting_read = lighting.clone();
    let mix = Arc::new(Mutex::new(Mix {
        recorder: recorder.clone(),
        resident: resident.clone(),
        transport_clock: transport.clone(),
        opening_at: None,
        opening: 0,
        remaining: Default::default(),
        preparing: None,
        discovered: false,
        graph,
        claimed: Default::default(),
        claims: Default::default(),
        claimed_by: Default::default(),
        looping: None,
        live: Live {
            control: midi_in_control,
            ports: None,
            taps: BTreeMap::new(),
            recording: false,
            outs: BTreeMap::new(),
            patches: Vec::new(),
            held: BTreeMap::new(),
        },
        lead: Lead::default(),
        kinds: parts::media::kinds_keeping(&media, config.rate, &lighting, None, &keep_pitch, &tuner).into(),
        tuner: tuner.clone(),
        keep_pitch,
        nudged: false,
        stems: Vec::new(),
        monitor: audio_device::ReferenceMonitor::default(),
        chasing: false,
        lighting,
        safety_told: show_cook::tick::SafetyTotals::default(),
        lights: lights.clone(),
        pictures: pictures.clone(),
        applied: project_graph::fixed(),
        nodes,
        master,
        following: false,
        hearing: setlist::Hearing::Stems,
        hearing_now: hearing_now.clone(),
        compared: reference_compare::Compared::default(),
        mastering: parts::mastering::Mastered::default(),
        compared_now: compared_now.clone(),
        heard_beside: config.heard_beside,
        heard: None,
        chart_piano: None,
        clips: clip_launch::Launcher::default(),
        alone: Vec::new(),
        held: BTreeMap::new(),
        checked: std::collections::HashMap::new(),
        anticipated: None,
        previous: None,
        ready: BTreeMap::new(),
        parked_lights: BTreeMap::new(),
        coming: None,
        open_song: None,
        swapped: std::collections::BTreeSet::new(),
        switching: false,
        letting_go: Vec::new(),
        levels_wait: false,
        tried_again: Default::default(),
        leaving: Vec::new(),
        released: Vec::new(),
        lit_from: None,
        lit_next: None,
        effect_library: None,
        effects_changed: 0,
        cooked_ahead: None,
        lit_at: 0,
        song_folder: None,
        kept_analysis: song_analysis::KeptAnalysis::default(),
        metronome,
        faders: BTreeMap::new(),
        pre_faders: BTreeMap::new(),
        trims: BTreeMap::new(),
        phases: BTreeMap::new(),
        sends: BTreeMap::new(),
        meters: meters.clone(),
        players: BTreeMap::new(),
        rate: config.rate,
        effects: BTreeMap::new(),
        chords: None,
        unheard: std::collections::BTreeSet::new(),
        strikes: Default::default(),
        quiet: std::collections::BTreeSet::new(),
        parked_effects: BTreeMap::new(),
        hands: automate::Hands::new(),
        carried: BTreeMap::new(),
        hosting,
        built_ins: if matches!(config.output, Output::Offline) {
            built_ins.offline().unwrap_or(built_ins)
        } else {
            built_ins
        },
        max_frames: format.max_frames,
        channels: format.channels,
        rendering,
        uncommitted: false,
        guard: guard.as_ref().map(|guard| guard.shared.clone()),
        editions: Default::default(),
        ahead: std::collections::BTreeSet::new(),
        fault: None,
        rig_unmade: None,
        input,
        monitoring: parts::mix::monitor::Monitoring::new(config.loopback.is_some(), config.inputs > 0),
        inputs: BTreeMap::new(),
        taps: BTreeMap::new(),
        made_effects: 0,
        loading: feed.clone(),
        elsewhere: false,
    }));
    // A peer no other engine has: two engines can share one session.
    let session = SessionHistory::new(session_history::fresh_peer());
    // First of the followers: a load's counts, once the project is read,
    // before the mix makes anything from it.
    {
        let feed = feed.clone();
        session.on_change(move |project| feed.plan(project));
    }
    // Then whoever waits for the song: its windows, before the mix makes
    // anything from it.
    let in_place = parts::in_place::InPlace::default();
    {
        let in_place = in_place.clone();
        session.on_change(move |_| in_place.is_now());
    }
    // A panic goes out at once: before the mix makes the show again. A
    // fixture under test obeys it and strobes off too (held above the show,
    // it skips the show's clamp).
    {
        let lights = lights.clone();
        session.on_change(move |project| lights.set_safety(project.safety.panic, project.safety.strobe.enabled));
    }
    let edits = wake.clone();
    let following = mix.clone();
    // Parking saves live play's cores, a second after a track goes quiet.
    // Rendering offline, every effect runs, as REAPER renders: a render
    // taps tracks nobody hears (a stem with no master send, a sidechain's
    // source), and one second of wall clock is no moment of a render's.
    let parks = !matches!(config.output, Output::Offline);
    let there = elsewhere.clone();
    session.on_change(move |project| {
        // The mix is another machine's to make.
        if there.is_on() {
            return;
        }
        // Waiting for the mix's lock (another thread making it): timed apart.
        let mut mix = tracing::info_span!("mix.lock").in_scope(|| following.lock().unwrap_or_else(PoisonError::into_inner));
        mix.follow_document(project);
        edits.edited(!mix.inputs.is_empty());
        // Effects newly unheard: parked once they've stayed so a while
        // (the fader's fade and their tails done).
        if parks && mix.unheard.iter().any(|effect| !mix.quiet.contains(effect)) {
            let waited = mix.unheard.clone();
            drop(mix);
            let later = std::sync::Arc::downgrade(&following);
            let spawned = std::thread::Builder::new().name("quiet effects".into()).spawn(move || {
                std::thread::sleep(quiet::QUIET_AFTER);
                if let Some(mix) = later.upgrade() {
                    mix.lock().unwrap_or_else(PoisonError::into_inner).quiet_after(&waited);
                }
            });
            if let Err(why) = spawned {
                tracing::warn!(%why, "no thread to park the effects nobody hears: they run on");
            }
        }
    });
    // The song's tempo is the transport's; its own click silences the metronome.
    let song_transport = Arc::new(song_transport::SongTransport::new(transport.clone()));
    let follows = song_transport.clone();
    session.on_change(move |project| follows.follow(project));

    let clock: ClockRef = Arc::new(Traced(system_clock::SystemClock::new()));
    let dmx = dmx_outlet::Target::default();
    if config.dmx == DmxOutput::Sender {
        let sender: DmxOutRef = Arc::new(Traced(dmx_artnet::service::ArtnetOut::new(
            "Studio",
            dmx_artnet::BindAddrs::default(),
        )));
        dmx.set(Some(sender));
    }
    #[expect(clippy::cast_precision_loss, reason = "a DMX rate is at most 44")]
    let forwarding = dmx_outlet::Forwarding::start(lights.clone(), dmx.clone(), clock.clone(), show_player::DEFAULT_RATE_HZ as f32);
    // Alone until it shares or connects (or the app attaches a carrier);
    // the network to do either is the app's (`set_session_network`).
    // Its frames are tagged with the song open now: a window still on the
    // last one never merges it into this one (and the other way round),
    // whether either was saved. An edit made as the song is switched goes
    // in the song it was made in; a session joined from elsewhere is
    // followed to the song they open, once what's recorded into this one is
    // in it.
    let recording_step: Arc<Mutex<()>> = Arc::default();
    let writing: Arc<parts::writing::Writing> = Arc::new(parts::writing::Writing::of(elsewhere.clone()));
    let told = parts::leaving::Told::default();
    let leaving = Arc::new(parts::leaving::Leaving::telling(told.clone()));
    let session_host = {
        let late = parts::leaving::CameLate {
            session: session.clone(),
            told,
            said_of: Mutex::default(),
        };
        let (tagged, taking, following) = (session.clone(), session.clone(), session.clone());
        let (step, recorder) = (recording_step.clone(), recorder.clone());
        let (writing, mix, transport) = (writing.clone(), Arc::clone(&mix), transport.clone());
        let project: ProjectRef = Arc::new(session.clone());
        let letting_go = Arc::clone(&leaving);
        session_host::Host::new(Arc::new(Traced(session.clone())), session_history::fresh_peer(), None, 0.0)
            .with_document(move || tagged.which().1)
            .with_documents(
                move |document, updates| {
                    let taken = taking.receive_of(document, updates);
                    if taken.is_err() {
                        late.wasnt_taken(document);
                    }
                    taken
                },
                move |document, is_lost| {
                    let _step = match step.try_lock() {
                        Ok(step) => step,
                        Err(TryLockError::Poisoned(step)) => step.into_inner(),
                        Err(TryLockError::WouldBlock) => return false,
                    };
                    if recorder.state().recording() {
                        return false;
                    }
                    let goes = following.which().1 != Some(document);
                    // What's in the hand here is this song's.
                    if goes {
                        writing.end_rides(&project, &mix, parts::transport::playhead_of(&transport));
                    }
                    if goes && is_lost && !letting_go.lets_go(&following) {
                        return false;
                    }
                    following.follow(document)
                },
            )
            .with_home(Arc::new(parts::leaving::SongOpen(session.clone())), {
                let session = session.clone();
                move || session.seen_afresh()
            })
    };
    let media_folder = Arc::new(Mutex::new(String::from(".")));
    let mixdown = Arc::new(mixdown::EngineMixdown {
        device_busy: {
            let (transport, recorder, wake) = (transport.clone(), Arc::downgrade(&recorder), wake.clone());
            Arc::new(move || {
                live_output
                    && (wake.monitoring.load(std::sync::atomic::Ordering::Relaxed)
                        || transport.state().playing
                        || recorder.upgrade().is_some_and(|r| r.state().recording()))
            })
        },
        alerts: Arc::default(),
        mix: Arc::clone(&mix),
        slept: Arc::default(),
        project: Arc::new(Traced(session.clone())),
        session: session.clone(),
        media_folder: media_folder.clone(),
        config,
        live: true,
    });
    let free_pages = parts::free_pages::FreePages::new(
        {
            let (busy, transport) = (mixdown.device_busy.clone(), transport.clone());
            // Asked to play is as good as playing.
            move || !transport.sent().playing && !transport.state().playing && !busy()
        },
        {
            let feed = feed.clone();
            move || feed.loading()
        },
    );
    let history: history::HistoryStoreRef = Arc::new(Traced(session.clone()));
    let files: project_file::ProjectFilesRef = Arc::new(Traced(session.clone()));
    let live_taps = Arc::new(taps::EngineTaps {
        wake: wake.clone(),
        mix: Arc::clone(&mix),
        project: Arc::new(Traced(session.clone())),
        rate: config.rate.hz(),
    });
    let peaks = Arc::new(Traced(peak_store::PeakFiles::new(media.clone()).with_jobs(jobs.clone())));
    let preparation = editing_engine::Preparation::new(media.clone(), config.rate.hz(), media_folder.clone());
    let sources = preparation.clone();
    let direct = Arc::new(editing_engine::Direct {
        project: Arc::new(Traced(session.clone())),
        media: media.clone(),
        rate: config.rate,
        gains: strip_fader::strips::direct_gains,
        curves: strip_fader::strips::item_envelopes,
        play: audio_item_player::glue::ranges,
    });
    let levels = Arc::new(
        render_engine::levels::Levels::new(
            mixdown.clone(),
            jobs.clone(),
            Arc::new(move |media, resume| sources.fingerprint(media, resume)),
        )
        .with_song({
            let source = direct.clone();
            let folder = media_folder.clone();
            Arc::new(move || source.snapshot(&folder))
        })
        .with_direct(Arc::new(move |track, after, end, feed| direct.stream(track, after, end, feed))),
    );
    let peak_builder = Arc::new(peaks::Builder::start(
        peaks.clone(),
        jobs.clone(),
        config.keep_beside_media,
        preparation,
        Arc::downgrade(&levels),
        {
            let (transport, recorder, board) = (transport.clone(), Arc::downgrade(&recorder), board.clone());
            move || board.is_paused() || transport.state().playing || recorder.upgrade().is_some_and(|r| r.state().recording())
        },
    ));
    let peaks: media::PeakStoreRef = peaks;
    let streaming: media_streaming::StreamingRef =
        Arc::new(Traced(streaming_store::StreamingStore::new(".", media.clone(), peaks.clone())));
    {
        let (builder, there) = (peak_builder.clone(), elsewhere.clone());
        session.on_change(move |project| {
            if !there.is_on() {
                builder.want(project);
            }
        });
    }
    // The session it starts in (empty) needs no on-open steps: an action
    // run on it later doesn't take them for a new song.
    let opens_at_start = session.opens();
    // Every play, stop and seek told (`transport.moved`).
    let heard: TransportRef = Arc::new(Traced(elsewhere::Transport {
        here: parts::transport::Heard {
            inner: transport,
            session: session.clone(),
            mix: Arc::clone(&mix),
        },
        elsewhere: elsewhere.clone(),
    }));
    let peaks: media::PeakStoreRef = Arc::new(Traced(elsewhere::Peaks {
        here: peaks,
        elsewhere: elsewhere.clone(),
    }));
    let project: ProjectRef = Arc::new(Traced(session.clone()));
    let link = Arc::new(Mutex::new(LinkHost::default()));
    let listening = render_engine::RenderEngine::new(mixdown.clone())
        .with_jobs(jobs.clone())
        .with_live_taps(live_taps.clone());
    let engine = Engine {
        #[cfg(target_os = "linux")]
        _code: (number == 0 && matches!(config.output, Output::SoundCard))
            .then(realtime_thread::resident::Code::current)
            .flatten(),
        hearing_now,
        compared_now,
        effect_watch: Mutex::new(None),
        rendering,
        clock,
        transport: heard,
        project,
        session,
        editor: Arc::new(Traced(editing_engine::EditingEngine::new(media.clone()).with_jobs(jobs.clone()))),
        trials: listening.trials(),
        listening: Arc::new(Traced(listening)),
        wake,
        live_taps,
        outgoing,
        history,
        files,
        album: album.with_jobs(jobs.clone()),
        audition,
        pads: parts::setlists::pads::Pads::new(pad, media.clone()),
        monitor_pair,
        bounces: render_engine::bounce::Bounces::new(jobs.clone()),
        jobs,
        readings: Mutex::new((0, engine_readings::Health::default())),
        dropouts,
        sound_clock,
        resident,
        sound_source,
        sound_watch: Mutex::default(),
        effect_load: Mutex::default(),
        mixdown,
        song_listening: Mutex::default(),
        media_folder,
        media_finding: Mutex::default(),
        show_recording: parts::show_recording::ShowRecordingHere::over(show_recorder),
        standby: parts::standby::StandbyHere::over(keep_alive),
        show_log: Mutex::default(),
        calls: Mutex::default(),
        clips: Mutex::default(),
        show_mode: parts::show_mode::ShowModeHere::over(board),
        imported_from: Mutex::default(),
        not_imported: Mutex::default(),
        brought: Mutex::default(),
        leaving,
        media,
        loading: feed,
        free_pages,
        streamed,
        video: std::sync::RwLock::new(None),
        no_video: Arc::new(video::FramePool::new(1, 1, 1)),
        peaks,
        peak_builder,
        levels,
        streaming,
        config,
        workers,
        audio_priority,
        guard,
        mix,
        writing,
        meters,
        device: warmed(device),
        setlists: warmed(None),
        accounts: Mutex::new(None),
        rooms: Mutex::new(None),
        session_service: Arc::new(Traced(session_host.clone())),
        session_host,
        windows: Mutex::default(),
        timelines: Mutex::default(),
        presets: Mutex::new(Arc::new(Traced(preset_library::PresetFiles::in_memory()))),
        plugin_roots: Mutex::default(),
        settings: Mutex::new(Arc::new(Traced(device_settings_file::SettingsFile::in_memory(actions::is_action)))),
        macro_folder: Mutex::default(),
        play_started: Arc::new(Mutex::new(None)),
        playback_end: Mutex::default(),
        roll_refused: Default::default(),
        roll_waits: Default::default(),
        rolls_in_at: Default::default(),
        entry_refused: Mutex::default(),
        rolled: Mutex::default(),
        patches_ahead: Mutex::default(),
        levels_wait: Default::default(),
        song_transport,
        absent_output: Mutex::new(None),
        device_lost_at: Mutex::new(None),
        input_allowed: Arc::default(),
        input_peaks,
        looked_awake: Mutex::default(),
        preroll: Arc::default(),
        switch_to: Arc::new(Mutex::new(None)),
        land_on: Arc::new(Mutex::new(None)),
        recording_by: Mutex::new(None),
        handed: Mutex::new(None),
        recording_in: Mutex::new(None),
        recording_step,
        elsewhere,
        mouth: Mutex::new(mouth),
        midi: Mutex::new(MidiHost::default()),
        surfaces: Mutex::new(Hosted::new()),
        surfaces_since: std::time::Instant::now(),
        link,
        changes: Mutex::new(changes::ChangeLog::default()),
        versions: Mutex::default(),
        applied: tokio::sync::broadcast::Sender::new(1024),
        dmx,
        lights,
        lighting: lighting_read,
        _forwarding: forwarding,
        pictures,
        recorder,
        paired: Mutex::new(None),
        looking_outside: Arc::default(),
        drums_moved: Mutex::new(None),
        fixture_tests: Mutex::default(),
        frozen: Mutex::new(None),
        press_reads: std::sync::Arc::default(),
        played_when_looked: std::sync::atomic::AtomicBool::new(false),
        venue_steps: Mutex::default(),
        songs_seen: warmed(opens_at_start),
        followed_open: std::sync::atomic::AtomicU64::new(opens_at_start),
        in_place,
        looks: Mutex::new(parts::review::Looks::new()),
        midi_clock: midi_ports::Clock::monotonic(),
        parts: std::sync::RwLock::new(BTreeMap::new()),
        importing: std::sync::RwLock::new(None),
        media_followed: Arc::default(),
        tuner,
        takes_followed: Arc::default(),
    };
    // Media loaded in the background reaches the players as it arrives.
    engine.follow_media_as_it_loads(recovery_project.as_ref().unwrap_or(&engine.project));
    Ok(engine)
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

impl Engine {
    /// Hold the same album the monitor hears while delivery runs off-thread.
    pub fn prepared_album(&self) -> Option<std::sync::Arc<render_engine::album::Prepared>> {
        self.album.prepared()
    }

    /// Run any request, from any front end: an action of any contract,
    /// by name, and who it's by. What this engine holds runs; a read
    /// answers with what it read; anything else is refused as not served
    /// here, by name. Undo is the document's single history today, so the
    /// request's author isn't used yet (`actions::Request`).
    pub fn run(&self, request: actions::Request) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        if let Some(answered) = self.not_here(&request.action) {
            return answered;
        }
        // A track's MIDI device by its number: its port kept beside it.
        let action = self.name_ports(request.action);
        // A track armed by hand wants an input: the system may ask now.
        if matches!(action, Action::Mixer(mixer::MixerAction::SetRecordArm { armed: true, .. })) {
            self.ask_for_input();
        }
        // A document step is numbered for whoever follows the document.
        let steps = action.is_document_edit() || matches!(action, Action::History(_) | Action::Revert(_));
        let asked = Asked { by: request.by };
        if let Some(why) = self.locked(&action) {
            self.log_action(&action.name().to_string(), request.by, Some(&why), false);
            return Err(why);
        }
        self.wait_its_turn(&action)?;
        // A step someone opened and left: closed before this could join it
        // (more than document actions record: an edit, an import, a take).
        history::HistoryStore::close_abandoned(&*self.history, history::When(now_seconds()));
        // A paired session's rig edit, or the undo of one: the venue's.
        if let Some(ran) = self.run_venue_rig(&action) {
            if ran.is_ok() {
                self.record(request.by, vec![action.name().to_string()], None);
            }
            return ran;
        }
        if !matches!(action, Action::Playback(_) | Action::PlaybackRead(_)) {
            self.press_reads_stale();
        }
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
            | Action::Comments(_)
            | Action::ScriptState(_)
            | Action::ClipGrid(_)
            | Action::MixVariants(_)
            | Action::CompHolds(_)
            | Action::SongKey(_)
            | Action::SongChart(_)
            | Action::LightSafety(_)
            | Action::LightingDeclared(_)
            | Action::SeekPreroll(_)
            | Action::MidiChase(_)
            | Action::SongTracks(_)
            | Action::Palette(_)
            | Action::Desk(_)
            | Action::VocalLeveling(_)
            | Action::AutomationItems(_)
            | Action::LiveTracks(_)
            | Action::NoteMap(_)
            | Action::History(_)
            | Action::Revert(_)
            | Action::AudioItem(_)
            | Action::Tuning(_)
            | Action::Tuner(_)
            | Action::TuningRead(_)
            | Action::MidiItem(_)
            | Action::Chart(_)
            | Action::VideoItem(_)
            | Action::LightingItem(_)
            | Action::Read(
                ReadAction::GetProject
                | ReadAction::GetTracks
                | ReadAction::GetItems { .. }
                | ReadAction::GetScore { .. }
                | ReadAction::ListSteps { .. }
                | ReadAction::GetTransport
                | ReadAction::ListActions,
            )
            | Action::MixRead(_)
            | Action::ProjectHistory(_)
            | Action::ProjectHistoryRead(_)
            | Action::CompAnalysis(_)
            | Action::Edit(_)
            | Action::EffectSettings(_)
            | Action::EditRead(_)
            | Action::Arrange(_)
            | Action::ArrangeRead(_)
            | Action::Watch(_)
            | Action::Preview(_) => self.run_project(&action, asked),
            Action::Transport(_) | Action::TransportLink(_) | Action::Read(ReadAction::GetFollowing) => self.run_transport(&action, asked),
            Action::AutomationWriting(_) => self.run_writing(&action, asked),
            Action::Reference(_) => self.run_reference(&action, asked),
            Action::Mastering(_) => self.run_mastering(&action, asked),
            Action::GainStaging(_) => self.run_gain_staging(&action, asked),
            Action::MixCheck(query) => self.run_mix_check(query),
            Action::Review(_) | Action::ReviewRead(_) => self.run_review(&action, asked),
            Action::EffectsRead(_) | Action::PluginHost(_) | Action::PluginQuery(_) | Action::Presets(_) => {
                self.run_hosting(&action, asked)
            }
            Action::Recorder(_) => self.run_recording(&action, asked),
            Action::VideoCapture(_) if self.video().is_none() => Err(engine_part::not_in_this_app(&action, video_making::VIDEO)),
            Action::VideoCapture(_) => self.run_video(&action, asked),
            Action::Jobs(_) | Action::Analysis(_) | Action::Listen(_) => self.run_render(&action, asked),
            Action::Streaming(_) => self.run_media(&action, asked),
            Action::MediaFinding(_) => self.run_media_finding(&action),
            Action::ShowLog(_) | Action::Read(ReadAction::GetShowLog { .. } | ReadAction::GetShowReport) => self.run_show_log(&action),
            Action::ShowRecording(_) | Action::Read(ReadAction::GetShowRecording) => self.run_show_recording(&action, request.by),
            Action::Standby(_) | Action::Read(ReadAction::GetStandby) => self.run_standby(&action),
            Action::Call(_) | Action::Read(ReadAction::GetCall) => self.run_call(&action, request.by),
            Action::ClipLaunch(_) | Action::Read(ReadAction::GetClips) => self.run_clips(&action, request.by),
            Action::PlayerClick(_) | Action::Read(ReadAction::GetPlayersClicks) => self.run_player_click(&action, request.by),
            Action::Package(_) | Action::Read(ReadAction::GetNeeds) => self.run_packaging(&action),
            Action::ShowMode(_) | Action::Read(ReadAction::GetShowMode) => self.run_show_mode(&action),
            Action::Read(ReadAction::GetPerformance { .. } | ReadAction::GetAudioHealth) => self.run_health(&action, asked),
            Action::MidiAudition(heard) => self.audition(heard).map(|()| None).map_err(actions::Refusal::MidiAudition),
            Action::MidiDevice(_) | Action::ControlSurface(_) => self.run_midi(&action, asked),
            Action::KeyBindings(_)
            | Action::Macros(_)
            | Action::TransportPreferences(_)
            | Action::RenderAhead(_)
            | Action::AudioOutput(_) => self.run_devices(&action, asked),
            Action::Hand(_)
            | Action::EffectLibrary(_)
            | Action::DmxOutput(_)
            | Action::DmxOutputRead(_)
            | Action::LightsRead(_)
            | Action::Playback(_)
            | Action::PlaybackRead(_)
            | Action::LightingItemRead(_)
            | Action::PatchImport(_)
            | Action::ShowImport(_)
            | Action::DeskConvert(_) => self.run_lighting(&action, asked),
            Action::Read(ReadAction::GetChart | ReadAction::GetChartAt { .. }) => self.run_part(engine_part::CHART, &action),
            Action::Setlist(_)
            | Action::Library(_)
            | Action::SetlistLighting(_)
            | Action::SetPlayback(_)
            | Action::Perform(_)
            | Action::Account(_)
            | Action::Room(_)
            | Action::Read(
                ReadAction::GetSetlists
                | ReadAction::GetEventReport { .. }
                | ReadAction::GetSetlistChanges { .. }
                | ReadAction::GetSetlist { .. }
                | ReadAction::GetLibrary { .. }
                | ReadAction::GetSetlistProblems
                | ReadAction::GetSetPerformance
                | ReadAction::GetSetPrepared
                | ReadAction::GetFollowedSong
                | ReadAction::GetAccount
                | ReadAction::GetRooms,
            ) => self.run_setlists(&action, asked),
            Action::Session(_)
            | Action::Sync(_)
            | Action::Connection(_)
            | Action::Read(ReadAction::GetSession | ReadAction::GetLoad | ReadAction::GetRigs | ReadAction::ResolveSpan { .. })
            | Action::Timeline(_)
            | Action::Command(_)
            | Action::MidiSelection(_)
            | Action::Workspace(_)
            | Action::Dock(_)
            | Action::Windows(_)
            | Action::Arrangement(_)
            | Action::AudioEditor(_)
            | Action::AudioEditorView(_)
            | Action::MidiEditor(_)
            | Action::ChartView(_)
            | Action::StageCamera(_)
            | Action::MixerView(_)
            | Action::ProjectFile(_)
            | Action::ProjectFileRead(_) => self.run_session(&action, asked),
            Action::ProjectExport(_) => self.run_import_export(&action, asked),
            // Signal's window's own (its live rig, set and cue sheet): served by that window alone.
            Action::SignalLive(_) => Err(actions::Refusal::Action(actions::ActionError::NotServed {
                name: action.name().to_string(),
            })),
        };
        if action.effect() != actions::Effect::Reads {
            self.log_action(&action.name().to_string(), request.by, ran.as_ref().err(), steps);
        }
        if steps && ran.is_ok() {
            self.record(request.by, vec![action.name().to_string()], None);
            self.venue_steps.lock().unwrap_or_else(PoisonError::into_inner).project(&action);
        }
        // A song switched to by whatever ran (a setlist's perform, a file
        // opened): its on-open steps, once. Not while a load goes on: the
        // thread opening the song does them at its end, and this may be a
        // window's (a read of the desk's state did them in its frame).
        if !self.loading.loading() {
            self.song_opened_if_new();
        }
        ran
    }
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
                "since": entry.since().to_string(),
                "deprecated": entry.deprecated().map(|going| serde_json::json!({ "use": going.replaced_by, "removed_in": going.removed_in })),
            })
        })
        .collect();
    serde_json::Value::Array(entries)
}

/// Seconds since 1970, for the history's steps and the song's files.
fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

// `tests/studio_parts` is also an outside user of this crate (the examples include it), and names it so.
#[cfg(test)]
extern crate self as studio_engine;

#[cfg(test)]
mod tests;

/// Work without intermediate cancellation points. Retire it on every exit.
struct Activity(jobs::JobsRef, jobs::JobId);
impl Activity {
    fn start(board: &jobs::JobsRef, label: &str) -> Self {
        use jobs::Jobs as _;
        Self(board.clone(), board.start(label.into(), 0, false))
    }

    fn at(&self, done: usize, total: usize) {
        use jobs::Jobs as _;
        // One nobody lists any more has nobody to tell.
        let _ = self.0.progress(self.1, done as u64, total as u64);
    }
}
impl Drop for Activity {
    fn drop(&mut self) {
        use jobs::Jobs as _;
        self.0.finish(self.1);
    }
}
