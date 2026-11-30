//! Builds the engine. The one crate that names implementations: it makes
//! each one, hands it what it needs, wraps every service in `Traced`, and
//! adds every processor to the graph, which times each on its own. No
//! rules live here: every decision is a contract's, so an implementation
//! edit recompiles this crate and the apps.
//!
//! The graph, rebuilt on the control side whenever the project's tracks
//! change (items only change what each player is told to play):
//!
//! ```text
//! transport ──timeline──▶ metronome ──────────────────────────────────────────────▶ outlet ──▶ the device
//!           ──timeline──▶ audio items (drums) ──▶ track fader ──────────▶ master fader ──▶ outlet
//!           ──timeline──▶ audio items (kick, in drums) ──▶ track fader ──▶ drums' fader
//! ```
//!
//! Folders sum: a track's fader goes into its folder's, or at the top into
//! the master's, while its parent send is on (`mixer`'s rule, and the old
//! engine's `share`). A track whose parent send is off, or that only feeds
//! a soloed bus (`Pass::Feed`), goes nowhere yet: sends aren't played.
//!
//! One player per track per kind of item, from the kinds registered in
//! [`kinds`]. What a player is told to play is what sounds: each item
//! through its takes and its track's lanes (`comping`), cut by its kind's
//! rule (`audio_item::comp::pieces`). Every action, from every front end,
//! comes through [`Engine::run`] as one `actions::Request`: any contract's
//! action by its stable name, refused by name when it's unknown, its
//! refusal naming its contract. ([`Engine::execute`] and [`EngineAction`]
//! are the same for the actions this engine runs, for code that already
//! holds one.)

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use architect::{Traced, rt::BlockStats};
use audio::{Audio, AudioBuffer};
use audio_device::{AudioDevice, DeviceError, Status};
use audio_item::{AudioItemAction, AudioItemError};
use audio_item_document::AudioItemDocument;
use audio_item_player::AudioItems;
use graph_engine::{GraphController, GraphError, NodeId};
use item::{ItemKinds, ItemPlayer};
use media::{MediaStore, MediaStoreRef};
use metronome::Metronome;
use offline_device::OfflineDevice;
use processor::Format;
use project::{Project, ProjectAction, ProjectError, ProjectRef, ProjectRefusal, ProjectState, lanes::Owner};
use rpp_to_project::NotCarried;
use schemars::JsonSchema;
use session_history::{Opened, SessionError, SessionHistory};
use serde::{Deserialize, Serialize};
use sound_card::SoundCard;
use time::{Block, ClockRef, SampleRate};
use track::TrackId;
use track_fader::{TrackFader, TrackFaderController};
use transport::{Transport, TransportAction, TransportError, TransportRef, TransportState};

/// Where the engine's sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The computer's default sound card, playing as time passes.
    SoundCard,
    /// Nowhere until asked: [`Engine::render_wav`] renders as fast as it can.
    Offline,
}

/// How to build the engine.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub output: Output,
    pub rate: SampleRate,
    /// The longest block: the device's buffer, and what the graph is sized for.
    pub block_frames: u32,
    pub channels: u16,
    pub bpm: f64,
    /// The most processors the graph holds: two per track, and a few.
    pub capacity: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            output: Output::SoundCard,
            rate: SampleRate::constant(48_000),
            block_frames: 256,
            channels: 2,
            bpm: 120.0,
            capacity: 512,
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
}

/// The JSON Schema of every action: the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EngineAction)
}

/// Every kind of item the engine plays, each with its parts. A kind with a
/// document part and no player fails the assembly's test.
pub fn kinds(media: &MediaStoreRef, rate: SampleRate) -> ItemKinds {
    ItemKinds::default().with_document(AudioItemDocument).with_player(AudioItems {
        media: media.clone(),
        rate,
    })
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
    pub config: Config,
    mix: Arc<Mutex<Mix>>,
    device: Mutex<Device>,
}

enum Device {
    SoundCard(SoundCard),
    Offline(OfflineDevice),
}

impl Device {
    fn as_device(&self) -> &dyn AudioDevice {
        match self {
            Device::SoundCard(card) => card,
            Device::Offline(offline) => offline,
        }
    }
}

/// The graph, and the processors each track has in it.
struct Mix {
    graph: GraphController,
    kinds: ItemKinds,
    transport: NodeId,
    /// The master's fader, into the outlet.
    master: (NodeId, TrackFaderController),
    tracks: BTreeMap<TrackId, Strip>,
    /// Changes made but not yet handed to the real-time side.
    uncommitted: bool,
}

