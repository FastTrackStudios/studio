//! Studio's playback engine for a browser: the project's graph, run in an
//! AudioWorklet.
//!
//! The same graph the desktop plays (`project-graph` describes it from the
//! project, `graph-engine` runs it) with the same processors: the
//! transport, the click, a player per track for its audio items, each
//! track's trim, pre-FX and fader, its sends, the master and the meters;
//! a track's MIDI items on its sampled instrument ([`instruments`]): a page
//! that plays a song's chart hands over the song with the chart's piano as
//! one more track (`chart_playback::with_piano`). Plain chains run
//! supported native inserts. External plug-ins, lighting and video are
//! passed by. Signal’s DSP runs in its own worklet (its agent's part).
//!
//! What's different is where things run and where media comes from:
//! - **One thread.** The worklet calls [`WebEngine::render`] for each
//!   128-frame quantum; the graph runs its processors in order on that
//!   thread (`graph_engine::graph`, no workers), and the control side
//!   (following the project, the transport's actions) runs between blocks
//!   on the same thread. `architect`'s state pump and block timer need a
//!   thread and a clock `wasm32` hasn't; `web/engine/build.sh` builds
//!   against a copy of `architect` that does without (see
//!   `web/engine/architect-wasm.patch`).
//! - **Media streams in chunks** ([`media`]): windows filled from decoded
//!   chunks the page fetches and decodes in workers.
//!
//! The worklet drives it through [`abi`] (plain exported functions over
//! the module's memory: no bindings, so the worklet's scope needs nothing
//! but `WebAssembly`). Natively it's the same code, which is how its tests
//! run, and how the null tests (`src/tests/null.rs`) holds it to the desktop
//! engine's sound.

#[cfg(target_arch = "wasm32")]
mod abi;
mod follow;
mod inserts;
mod instruments;
pub mod media;
mod struck;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use audio::{Audio, AudioBuffer};
use audio_item_player::AudioItems;
use effect_chains::Owner;
use graph::{Changes, Description, GraphError, NodeId};
use graph_engine::{GraphController, GraphProcessor};
use item::{ItemPlayer, KindPlayer, Song};
use midi_item::MidiItem;
use midi_item_player::MidiItems;
use processor::Format;
use project::{ProjectAction, ProjectState};
use project_graph::{Makes, Plays, Role};
use routing::SendId;
use serde::{Deserialize, Serialize};
use strip_fader::StripFader;
use strip_fader::strips::{self, Fader};
use strip_meter::{StripMeter, StripMeterController};
use time::{Block, SampleRate};
use track::TrackId;
use transport::{MAX_BPM, MIN_BPM, Meter, TransportAction, TransportError, TransportState};
use transport_engine::TransportController;

pub use follow::{Exchange, Leader};
pub use media::WebMedia;

/// The longest block the worklet hands the engine: Web Audio's render
/// quantum is 128 frames; a little room for a host that batches.
pub const MAX_FRAMES: u32 = 1024;

/// What the page asks of the engine, as JSON: `{"transport": {"action":
/// "play"}}`, `{"project": {"action": "set_volume", ...}}`,
/// `{"load": <ProjectState>}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Command {
    /// Play this project from now on (a song opened, or the whole project
    /// sent again after a change the page made itself).
    Load(Box<ProjectState>),
    /// An edit to the project: the same actions the desktop's project takes
    /// (mixer, items, tracks, routing, tempo…).
    Project(ProjectAction),
    Transport(TransportAction),
    /// One exchange with the show's clock: [`Exchange`].
    Clock(Exchange),
    /// Follow this device's transport (Synced, Follow), or stop following
    /// (`null`). Sent again with each position the leader publishes.
    Follow(Option<Leader>),
    /// The metronome, when it's on, only on the beats of a count-in: from
    /// its start to its end, seconds. Or on every beat (`null`).
    CountIn(Option<(f64, f64)>),
    /// Slower or faster, the recordings keep their pitch (practising).
    KeepPitch(bool),
    /// These pitches heard for a moment on the tracks a keyboard plays,
    /// while the song doesn't play.
    Strike(Vec<u8>),
    /// Play the song through its mastering section, turned down to the
    /// mix's loudness, or the mix alone.
    Mastering(bool),
}

