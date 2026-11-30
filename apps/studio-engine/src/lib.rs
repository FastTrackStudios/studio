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
//! One player per track per kind of item, from the kinds registered in
//! [`kinds`]. Every action, from every front end, comes through
//! [`Engine::execute`] as one [`EngineAction`].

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
use graph::{Changes, Description, GraphError, NodeId};
use graph_engine::GraphController;
use item::{ItemKinds, ItemPlayer};
use media::{MediaStore, MediaStoreRef};
use metronome::Metronome;
use offline_device::OfflineDevice;
use processor::Format;
use project::{Project, ProjectAction, ProjectError, ProjectRef, ProjectRefusal, ProjectState};
use project_document::ProjectDocument;
use project_graph::{Makes, Role};
use rpp_to_project::NotCarried;
use schemars::JsonSchema;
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

/// The graph, and the processors in it by what each is for.
struct Mix {
    graph: GraphController,
    kinds: ItemKinds,
    /// The graph as last applied (`project-graph`'s description), and the
    /// node each role is.
    applied: Description<Role>,
    nodes: BTreeMap<Role, NodeId>,
    /// The master's fader, into the outlet.
    master: TrackFaderController,
    faders: BTreeMap<TrackId, TrackFaderController>,
    players: BTreeMap<(TrackId, &'static str), Box<dyn ItemPlayer>>,
    /// Changes made but not yet handed to the real-time side.
    uncommitted: bool,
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

/// Why a project file didn't open.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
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
    let nodes = wire(&mut graph, transport_processor, Metronome::new(config.rate), master_processor)
        .expect("the engine's own graph is a valid graph");
    let outlet = nodes[&Role::Outlet];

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
        applied: project_graph::fixed(),
        nodes,
        master,
        faders: BTreeMap::new(),
        players: BTreeMap::new(),
        uncommitted: false,
    }));
    let document = ProjectDocument::new(1);
    let following = mix.clone();
    document.on_change(move |project| following.lock().unwrap_or_else(PoisonError::into_inner).follow(project));

    Ok(Engine {
        clock: Arc::new(Traced(system_clock::SystemClock::new())),
        transport: Arc::new(Traced(transport)),
        project: Arc::new(Traced(document)),
        media,
        config,
        mix,
        device: Mutex::new(device),
    })
}

/// Add the engine's own processors, through the graph's meters, and
/// connect them as `project-graph`'s fixed part says. Returns the node each
/// is.
fn wire(
    graph: &mut GraphController,
    transport: transport_engine::TransportProcessor,
    metronome: Metronome,
    master: track_fader::TrackFaderProcessor,
) -> Result<BTreeMap<Role, NodeId>, GraphError> {
    let nodes = BTreeMap::from([
        (Role::Transport, graph.add(transport)?),
        (Role::Metronome, graph.add(metronome)?),
        (Role::Master, graph.add(master)?),
        (Role::Outlet, graph.add_outlet::<Audio>()?),
    ]);
    for connection in project_graph::fixed().connections() {
        graph.connect(nodes[&connection.from], connection.output, nodes[&connection.to], connection.input)?;
    }
    graph.commit()?;
    Ok(nodes)
}

impl Mix {
    /// Follow the project: make the graph `project-graph` describes for it
    /// (only what changed), tell each fader its track's mix and each player
    /// its items.
    fn follow(&mut self, project: &ProjectState) {
        let kinds: Vec<&'static str> = self.kinds.players().map(|kind| kind.kind()).collect();
        let next = project_graph::describe(project, &Makes::players(&kinds));
        let changes = self.applied.changes_to(&next);
        if !changes.is_empty() {
            self.change(&changes).expect("project-graph describes a graph that builds, and it has room");
            self.applied = next;
            self.uncommitted = true;
        }
        // Busy only while the real-time side hasn't run since several
        // changes; what's staged goes with the next commit.
        if self.uncommitted && self.graph.commit().is_ok() {
            self.uncommitted = false;
        }
        self.master.follow(project.mixer.master_mix());
        for (id, fader) in &self.faders {
            fader.follow(project.mixer.mix(&project.tracks, &project.routing, *id));
        }
        for ((id, kind), player) in &self.players {
            let items: Vec<&item::Item> = project
                .items
                .on(*id)
                .filter(|item| item.kind == *kind && self.kinds.plays(item))
                .collect();
            player.follow(&items);
        }
    }

    /// Make `changes`: break, remove, add, connect.
    fn change(&mut self, changes: &Changes<Role>) -> Result<(), GraphError> {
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
                Role::Player { track, kind } => {
                    self.players.remove(&(track, kind));
                }
                Role::Transport | Role::Metronome | Role::Master | Role::Outlet | Role::Effect(_) => {}
            }
        }
        for role in &changes.add {
            let node = self.make(*role)?;
            self.nodes.insert(*role, node);
        }
        for connection in &changes.connect {
            self.graph
                .connect(self.nodes[&connection.from], connection.output, self.nodes[&connection.to], connection.input)?;
        }
        Ok(())
    }

    /// Make the processor for `role` and add it to the graph.
    fn make(&mut self, role: Role) -> Result<NodeId, GraphError> {
        match role {
            Role::Fader(track) => {
                let (fader, processor) = TrackFader::pair(mixer::Mix::SILENT);
                self.faders.insert(track, fader);
                self.graph.add(processor)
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
            Role::Transport | Role::Metronome | Role::Master | Role::Outlet => {
                unreachable!("the engine's own processors are made once, by `wire`")
            }
            Role::Effect(_) => unreachable!("no effect is described: `Makes::players` makes none"),
        }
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

    /// Open the project at `path`: a REAPER project (`.rpp`), or the JSON
    /// description of one. Its media is found from the file's folder, and
    /// the project is replaced as one step. Gives back what the file holds
    /// that the project can't yet (nothing, for a description).
    pub fn open(&self, path: &Path) -> Result<Vec<NotCarried>, OpenError> {
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|why| OpenError::Read { path: shown.clone(), why })?;
        let is_reaper = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("rpp"));
        let (building, not_carried) = if is_reaper {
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
        let folder = path
            .parent()
            .map(|folder| folder.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.media.set_folder(if folder.is_empty() { ".".into() } else { folder });
        let mut actions = self.project.state().clearing_actions();
        actions.extend(building);
        self.project.execute_all(actions)?;
        Ok(not_carried)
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

/// An `open` that can't happen is the project's refusal.
impl From<OpenError> for EngineError {
    fn from(why: OpenError) -> EngineError {
        match why {
            OpenError::Refused(refused) => EngineError::Project(refused),
            other => EngineError::Project(ProjectError::Project(ProjectRefusal::Unreadable { why: other.to_string() })),
        }
    }
}