/// One track's processors: a player per kind, and its fader.
struct Strip {
    players: Vec<(NodeId, &'static str, Box<dyn ItemPlayer>)>,
    fader: (NodeId, TrackFaderController),
    /// Where its fader goes now: its folder's fader or the master's.
    share: Option<NodeId>,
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
}

/// Build the engine and open its output.
pub fn start(config: Config) -> Result<Engine, DeviceError> {
    let format = Format {
        max_frames: config.block_frames,
        channels: config.channels,
        events: 64,
    };
    let (mut graph, mut player) = graph_engine::graph(format, config.capacity);
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(config.rate, config.bpm));
    let (master, master_processor) = TrackFader::pair(mixer::Mix::UNITY);
    let (transport_node, outlet, master_node) = wire(&mut graph, transport_processor, Metronome::new(config.rate), master_processor)
        .expect("the engine's own graph is a valid graph");

    let callback = move |block: &Block, late_nanos: u64, out: &mut AudioBuffer| {
        player.woke_late(late_nanos, block.budget_nanos());
        // Never too long: the device's blocks are at most the graph's longest.
        let _ = player.process_into::<Audio>(block, outlet, out);
    };
    let device_config = audio_device::Config {
        rate: config.rate,
        block_frames: config.block_frames,
        channels: config.channels,
    };
    let mut device = match config.output {
        Output::SoundCard => Device::SoundCard(SoundCard::new()),
        Output::Offline => Device::Offline(OfflineDevice::new()),
    };
    match &mut device {
        Device::SoundCard(card) => card.open(device_config, Box::new(callback))?,
        Device::Offline(offline) => offline.open(device_config, Box::new(callback))?,
    }

    let media: MediaStoreRef = Arc::new(Traced(media_store::FileStore::new(config.rate)));
    let mix = Arc::new(Mutex::new(Mix {
        graph,
        kinds: kinds(&media, config.rate),
        transport: transport_node,
        master: (master_node, master),
        tracks: BTreeMap::new(),
        uncommitted: false,
    }));
    let session = SessionHistory::new(1);
    let following = mix.clone();
    session.on_change(move |project| following.lock().unwrap_or_else(PoisonError::into_inner).follow(project));

    Ok(Engine {
        clock: Arc::new(Traced(system_clock::SystemClock::new())),
        transport: Arc::new(Traced(transport)),
        project: Arc::new(Traced(session.clone())),
        session,
        media,
        config,
        mix,
        device: Mutex::new(device),
    })
}

/// Add the engine's own processors, through the graph's meters, and
/// connect them. Returns the transport, the outlet the device plays, and
/// the master's fader every top-level track goes into.
fn wire(
    graph: &mut GraphController,
    transport: transport_engine::TransportProcessor,
    metronome: Metronome,
    master: track_fader::TrackFaderProcessor,
) -> Result<(NodeId, NodeId, NodeId), GraphError> {
    let transport = graph.add(transport)?;
    let metronome = graph.add(metronome)?;
    let master = graph.add(master)?;
    let outlet = graph.add_outlet::<Audio>()?;
    graph.connect(transport, "timeline", metronome, "timeline")?;
    graph.connect(metronome, "out", outlet, "in")?;
    graph.connect(master, "out", outlet, "in")?;
    graph.commit()?;
    Ok((transport, outlet, master))
}

impl Mix {
    /// Follow the project: a strip for each track (added and removed as
    /// tracks are), each fader told its track's mix, each player its items.
    fn follow(&mut self, project: &ProjectState) {
        let gone: Vec<TrackId> = self
            .tracks
            .keys()
            .filter(|id| project.tracks.get(**id).is_none())
            .copied()
            .collect();
        for id in gone {
            if let Some(strip) = self.tracks.remove(&id) {
                for node in strip.players.iter().map(|(node, ..)| *node).chain([strip.fader.0]) {
                    self.graph.remove(node).expect("a strip's processors are in the graph");
                }
                self.uncommitted = true;
            }
        }
        for track in project.tracks.all() {
            if !self.tracks.contains_key(&track.id) {
                let strip = self.strip().expect("the graph has room for every track's processors");
                self.tracks.insert(track.id, strip);
                self.uncommitted = true;
            }
        }
        self.route(project);
        // Busy only while the real-time side hasn't run since several
        // changes; what's staged goes with the next commit.
        if self.uncommitted && self.graph.commit().is_ok() {
            self.uncommitted = false;
        }
        self.master.1.follow(project.mixer.master_mix());
        for (id, strip) in &self.tracks {
            strip.fader.1.follow(project.mixer.mix(&project.tracks, &project.routing, *id));
            let lanes = project.compings.get(Owner::Track(*id));
            for (_, kind, player) in &strip.players {
                let on_track = project.items.on(*id).filter(|item| item.kind == *kind);
                // What sounds: each item through its takes and the track's
                // lanes, cut by the kind's own rule (only audio has one yet).
                let sounding: Vec<item::Item> = if *kind == audio_item::KIND {
                    audio_item::comp::pieces(on_track, lanes, |item| project.compings.get(Owner::Item(item)))
                } else {
                    on_track.cloned().collect()
                };
                let items: Vec<&item::Item> = sounding.iter().filter(|item| self.kinds.plays(item)).collect();
                player.follow(&items);
            }
        }
    }