/// Why a command was refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "refused", rename_all = "snake_case")]
pub enum Refused {
    /// Not JSON of a [`Command`].
    #[error("not a command: {why}")]
    Unreadable { why: String },
    #[error("the project refused it: {why}")]
    Project { why: String },
    #[error("the transport refused it: {why}")]
    Transport { why: TransportError },
    #[error("the graph refused it: {why}")]
    Graph { why: String },
    #[error("the instrument can't be played: {why}")]
    Instrument { why: String },
}

/// Why the engine didn't start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Rate(#[from] time::TimeError),
    #[error(transparent)]
    Graph(#[from] GraphError),
}

/// What the song goes out through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Heard {
    /// Its mix.
    Mix,
    /// Its mix still: the mastering section, once half a second has sounded.
    Waits,
    /// Its mastering section.
    Mastered,
    /// Its mix, though the section was asked for: nothing in it plays here.
    Nothing,
}

/// Where the engine is, for the page to show: read after each block or
/// few (the worklet posts it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Where the playhead is, seconds on the timeline.
    pub seconds: f64,
    pub transport: TransportState,
    /// The engine's clock: frames rendered since it started.
    pub frames: u64,
    /// Blocks a window couldn't play in time, so far.
    pub underruns: u64,
    pub master: mixer::Levels,
    pub tracks: BTreeMap<u64, mixer::Levels>,
    /// Following a leader: how far behind it this engine was at the last
    /// step, seconds (negative: ahead), and the round trip to the show's
    /// clock, ms.
    pub following: Option<follow::Following>,
    /// What the song is heard through, as it sounds and not as it was asked.
    pub mastering: Heard,
    /// How much louder the song is through its mastering section, dB, which
    /// it's turned down by while that's heard.
    pub mastering_louder_db: Option<f64>,
}