    /// Where each track's fader goes: its folder's fader, the master's, or
    /// nowhere (`mixer`'s parent send and solo pass). Only what changed is
    /// reconnected.
    fn route(&mut self, project: &ProjectState) {
        let passes = project.mixer.passes(&project.tracks, &project.routing);
        let mut moves = Vec::new();
        for (n, track) in project.tracks.all().iter().enumerate() {
            let pass = passes.as_ref().map_or(mixer::Pass::On, |passes| passes[n]);
            let parent = track.parent.and_then(|parent| self.tracks.get(&parent)).map(|parent| parent.fader.0);
            let share = match pass {
                mixer::Pass::Monitor => Some(self.master.0),
                mixer::Pass::Feed => None,
                mixer::Pass::On | mixer::Pass::Off if project.routing.parent_send(track.id) => Some(parent.unwrap_or(self.master.0)),
                mixer::Pass::On | mixer::Pass::Off => None,
            };
            if let Some(strip) = self.tracks.get(&track.id).filter(|strip| strip.share != share) {
                moves.push((track.id, strip.fader.0, strip.share, share));
            }
        }
        for (id, fader, from, to) in moves {
            if let Some(from) = from {
                // A removed folder's node took this edge with it.
                let _gone_with_its_folder = self.graph.disconnect(fader, "out", from, "in");
            }
            if let Some(to) = to {
                self.graph.connect(fader, "out", to, "in").expect("folders are a tree, so a share never loops");
            }
            if let Some(strip) = self.tracks.get_mut(&id) {
                strip.share = to;
            }
            self.uncommitted = true;
        }
    }

    /// A track's processors, added and connected: the transport into a
    /// player for every kind, each player into the fader. Where the fader
    /// goes is [`route`](Self::route)'s.
    fn strip(&mut self) -> Result<Strip, GraphError> {
        let (fader, fader_processor) = TrackFader::pair(mixer::Mix::SILENT);
        let fader_node = self.graph.add(fader_processor)?;
        let mut players = Vec::new();
        for kind in self.kinds.players() {
            let (processor, player) = kind.player();
            let node = self.graph.add_boxed(processor)?;
            self.graph.connect(self.transport, "timeline", node, "timeline")?;
            self.graph.connect(node, "out", fader_node, "in")?;
            players.push((node, kind.kind(), player));
        }
        Ok(Strip {
            players,
            fader: (fader_node, fader),
            share: None,
        })
    }
}