/// The engine. See the crate's notes.
pub struct WebEngine {
    rate: SampleRate,
    graph: GraphController,
    processor: GraphProcessor,
    pub transport: TransportController,
    metronome: metronome::MetronomeController,
    master: Fader,
    master_meter: StripMeterController,
    nodes: BTreeMap<Role, NodeId>,
    applied: Description<Role>,
    inserts: BTreeMap<project_graph::Effect, inserts::Insert>,
    uncommitted: bool,
    faders: BTreeMap<TrackId, Fader>,
    pre_faders: BTreeMap<TrackId, Fader>,
    trims: BTreeMap<TrackId, Fader>,
    phases: BTreeMap<project_graph::PhaseRun, effect_slot::phase::Controller>,
    /// Whether the mastering section is heard: none until it's first asked
    /// for with a song, when it's put in the graph beside the mix.
    mastering: Option<bool>,
    mastered: Option<effect_slot::mastering::Controller>,
    sends: BTreeMap<SendId, Fader>,
    meters: BTreeMap<TrackId, StripMeterController>,
    players: BTreeMap<(TrackId, &'static str), Box<dyn ItemPlayer>>,
    audio_items: AudioItems,
    midi_items: MidiItems,
    instruments: instruments::Instruments,
    pub media: Arc<WebMedia>,
    project: ProjectState,
    /// The tempo and the meter the transport was told: the song's at its
    /// start, which effects in note values play at.
    opens: Option<(f64, Meter)>,
    /// Following another device's transport; its recordings' pitch kept by a person.
    following: bool,
    practising: bool,
    strikes: Arc<struck::Strikes>,
    clock: u64,
    out: AudioBuffer,
    follow: follow::Follow,
    /// The page's sound into the engine (a Signal rig, a microphone): the
    /// worklet's input channels, written before each block.
    input: AudioBuffer,
    input_writer: device_input::InputWriter,
    input_reader: device_input::InputReader,
    inputs: BTreeMap<TrackId, device_input::TrackInputController>,
}

/// How many input channels the worklet takes (a track's `Input::Audio`
/// channel picks one). A Signal rig's node goes into one of them.
pub const INPUT_CHANNELS: u16 = 8;

/// When a track's input is heard: the desktop's `input_hearing`. The web
/// engine doesn't record, so auto hears it only while stopped.
fn input_hearing(strip: &mixer::Strip) -> device_input::Hearing {
    use device_input::Heard;
    let (channel, pair) = match strip.input {
        Some(mixer::Input::Audio { channel }) => (channel, false),
        Some(mixer::Input::Stereo { channel }) => (channel, true),
        _ => (0, false),
    };
    let heard = match strip.monitoring {
        _ if !strip.armed => Heard::Never,
        mixer::Monitoring::On => Heard::Always,
        mixer::Monitoring::Auto => Heard::WhileStopped,
        mixer::Monitoring::Off => Heard::Never,
    };
    device_input::Hearing { channel, pair, heard }
}

/// The song's tempo and meter at its start, as the transport takes them: the
/// desktop's (`song_transport`).
fn opening(project: &ProjectState) -> (f64, Meter) {
    let start = time::Seconds(0.0);
    let signature = project.tempo.signature_at(start);
    let meter = Meter {
        numerator: u16::try_from(signature.numerator).unwrap_or(0),
        denominator: u16::try_from(signature.denominator).unwrap_or(0),
    };
    (
        project.tempo.tempo_at(start).clamp(MIN_BPM, MAX_BPM),
        if meter.is_playable() { meter } else { Meter::COMMON },
    )
}

impl WebEngine {
    /// An engine at `rate` Hz playing nothing, its transport stopped at 0
    /// with the click off.
    ///
    /// # Errors
    ///
    /// A rate of 0, or the graph refused its fixed part (it never does).
    pub fn new(rate: u32) -> Result<WebEngine, StartError> {
        let rate = SampleRate::new(rate)?;
        let format = Format {
            max_frames: MAX_FRAMES,
            channels: 2,
            events: 64,
        };
        let (mut graph, processor) = graph_engine::graph(format, 64);
        let mut initial = TransportState::new(rate, 120.0);
        initial.metronome = false;
        let (transport, transport_processor) = transport_engine::transport(initial);
        let (metronome, metronome_processor) = metronome::metronome(rate);
        let (master, master_processor) = StripFader::new(strip_fader::Settings::SILENT, rate);
        let (master_meter, master_meter_processor) = StripMeter::with_loudness(f64::from(rate.hz()));
        let nodes = BTreeMap::from([
            (Role::Transport, graph.add(transport_processor)?),
            (Role::Metronome, graph.add(metronome_processor)?),
            (Role::Master, graph.add(master_processor)?),
            (Role::Outlet, graph.add_outlet::<Audio>()?),
            (Role::MasterMeter, graph.add(master_meter_processor)?),
        ]);
        let applied = project_graph::fixed();
        for connection in applied.connections() {
            graph.connect(nodes[&connection.from], connection.output, nodes[&connection.to], connection.input)?;
        }
        graph.commit()?;
        let media = Arc::new(WebMedia::new(rate.hz()));
        let (input_writer, input_reader) = device_input::device_input(INPUT_CHANNELS.into(), MAX_FRAMES as usize);
        let tuner = Arc::new(vocal_tuning_engine::TakeTuner::new(media.clone()));
        let audio_items = AudioItems {
            media: media.clone(),
            rate,
            keep_pitch: audio_item_player::KeepPitch::default(),
            tuner,
        };
        Ok(WebEngine {
            rate,
            graph,
            processor,
            transport,
            metronome,
            master: Fader::new(master),
            master_meter,
            nodes,
            applied,
            inserts: BTreeMap::new(),
            uncommitted: false,
            faders: BTreeMap::new(),
            pre_faders: BTreeMap::new(),
            trims: BTreeMap::new(),
            phases: BTreeMap::new(),
            mastering: None,
            mastered: None,
            sends: BTreeMap::new(),
            meters: BTreeMap::new(),
            players: BTreeMap::new(),
            audio_items,
            midi_items: MidiItems { rate },
            instruments: instruments::Instruments::new(rate.hz()),
            media,
            project: ProjectState::default(),
            opens: None,
            following: false,
            practising: false,
            strikes: Arc::default(),
            clock: 0,
            out: AudioBuffer::new(2, MAX_FRAMES),
            follow: follow::Follow::default(),
            input: AudioBuffer::new(INPUT_CHANNELS, MAX_FRAMES),
            input_writer,
            input_reader,
            inputs: BTreeMap::new(),
        })
    }

    pub fn project(&self) -> &ProjectState {
        &self.project
    }

    /// Run a command from the page.
    ///
    /// # Errors
    ///
    /// The project or the transport refused it, by its own rule.
    pub fn command(&mut self, command: Command) -> Result<(), Refused> {
        match command {
            Command::Load(project) => self.load(*project),
            Command::Project(action) => {
                let next = self
                    .project
                    .apply(&action)
                    .map_err(|why| Refused::Project { why: why.to_string() })?;
                // The song goes on as it's heard, mastered or not.
                self.take(next)
            }
            Command::Transport(action) => {
                // A locate while playing: what the players read first there,
                // asked for now (the desktop reads it from disk here).
                if let (TransportAction::Seek { seconds } | TransportAction::SeekNow { seconds }, true) =
                    (action, self.transport.state().playing)
                {
                    self.players.values().for_each(|player| player.land(seconds));
                }
                if let TransportAction::SetPlayPreservePitch { on } = action {
                    self.audio_items.keep_pitch.stretch(on);
                }
                self.transport.execute(action).map_err(|why| Refused::Transport { why })
            }
            Command::Clock(exchange) => {
                self.follow.exchange(exchange);
                Ok(())
            }
            Command::Follow(leader) => {
                // A rate other than 1 while following is a correction: never heard as pitch.
                self.following = leader.is_some();
                self.audio_items.keep_pitch.set(self.following || self.practising);
                if self.follow.lead(leader) {
                    // Not following any more: at its own rate again.
                    let _ = self.transport.execute(TransportAction::SetPlayRate { rate: 1.0 });
                }
                Ok(())
            }
            Command::CountIn(span) => {
                let span = span.map(|(from, to)| (time::Seconds(from), time::Seconds(to)));
                self.metronome.only_between(span);
                Ok(())
            }
            Command::Mastering(on) => {
                // Put in once; then only the one or the other is heard.
                if on || self.mastering.is_some() {
                    self.mastering = Some(on);
                    if let Some(mastered) = &self.mastered {
                        mastered.hear(on);
                    }
                    if on && self.mastered.is_none() {
                        self.follow().map_err(|why| Refused::Graph { why: why.to_string() })?;
                    }
                }
                Ok(())
            }
            Command::KeepPitch(on) => {
                self.practising = on;
                self.audio_items.keep_pitch.set(on || self.following);
                Ok(())
            }
            Command::Strike(pitches) => {
                if !self.transport.state().playing {
                    self.instruments.strike(&pitches);
                    self.strikes.strike(&pitches);
                }
                Ok(())
            }
        }
    }

    /// Say what the media file `id` is ([`WebMedia::describe`]): before the
    /// project that plays it is loaded, or while it plays; heard from then on.
    ///
    /// # Errors
    ///
    /// The graph refused what the project describes.
    pub fn describe(&mut self, id: ::media::MediaId, channels: u16, frames: u64, source_rate: u32) -> Result<(), GraphError> {
        let played = audio_item::sources(self.project.items.all()).any(|source| source == id.0);
        if self.media.describe(id, channels, frames, source_rate) && played {
            self.follow()?;
        }
        Ok(())
    }

    /// The instruments the project plays that the page hasn't handed over.
    pub fn instruments_wanted(&self) -> BTreeSet<&str> {
        self.instruments.wanted()
    }

    /// The instrument `name`, a `.signalpack`'s bytes: heard from the next
    /// block on every track that plays it.
    ///
    /// # Errors
    ///
    /// The bytes aren't a pack.
    pub fn install_instrument(&mut self, name: &str, pack: Vec<u8>) -> Result<(), Refused> {
        self.instruments.install(name, pack).map_err(|why| Refused::Instrument { why })?;
        self.decode_unless_playing();
        Ok(())
    }

    /// Stopped, what the instruments play is in before Play is pressed.
    fn decode_unless_playing(&mut self) {
        if !self.transport.state().playing {
            self.instruments.decode();
        }
    }

    /// The engine's clock, microseconds: where the next block starts. The
    /// clock every [`Exchange`]'s local stamps are in.
    pub fn clock_micros(&self) -> f64 {
        self.clock as f64 * 1e6 / f64::from(self.rate.hz())
    }

    /// Start the engine's clock at `frame` (the audio context's frame its
    /// first block plays at), so its clock is the context's. Before any
    /// block only.
    pub fn start_clock_at(&mut self, frame: u64) {
        if self.clock == 0 {
            self.clock = frame;
        }
    }

    /// [`command`](Self::command), from its JSON.
    ///
    /// # Errors
    ///
    /// Not a command, or refused.
    pub fn command_json(&mut self, json: &str) -> Result<(), Refused> {
        let command: Command = serde_json::from_str(json).map_err(|why| Refused::Unreadable { why: why.to_string() })?;
        self.command(command)
    }