impl Engine {
    /// Run any action. **Every** front end comes through here: the HTTP
    /// route, MCP, the command line, a test. An audio item's own action
    /// becomes the item action its contract says it is.
    pub fn execute(&self, action: EngineAction) -> Result<(), EngineError> {
        match action {
            EngineAction::Transport(action) => Ok(self.transport.execute(action)?),
            EngineAction::Project(action) => Ok(self.project.execute(action)?),
            EngineAction::AudioItem(action) => {
                let action = action.to_item_action(&self.project.state().items)?;
                Ok(self.project.execute(action.into())?)
            }
        }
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
        match &action {
            Action::Track(_)
            | Action::Item(_)
            | Action::Tempo(_)
            | Action::Marker(_)
            | Action::Routing(_)
            | Action::Mixer(_)
            | Action::Fx(_)
            | Action::Automation(_)
            | Action::Comping(_)
            | Action::Takes(_)
            | Action::History(_) => {
                let project = action.project().expect("each of these is a project action");
                self.project.execute(project).map(|()| None).map_err(Refusal::from)
            }
            Action::Transport(action) => self.transport.execute(action.clone()).map(|()| None).map_err(Refusal::from),
            Action::AudioItem(action) => self.execute(EngineAction::AudioItem(action.clone())).map(|()| None).map_err(Refusal::from),
            Action::Read(ReadAction::GetProject) => Ok(answer(serde_json::to_value(self.project.state()))),
            Action::Read(ReadAction::GetTransport) => Ok(answer(serde_json::to_value(self.transport.state()))),
            Action::Read(ReadAction::ListActions) => Ok(answer(Ok(catalog()))),
            // Held by a session, a window or a device, not by the engine yet.
            Action::Read(ReadAction::GetSession)
            | Action::Timeline(_)
            | Action::Session(_)
            | Action::Sync(_)
            | Action::Connection(_)
            | Action::TransportLink(_)
            | Action::KeyBindings(_)
            | Action::ControlSurface(_) => Err(Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })),
        }
    }

    /// Open `path`: a session folder (or the `.session` file in one), by
    /// the session's rules; or a REAPER project (`.rpp`) or the JSON
    /// description of one, imported into the session open now as one step.
    /// Media is found from the folder. Gives back how a session opened, or
    /// what an imported file holds that the project can't yet.
    pub fn open(&self, path: &Path) -> Result<Open, OpenError> {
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

    /// Make a new, empty session in `folder` and open it. Refused if the
    /// folder holds a session already.
    pub fn new_session(&self, folder: &Path) -> Result<SessionOpened, OpenError> {
        let (how, _) = SessionOpened::of(self.session.create(folder)?);
        self.media_in(folder);
        Ok(how)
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

    /// The session folder open, if one is.
    pub fn session_folder(&self) -> Option<std::path::PathBuf> {
        self.session.folder()
    }

    fn media_in(&self, folder: &Path) {
        let folder = folder.to_string_lossy().into_owned();
        self.media.set_folder(if folder.is_empty() { ".".into() } else { folder });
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

    /// Report every meter and the device's xruns as metrics, and free what
    /// the real-time side has finished with. Call it every few seconds.
    pub fn report(&self) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.graph.collect();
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

    pub fn device_status(&self) -> Status {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().status()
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

    /// Render the next `frames` frames into `samples`, interleaved. With
    /// room for them already, the rendering thread allocates nothing. Only
    /// the offline output renders.
    pub fn render_into(&self, frames: u64, samples: &mut Vec<f32>) -> Result<(), RenderError> {
        self.commit()?;
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        offline.render_into(frames, samples)?;
        Ok(())
    }

    /// Render the whole song as a 32-bit float WAV file, as the old
    /// engine's `MIX_RENDER` did: from 0 to where the last item ends
    /// ([`ProjectState::song_frames`]), the project only (the metronome is
    /// off for it, then as it was), the transport stopped after. Gives the
    /// file and how many frames it holds.
    pub fn render_song_wav(&self) -> Result<(Vec<u8>, u64), RenderError> {
        let frames = self.project.state().song_frames(self.config.rate.hz());
        let metronome = self.transport.state().metronome;
        self.stop()?;
        self.transport.execute(TransportAction::SetMetronome { on: false })?;
        self.transport.execute(TransportAction::Seek { seconds: 0.0 })?;
        self.transport.execute(TransportAction::Play)?;
        let rendered = self.render_wav(frames);
        self.stop()?;
        self.transport.execute(TransportAction::SetMetronome { on: metronome })?;
        Ok((rendered?, frames))
    }

    /// Stop, whether or not it's playing: the state read back can lag the
    /// actions sent on the offline output, so "not playing" is stopped.
    fn stop(&self) -> Result<(), TransportError> {
        match self.transport.execute(TransportAction::Stop) {
            Ok(()) | Err(TransportError::NotPlaying) => Ok(()),
            Err(why) => Err(why),
        }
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
        }
    }
}

/// Every action there is, as the command line and MCP list them: its
/// name, its effect, the permission it needs, and the schema of what it
/// takes (its contract's variant).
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

/// An `open` that can't happen is the project's refusal.
impl From<OpenError> for EngineError {
    fn from(why: OpenError) -> EngineError {
        match why {
            OpenError::Refused(refused) => EngineError::Project(refused),
            other => EngineError::Project(ProjectError::Project(ProjectRefusal::Unreadable { why: other.to_string() })),
        }
    }
}