    /// Play `project` from now on: the graph made to fit it (only what
    /// changed), every fader and player following it.
    ///
    /// # Errors
    ///
    /// The graph refused what the project describes.
    pub fn load(&mut self, project: ProjectState) -> Result<(), Refused> {
        // Another song starts as its mix.
        if self.mastering.is_some() {
            self.mastering = Some(false);
            if let Some(mastered) = &self.mastered {
                mastered.hear(false);
            }
        }
        self.take(project)
    }

    /// `project` played from now on.
    fn take(&mut self, project: ProjectState) -> Result<(), Refused> {
        self.project = project;
        self.follow().map_err(|why| Refused::Graph { why: why.to_string() })?;
        self.decode_unless_playing();
        Ok(())
    }

    fn plays(&self) -> [Plays; 2] {
        let kinds: [&dyn KindPlayer; 2] = [&self.audio_items, &self.midi_items];
        kinds.map(|kind| Plays {
            kind: kind.kind(),
            outputs: kind.outputs(),
        })
    }

    /// The graph and every processor made to follow the project, as the
    /// desktop's `Mix::follow_heard` does for what this engine makes.
    fn follow(&mut self) -> Result<(), GraphError> {
        let plays = self.plays();
        // A processor replacement can reuse a slot id. Disconnect the old
        // node before installing the new one in the same graph commit.
        let replaced: Vec<_> = self
            .inserts
            .iter()
            .filter_map(|(id, insert)| {
                let run = project_graph::effects::find(&self.project.effects, *id)?;
                (insert.kind != run.block.kind || insert.plays_another(&run) || insert.listens_elsewhere(&run)).then_some(Role::Effect(*id))
            })
            .collect();
        if !replaced.is_empty() {
            let kept = filter_roles(&self.applied, |role| !replaced.contains(role));
            self.change(&self.applied.diff(&kept))?;
            self.applied = kept;
            self.uncommitted = true;
        }
        let makes = Makes {
            players: &plays,
            effect: &inserts::takes,
            key_in: &inserts::takes_key,
            midi_out: &|_| false,
            live_in: &|_| false,
        };
        let mut described = project_graph::describe(&self.project, &makes);
        if self.mastering.is_some() {
            project_graph::place_mastering(&mut described, &self.project, &makes, project_graph::Mastering::Compared);
        }
        let next = made_here(&described, &self.project);
        let changes = self.applied.diff(&next);
        if !changes.is_empty() {
            self.change(&changes)?;
            self.applied = next;
            self.uncommitted = true;
        }
        for (id, insert) in &mut self.inserts {
            if let Some(latency) = insert.follow(&self.project, *id) {
                let node = self.nodes[&Role::Effect(*id)];
                if self.graph.latency_of(node) != Some(latency) {
                    self.graph.set_latency(node, latency)?;
                    self.uncommitted = true;
                }
            }
        }
        if self.uncommitted {
            match self.graph.commit() {
                Ok(()) => self.uncommitted = false,
                // Taken with a later commit, once the worklet has run blocks.
                Err(GraphError::Busy { .. }) => {}
                Err(other) => return Err(other),
            }
        }
        let project = &self.project;
        self.metronome.follow(&project.tempo);
        let opens = opening(project);
        if self.opens != Some(opens) {
            self.opens = Some(opens);
            let (bpm, Meter { numerator, denominator }) = opens;
            // In the transport's range: only a full queue refuses them, and then the next load tells it.
            let told = self.transport.execute(TransportAction::SetTempo { bpm });
            let told = told.and(self.transport.execute(TransportAction::SetMeter { numerator, denominator }));
            if told.is_err() {
                self.opens = None;
            }
        }
        self.transport.follow(&project.tempo);
        self.master.follow(strips::master_settings(project), strips::master_lanes(project));
        for (id, fader) in &mut self.faders {
            fader.follow(strips::track_settings(project, *id), strips::track_lanes(project, *id));
        }
        for (id, fader) in &mut self.pre_faders {
            fader.follow(strips::PRE_FX, strips::pre_fx_lanes(project, *id));
        }
        for (run, control) in &mut self.phases {
            if let Some((on, db, lanes)) = run.settings(project, strips::played) {
                control.follow(on, db, lanes);
            }
        }
        for (id, trim) in &mut self.trims {
            trim.follow(strips::trim_settings(project, *id), strip_fader::Lanes::default());
        }
        for (id, send) in &mut self.sends {
            send.follow(strips::send_settings(project, *id), strips::send_lanes(project, *id));
        }
        for (id, input) in &self.inputs {
            input.follow(input_hearing(&project.mixer.strip(*id)));
        }
        let envelopes = strips::item_envelopes(project);
        let song = Song {
            tempo: &project.tempo,
            timebases: &project.timebases,
            envelopes: &envelopes,
        };
        for id in self.instruments.ids() {
            let Some(Owner::Track(on)) = project_graph::effects::find(&project.effects, id).map(|run| run.owner) else {
                continue;
            };
            self.instruments.listens(id, self.nodes.contains_key(&Role::MidiInput(on)));
            let items = heard_by(project, on, &plays);
            self.instruments.plays(id, items, |items| {
                let schedule = midi_item_player::schedule(items, &song, self.rate);
                schedule.notes.iter().map(|note| (note.pitch, note.velocity)).collect()
            });
        }
        for ((track, kind), player) in &self.players {
            let sounding = followed(project, *track, kind, &plays);
            let items: Vec<&item::Item> = sounding.iter().collect();
            player.follow(&items, &song);
        }
        Ok(())
    }

    fn change(&mut self, changes: &Changes<Role>) -> Result<(), GraphError> {
        // One refused leaves the rest to be made: what can play, plays.
        let mut refused: Option<GraphError> = None;
        for connection in &changes.disconnect {
            if let (Some(&from), Some(&to)) = (self.nodes.get(&connection.from), self.nodes.get(&connection.to))
                && let Err(why) = self.graph.disconnect(from, connection.output, to, connection.input)
            {
                refused.get_or_insert(why);
            }
        }
        for role in &changes.remove {
            if let Some(node) = self.nodes.remove(role)
                && let Err(why) = self.graph.remove(node)
            {
                refused.get_or_insert(why);
            }
            match *role {
                Role::Effect(id) => {
                    self.instruments.remove(id);
                    self.inserts.remove(&id);
                }
                Role::Fader(track) => drop(self.faders.remove(&track)),
                Role::PreFx(track) => drop(self.pre_faders.remove(&track)),
                Role::Phase(run) => drop(self.phases.remove(&run)),
                Role::Mastered => self.mastered = None,
                Role::Trim(track) => drop(self.trims.remove(&track)),
                Role::Send(send) => drop(self.sends.remove(&send)),
                Role::Meter(track) => drop(self.meters.remove(&track)),
                Role::Player { track, kind } => drop(self.players.remove(&(track, kind))),
                // Silent at once: the node leaves at the commit's block.
                Role::Input(track) => {
                    if let Some(input) = self.inputs.remove(&track) {
                        input.follow(device_input::Hearing::default());
                    }
                }
                _ => {}
            }
        }
        for role in &changes.add {
            match self.make(*role) {
                Ok(node) => drop(self.nodes.insert(*role, node)),
                Err(why) => drop(refused.get_or_insert(why)),
            }
        }
        for connection in &changes.connect {
            if let (Some(&from), Some(&to)) = (self.nodes.get(&connection.from), self.nodes.get(&connection.to))
                && let Err(why) = self.graph.connect(from, connection.output, to, connection.input)
            {
                refused.get_or_insert(why);
            }
        }
        refused.map_or(Ok(()), Err)
    }

    /// The processor for `role`, added to the graph: the desktop's
    /// `Mix::make`, for the roles [`made_here`] keeps.
    fn make(&mut self, role: Role) -> Result<NodeId, GraphError> {
        let rate = self.rate;
        let fader = |settings| StripFader::new(settings, rate);
        match role {
            Role::Effect(id) => {
                let run = project_graph::effects::find(&self.project.effects, id).expect("described effect");
                let (insert, processor) = inserts::new(rate, &run);
                let node = self.graph.add(processor)?;
                if let Some((named, controller)) = &insert.sampler {
                    self.instruments.add(id, named.clone(), controller.clone());
                }
                self.inserts.insert(id, insert);
                Ok(node)
            }
            Role::Fader(track) => {
                let (controller, processor) = fader(strip_fader::Settings::SILENT);
                self.faders.insert(track, Fader::new(controller));
                self.graph.add(processor)
            }
            Role::PreFx(track) => {
                let (controller, processor) = fader(strips::PRE_FX);
                self.pre_faders.insert(track, Fader::new(controller));
                self.graph.add(processor)
            }
            Role::Phase(run) => {
                let (control, processor) = effect_slot::phase::PhaseMix::new(rate);
                self.phases.insert(run, control);
                self.graph.add(processor)
            }
            Role::Mastered => {
                let (controller, processor) = effect_slot::mastering::MasteringMatch::new(rate);
                controller.hear(self.mastering == Some(true));
                self.mastered = Some(controller);
                self.graph.add(processor)
            }
            Role::Trim(track) => {
                let (controller, processor) = fader(strips::trim_settings(&self.project, track));
                self.trims.insert(track, Fader::new(controller));
                self.graph.add(processor)
            }
            Role::Send(send) => {
                let (controller, processor) = fader(strips::send_settings(&self.project, send));
                self.sends.insert(send, Fader::new(controller));
                self.graph.add(processor)
            }
            Role::Meter(track) => {
                let (meter, processor) = StripMeter::new();
                self.meters.insert(track, meter);
                self.graph.add(processor)
            }
            Role::Input(track) => {
                let hearing = input_hearing(&self.project.mixer.strip(track));
                let (controller, processor) = device_input::TrackInput::new(self.input_reader.clone(), hearing);
                self.inputs.insert(track, controller);
                self.graph.add(processor)
            }
            Role::MidiInput(_) => self.graph.add(struck::Keyboard::new(self.strikes.clone())),
            Role::Player { track, kind } => {
                let (processor, player) = match kind {
                    midi_item::KIND => self.midi_items.player(),
                    _ => self.audio_items.player(),
                };
                self.players.insert((track, kind), player);
                self.graph.add_boxed(processor)
            }
            other => unreachable!("{other:?} is made once, in `new`, or left out by `made_here`"),
        }
    }

    /// Render the next `frames` frames (at most [`MAX_FRAMES`]): the
    /// windows filled first, then one block of the graph. Left in
    /// [`left`](Self::left) and [`right`](Self::right).
    pub fn render(&mut self, frames: u32) {
        let frames = frames.min(MAX_FRAMES);
        self.media.pump();
        self.instruments.tend();
        self.input_writer.write(frames, &self.input);
        if self.uncommitted && self.graph.commit().is_ok() {
            self.uncommitted = false;
        }
        let micros = self.clock_micros();
        self.follow.step(&self.transport, micros);
        let block = Block::new(self.clock, frames, self.rate);
        // Never too long: `frames` is clamped to what the graph was made for.
        let _ = self
            .processor
            .process_into::<Audio>(&block, self.nodes[&Role::Outlet], &mut self.out);
        self.clock += u64::from(frames);
        // What the real-time side handed back (old schedules, removed
        // processors), freed here between blocks.
        self.graph.collect();
    }

    /// Input `channel`'s samples for the next [`render`](Self::render)
    /// (the worklet's input, copied in; stays as written until written
    /// again). `None` past [`INPUT_CHANNELS`].
    pub fn input_mut(&mut self, channel: usize) -> Option<&mut [f32]> {
        (channel < usize::from(INPUT_CHANNELS)).then(|| self.input.channel_mut(channel))
    }

    pub fn left(&self) -> &[f32] {
        self.out.channel(0)
    }

    pub fn right(&self) -> &[f32] {
        self.out.channel(1)
    }

    /// Render `frames` frames from the engine's clock on, interleaved, in
    /// blocks of `block` (as the worklet would, 128).
    pub fn render_interleaved(&mut self, frames: u64, block: u32) -> Vec<f32> {
        let mut samples = Vec::with_capacity(frames as usize * 2);
        let mut left = frames;
        while left > 0 {
            let n = block.min(u32::try_from(left).unwrap_or(u32::MAX));
            self.render(n);
            for k in 0..n as usize {
                samples.push(self.left()[k]);
                samples.push(self.right()[k]);
            }
            left -= u64::from(n);
        }
        samples
    }

    /// Where the engine is now.
    pub fn report(&self) -> Report {
        let transport = self.transport.state();
        Report {
            seconds: transport.position_at(self.clock).0 as f64 / f64::from(self.rate.hz()),
            transport,
            frames: self.clock,
            underruns: ::media::MediaStore::underruns(&*self.media),
            master: self.master_meter.levels(),
            tracks: self.meters.iter().map(|(track, meter)| (track.0, meter.levels())).collect(),
            following: self.follow.report(),
            mastering: match (&self.mastered, self.mastering) {
                (Some(mastered), _) if mastered.is_heard() => Heard::Mastered,
                (Some(_), Some(true)) => Heard::Waits,
                (None, Some(true)) => Heard::Nothing,
                _ => Heard::Mix,
            },
            mastering_louder_db: self
                .mastered
                .as_ref()
                .filter(|_| self.mastering == Some(true))
                .and_then(|mastered| mastered.louder_db()),
        }
    }
}

/// The roles this engine makes: the fixed part, each track's trim, pre-FX,
/// fader, meter and players of audio and MIDI items, and sends. Anything
/// else `describe` names (its lights and videos, effects the page can't run)
/// is left out, with its connections.
fn made_here(described: &Description<Role>, project: &ProjectState) -> Description<Role> {
    // The page's keyboard is the virtual one: a track that listens to a
    // device of the computer's hears nothing here.
    let keyboard = |track: &TrackId| {
        let input = project.mixer.strip(*track).input;
        matches!(input, Some(mixer::Input::Midi { device, .. }) if device.is_none_or(|device| device == mixer::VIRTUAL_KEYBOARD))
    };
    let made = |role: &Role| {
        matches!(
            role,
            Role::Transport
                | Role::Metronome
                | Role::Master
                | Role::Hardware { .. }
                | Role::Outlet
                | Role::MasterMeter
                | Role::Fader(_)
                | Role::PreFx(_)
                | Role::Phase(_)
                | Role::Mastered
                | Role::Trim(_)
                | Role::Effect(_)
                | Role::Meter(_)
                | Role::Send(_)
                | Role::Input(_)
                | Role::Player {
                    kind: audio_item::KIND | midi_item::KIND,
                    ..
                }
        ) || matches!(role, Role::MidiInput(track) if keyboard(track))
    };
    filter_roles(described, made)
}

/// Its nodes that are `made`, and the connections between them, but a wide
/// chain's lanes: the page's effects run over its first pair. A keyboard's
/// come first: of events at one time the first connected's are first, and a
/// note let go as the song starts mustn't end the song's own.
fn filter_roles(described: &Description<Role>, made: impl Fn(&Role) -> bool) -> Description<Role> {
    let mut kept = Description::new();
    for role in described.nodes().iter().filter(|role| made(role)) {
        kept.node_ordered(*role);
    }
    let lane = |port: &str| project_graph::LANES.contains(&port);
    let mut connections: Vec<_> = described
        .connections()
        .iter()
        .filter(|c| made(&c.from) && made(&c.to) && !lane(c.output) && !lane(c.input))
        .collect();
    connections.sort_by_key(|connection| !matches!(connection.from, Role::MidiInput(_)));
    for connection in connections {
        kept.connect_ordered(connection.from, connection.output, connection.to, connection.input);
    }
    kept
}

/// What `track`'s player of `kind` follows: nothing while the track is
/// muted with its fader; else its items, audio ones through its lanes' comp,
/// those whose data reads as theirs (the desktop's `followed`).
fn followed(project: &ProjectState, track: TrackId, kind: &str, plays: &[Plays]) -> Vec<item::Item> {
    let muted = plays
        .iter()
        .find(|plays| plays.kind == kind)
        .is_some_and(|plays| project_graph::muted_with_its_fader(project, track, plays));
    if muted {
        return Vec::new();
    }
    let on_track = project.items.on(track).filter(|item| item.kind == kind);
    if kind == midi_item::KIND {
        return on_track.filter(|item| MidiItem::of(item).is_some()).cloned().collect();
    }
    let lanes = project.compings.get(project::lanes::Owner::Track(track));
    let pieces = audio_item::comp::pieces(on_track, lanes, |item| project.compings.get(project::lanes::Owner::Item(item)));
    let mut seen: HashMap<usize, bool> = HashMap::new();
    pieces
        .into_iter()
        .filter(|item| {
            *seen
                .entry(item.data.address())
                .or_insert_with(|| audio_item::AudioItem::from_data(&item.data).is_some())
        })
        .collect()
}

/// The MIDI items that reach an instrument on `track`: its own, and those of
/// the tracks that send to it.
fn heard_by(project: &ProjectState, track: TrackId, plays: &[Plays]) -> Vec<item::Item> {
    let senders = project.routing.receives(track).map(|send| send.from);
    let tracks: BTreeSet<TrackId> = senders.chain([track]).collect();
    let items = tracks
        .into_iter()
        .flat_map(|track| followed(project, track, midi_item::KIND, plays));
    items.collect()
}

#[cfg(test)]
mod tests;
