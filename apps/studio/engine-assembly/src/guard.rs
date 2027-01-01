//! **Buffer Guard** (the render ahead's engine half, #941): Cubase's dual
//! buffer and REAPER's anticipative processing in one. The tracks nothing
//! live touches are rendered ahead of the playhead by a thread of their
//! own, in blocks of their own size (the guard block, independent of the
//! device's), up to a window ahead; the device's block runs only the live
//! tracks and everything they pass through, reading what the tracks ahead
//! hand them (each fed input's lane) from the player's window.
//!
//! - **What is live** ([`live_tracks`]): a track armed with an input
//!   (monitoring is an armed track's only: the owner's rule), sending MIDI
//!   to a device, holding lighting or video (real time by decision), with
//!   an open live tap, or kept live by the song (`LiveTracks`); and
//!   everything a live track passes through on its way out: its folders,
//!   its sends' destinations, the master. Selecting a track never makes it
//!   live. The tracks ahead feeding a live bus are mixed in at the bus's
//!   input from their chunks (a lane). Meters are live nodes reading their
//!   track's lane, so they show what is heard.
//! - **An edit to a track ahead** (fader, pan, mute, a parameter, an item)
//!   changes the print ([`Editions`]): the render ahead starts a new
//!   edition just past the playhead and the block crossfades to it (the
//!   player's editions): heard a guard and a block late, not a window late.
//! - **The switch** (a track armed or monitored, the setting turned, any
//!   change to the graph): the render ahead stops where it is, the block
//!   plays what it has to its end, and from that very frame runs the whole
//!   graph itself, every processor taking up on the frame it stopped
//!   (nothing doubled, nothing skipped); then hands the new split over
//!   again. A locate starts again whole at once.
//!
//! The real-time side ([`Guarded`]) never waits, locks or allocates; the
//! ahead thread may allocate only when the schedule changes.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use audio::{Audio, AudioBuffer};
use graph::NodeId;
use graph_engine::{AheadPass, GraphProcessor, LaneSource};
use project::ProjectState;
use project_graph::{Effect, Role};
use render_ahead_player::{Ahead, Feed, Heard, Player, Wrap};
use time::{Block, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

/// Buffer Guard's two settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferGuard {
    /// The guarded path's block, frames: what the tracks ahead are
    /// processed in, whatever the device's block.
    pub block: u32,
    /// How far ahead it renders at most, ms (at least one guard block).
    pub window_ms: u32,
}

impl Default for BufferGuard {
    /// REAPER's 200 ms window; blocks of 1,024 (Logic's and Studio One's
    /// process buffer).
    fn default() -> Self {
        BufferGuard {
            block: 1_024,
            window_ms: 200,
        }
    }
}

/// How long an offline block waits on the render ahead: until what it
/// waits for holds, or the render ahead's thread has stopped, or has gone
/// [`PATIENCE`] rounds without it (it rests: what is waited for isn't
/// coming). Counted in the thread's rounds, never by the clock: a loaded
/// machine slows the wait, never changes what the block plays.
struct Patience(Option<u64>);

/// About 5 s of a render ahead resting (1 ms a round), however loaded the
/// machine.
const PATIENCE: u64 = 5_000;

impl Patience {
    fn new(player: &Player) -> Patience {
        Patience(player.ahead_rounds())
    }

    fn lasts(&self, player: &Player) -> bool {
        self.0
            .zip(player.ahead_rounds())
            .is_some_and(|(from, now)| now.wrapping_sub(from) < PATIENCE)
    }
}

/// What the control side, the ahead thread and the block share.
#[derive(Default)]
pub(crate) struct Shared {
    /// Device runs recalled after an empty window. Drained
    /// by the reporting thread, never logged on the device thread.
    pub(crate) fallbacks: AtomicU64,
    /// Buffer Guard on (the device setting): the block hands over.
    pub(crate) on: AtomicBool,
    /// What the tracks ahead are: changes with any edit to them.
    pub(crate) print: AtomicU64,
    /// A print made for a new live set: not an edit of what is rendered
    /// now (that would cut a new edition of the old split), so it waits
    /// for the block to hand the new split over, a new run.
    pub(crate) pending: AtomicU64,
    pub(crate) pending_set: AtomicBool,
    /// The render ahead's thread, woken by an edit so it cuts the new
    /// edition at once rather than at the end of its rest (1 ms).
    pub(crate) waker: std::sync::OnceLock<std::thread::Thread>,
    /// The loop the transport wraps at (start and end f64 bits, 0/0 none),
    /// as the ahead thread last saw it, for the block.
    wrap_start: AtomicU64,
    wrap_end: AtomicU64,
    /// The print the render ahead has taken in (an edit's new edition cut):
    /// an offline block waits for it, so an edit is heard as soon as it
    /// would be in real time.
    seen: AtomicU64,
}

impl Shared {
    fn wrap(&self) -> Option<Wrap> {
        let (start, end) = (
            f64::from_bits(self.wrap_start.load(Ordering::Relaxed)),
            f64::from_bits(self.wrap_end.load(Ordering::Relaxed)),
        );
        (end > start).then_some(Wrap { start, end })
    }
}

/// The track an effect is on (its chain's, its input's or its item's).
fn effect_track(project: &ProjectState, effect: &Effect) -> Option<TrackId> {
    let owner = match effect {
        Effect::Block(id) => project.effects.block(*id).map(|(owner, ..)| owner)?,
        Effect::Chain(owner) => *owner,
    };
    match owner {
        effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => Some(track),
        effect_chains::Owner::Item(item) => project.items.get(item).map(|item| item.track),
        _ => None,
    }
}

/// The tracks that play live, and everything they pass through on the way
/// out (old Studio's `live_set`): every other track can be rendered ahead.
pub(crate) fn live_tracks(project: &ProjectState, tapped: &BTreeSet<TrackId>) -> BTreeSet<TrackId> {
    let order: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let place = |id: TrackId| order.iter().position(|t| *t == id);
    let timed: BTreeSet<_> = project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND || item.kind == video_item::KIND)
        .map(|item| item.track)
        .collect();
    let routed: Vec<render_ahead_player::Routed> = project
        .tracks
        .all()
        .iter()
        .map(|track| {
            let strip = project.mixer.strip(track.id);
            render_ahead_player::Routed {
                parent: track.parent.and_then(place),
                parent_send: project.routing.parent_send(track.id),
                sends: project
                    .routing
                    .sends_from(track.id)
                    .filter_map(|send| send.to_track_id())
                    .filter_map(place)
                    .collect(),
                // Armed with an input: its input can be heard (monitoring
                // is an armed track's only), so it plays on the device's
                // block. Monitoring set on a track not armed counts for
                // nothing.
                plays_live: (strip.armed && strip.input.is_some())
                    || strip.midi_output.is_some()
                    || timed.contains(&track.id)
                    || tapped.contains(&track.id)
                    || project.live_tracks.is_live(track.id),
            }
        })
        .collect();
    render_ahead_player::live_set(&routed)
        .into_iter()
        .zip(order)
        .filter(|(live, _)| *live)
        .map(|(_, id)| id)
        .collect()
}

/// Whether the node playing `role` is asked to be rendered ahead, the
/// live tracks being `live`: a track's players, effects, fader, sends and
/// click (and its MIDI outlet, nothing playing it out) when it isn't live;
/// never the meters, inputs, outlets read after each block, the master or
/// the transport.
pub(crate) fn asked_ahead(role: &Role, project: &ProjectState, live: &BTreeSet<TrackId>) -> bool {
    let ahead = |track: TrackId| project.tracks.get(track).is_some() && !live.contains(&track);
    match role {
        Role::Player { track, .. } | Role::Fader(track) | Role::PreFx(track) | Role::Click(track) | Role::MidiOutlet(track) => {
            ahead(*track)
        }
        Role::Send(send) => project
            .routing
            .sends()
            .iter()
            .find(|s| s.id == *send)
            .is_some_and(|s| ahead(s.from)),
        Role::Phase(run) => effect_track(project, &Effect::Block(run.last)).is_some_and(ahead),
        Role::Effect(effect) => effect_track(project, effect).is_some_and(ahead),
        _ => false,
    }
}

/// What is heard ahead, retained on the controller. The large lists of
/// items, effects and envelopes are shared across ordinary mixer edits.
#[derive(Default)]
pub(crate) struct Editions {
    number: u64,
    last: Option<Snapshot>,
}

struct Snapshot {
    tracks: BTreeSet<TrackId>,
    mixer: mixer::Mixer,
    effects: effect_chains::EffectChains,
    routing: routing::Routing,
    items: item::Items,
    automation: automation::Automation,
    /// Only what is placed in the song is heard.
    placed: Option<mix_snapshot::MixSnapshots>,
    tempo: tempo_map::TempoMap,
}

fn placed(project: &ProjectState) -> Option<&mix_snapshot::MixSnapshots> {
    Some(&project.snapshots).filter(|snapshots| !snapshots.placed().is_empty())
}

impl Snapshot {
    fn unchanged(&self, project: &ProjectState, tracks: &BTreeSet<TrackId>) -> bool {
        self.tracks == *tracks
            && self.automation == project.automation
            && self.placed.as_ref() == placed(project)
            && self.tempo == project.tempo
            && tracks.iter().all(|&id| {
                let owner = effect_chains::Owner::Track(id);
                self.mixer.strip(id) == project.mixer.strip(id)
                    && self.effects.chain(owner) == project.effects.chain(owner)
                    && self.routing.sends_from(id).eq(project.routing.sends_from(id))
            })
            && (self.items == project.items || {
                // Only an edit to an item heard ahead invalidates the window.
                let ahead = |item: &&item::Item| tracks.contains(&item.track);
                self.items.all().iter().filter(ahead).eq(project.items.all().iter().filter(ahead))
            })
    }
}

impl Editions {
    pub(crate) fn observe(&mut self, project: &ProjectState, live: &BTreeSet<TrackId>) -> u64 {
        let tracks = project
            .tracks
            .all()
            .iter()
            .map(|track| track.id)
            .filter(|id| !live.contains(id))
            .collect();
        if !self.last.as_ref().is_some_and(|last| last.unchanged(project, &tracks)) {
            self.number = self.number.wrapping_add(1);
            self.last = Some(Snapshot {
                tracks,
                mixer: project.mixer.clone(),
                effects: project.effects.clone(),
                routing: project.routing.clone(),
                items: project.items.clone(),
                automation: project.automation.clone(),
                placed: placed(project).cloned(),
                tempo: project.tempo.clone(),
            });
        }
        self.number
    }

    pub(crate) fn clear(&mut self) {
        self.last = None;
    }
}

/// What renders the tracks ahead: the graph's ahead pass, in guard blocks,
/// told where each is by a timeline made for it.
pub(crate) struct EngineAhead {
    pub(crate) pass: AheadPass,
    pub(crate) shared: Arc<Shared>,
    pub(crate) transport: transport_engine::TransportController,
    pub(crate) transport_slot: u32,
    pub(crate) guard: usize,
    pub(crate) rate: time::SampleRate,
    /// The device frames its blocks are stamped with: on from each.
    pub(crate) clock: u64,
    /// Each lane interleaved over a chunk.
    pub(crate) scratch: Vec<Vec<f32>>,
    /// The print last read.
    pub(crate) taken: u64,
    /// It holds the ahead steps for the chunk not yet handed over.
    pub(crate) holding: bool,
}

impl Ahead for EngineAhead {
    fn begin(&mut self) -> bool {
        self.holding = self.holding || self.pass.begin();
        self.holding
    }

    fn render(&mut self, at: f64, frames: usize, feed: &mut Feed) {
        feed.reset(frames, 0, 0);
        let state = self.transport.state();
        let lanes = self.pass.lanes();
        if self.scratch.len() != lanes {
            self.scratch.resize_with(lanes, Vec::new);
        }
        for lane in &mut self.scratch {
            lane.clear();
        }
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(self.guard.max(1));
            let position = at + done as f64;
            let block = Block::new(self.clock, n as u32, self.rate);
            let slot = self.transport_slot;
            let (bpm, quarters_past) = self.transport.tempo_from(position, n as u32);
            self.pass.process(&block, &mut |from, output, buffer| {
                if from == slot
                    && output == 0
                    && let Some(timeline) = buffer.get_mut::<Timeline>()
                {
                    timeline.push(TimelineEvent {
                        offset: 0,
                        position: Samples(position as i64),
                        playing: true,
                        bpm,
                        quarters_past,
                        metronome: state.metronome,
                        rate: 1.0,
                        fraction: 0.0,
                        looping: Default::default(),
                        meter: Default::default(),
                    });
                }
            });
            for (n_lane, lane) in self.scratch.iter_mut().enumerate() {
                if let Some(buffer) = self.pass.lane(n_lane) {
                    interleave(buffer, n, lane);
                }
            }
            self.clock += n as u64;
            done += n;
        }
        for (n_lane, lane) in self.scratch.iter().enumerate() {
            feed.give_lane(n_lane, lane, false);
        }
    }

    fn handed_over(&mut self) {
        if std::mem::take(&mut self.holding) {
            self.pass.end();
        }
    }

    fn print(&mut self) -> u64 {
        let print = self.shared.print.load(Ordering::Acquire);
        self.taken = print;
        print
    }

    fn wrap(&self) -> Option<Wrap> {
        // Called at the top of each round: the last print's edit is cut.
        self.shared.seen.store(self.taken, Ordering::Release);
        let state = self.transport.state();
        let wrap = state
            .loop_range
            .filter(|_| state.looping)
            .map(|range| Wrap {
                start: range.start.0 as f64,
                end: range.end.0 as f64,
            })
            .filter(|wrap| wrap.end > wrap.start);
        let (start, end) = wrap.map_or((0.0, 0.0), |wrap| (wrap.start, wrap.end));
        self.shared.wrap_start.store(start.to_bits(), Ordering::Relaxed);
        self.shared.wrap_end.store(end.to_bits(), Ordering::Relaxed);
        wrap
    }
}

/// `frames` of `buffer`'s first two channels, interleaved, after `into`.
fn interleave(buffer: &AudioBuffer, frames: usize, into: &mut Vec<f32>) {
    let right = 1.min(buffer.channels().saturating_sub(1));
    for k in 0..frames.min(buffer.frames()) {
        into.push(buffer.channel(0)[k]);
        into.push(buffer.channel(right)[k]);
    }
}

/// A window's lanes, by number.
struct Lanes<'a>(&'a Feed);

impl LaneSource for Lanes<'_> {
    fn lane(&self, lane: usize) -> Option<&[f32]> {
        // The window keeps the lanes in the order the chunks gave them:
        // look there first.
        match self.0.buses.get(lane) {
            Some(found) if found.track == lane => Some(&found.samples),
            _ => self.0.lane(lane, false),
        }
    }
}

/// Where the block stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// It runs the whole graph.
    Whole,
    /// The ahead steps are the render ahead's; the block plays its window.
    Ahead,
    /// Asked back: it plays what was rendered to its end, then whole.
    Draining,
    /// Asked back with nothing to play (a locate, a stop): live steps only
    /// until they're back.
    Lost,
}

/// The block's side of Buffer Guard.
pub(crate) struct Guarded {
    pub(crate) shared: Arc<Shared>,
    pub(crate) player: Player,
    pub(crate) transport: NodeId,
    /// An engine that plays as fast as it can: a block waits for what it
    /// needs to be rendered (never on a device's thread).
    pub(crate) offline: bool,
    mode: Mode,
    /// Consecutive device frames without a single frame from the worker.
    missing: u64,
    /// A failed handoff gets one retry after a second. If the retry
    /// also runs dry within a second, stay live for this performance.
    live_until: u64,
    /// Where the next block starts on the timeline, and whether it plays.
    next: Option<(f64, bool)>,
    /// A locate under way (the transport's declick said so): device frames
    /// left until its jump has landed, run whole (the transport fades it).
    locating: u64,
}

impl Guarded {
    pub(crate) fn playing(&self) -> bool {
        self.next.is_some_and(|(_, playing)| playing)
    }

    pub(crate) fn can_sleep(&self) -> bool {
        self.mode == Mode::Whole && self.locating == 0
    }

    pub(crate) fn new(shared: Arc<Shared>, player: Player, transport: NodeId, offline: bool) -> Guarded {
        Guarded {
            shared,
            player,
            transport,
            offline,
            mode: Mode::Whole,
            missing: 0,
            live_until: 0,
            next: None,
            locating: 0,
        }
    }

    /// One device block: the graph run as Buffer Guard stands, outlet
    /// `outlet` into `out`. Real-time safe (but offline, where it waits for
    /// the render ahead).
    pub(crate) fn block(&mut self, graph: &mut GraphProcessor, block: &Block, outlet: NodeId, out: &mut AudioBuffer) {
        self.block_inner(graph, block, outlet, out);
    }

    fn block_inner(&mut self, graph: &mut GraphProcessor, block: &Block, outlet: NodeId, out: &mut AudioBuffer) {
        let frames = block.frames as usize;
        let on = self.shared.on.load(Ordering::Relaxed);
        let wanted = on && !graph.changes_waiting();
        if !on || !self.playing() {
            self.live_until = 0;
        }
        match self.mode {
            Mode::Whole => {
                // Keep the first block of a new performance whole. It
                // resets processors and can leave little of the period
                // for the worker to deliver its first block. Hand over
                // after a normal block, without delaying any sound.
                let continuing = self.next.is_some_and(|(_, playing)| playing);
                let _ = graph.process_into::<Audio>(block, outlet, out);
                self.follow(graph, block);
                if let Some((at, true)) = self.next
                    && continuing
                    && block.start >= self.live_until
                    && wanted
                    // This block can announce a locate. Handing over before
                    // it lands would advance the delay lines past the frame
                    // where the whole graph resumes.
                    && self.locating == 0
                    && graph.holds_everything()
                    && graph.has_ahead()
                    && graph.hand_over()
                {
                    if self.shared.pending_set.swap(false, Ordering::AcqRel) {
                        self.shared
                            .print
                            .store(self.shared.pending.load(Ordering::Acquire), Ordering::Release);
                    }
                    self.missing = 0;
                    self.player.restart(at, frames, 0);
                    self.mode = Mode::Ahead;
                }
            }
            Mode::Ahead | Mode::Draining => {
                if self.locating > 0 {
                    // A locate: whole through the jump, as soon as the
                    // steps are back (offline, waiting for them); until
                    // then the window, which is the old place the
                    // transport still plays until it lands.
                    self.player.hold();
                    if self.back(graph) {
                        self.player.pause();
                        self.mode = Mode::Whole;
                        let _ = graph.process_into::<Audio>(block, outlet, out);
                        self.follow(graph, block);
                        return;
                    }
                    self.mode = Mode::Draining;
                }
                // No queued audio and no worker scheduled? Render this
                // block whole. If the worker is already inside the graph,
                // drain its last publication before reclaiming the steps.
                // Never wait for it on the device thread.
                if self.mode == Mode::Ahead && (!wanted || (!self.offline && self.player.empty_at_playhead())) {
                    let _ = graph.take_back();
                    self.player.hold();
                    self.mode = Mode::Draining;
                }
                if self.mode == Mode::Draining && self.drained(graph, frames) {
                    // Played to the frame the render ahead stopped on:
                    // whole from here.
                    self.player.pause();
                    self.mode = Mode::Whole;
                    let _ = graph.process_into::<Audio>(block, outlet, out);
                    self.follow(graph, block);
                    return;
                }
                let start = self.next.map_or(0.0, |(at, _)| at);
                if self.mode == Mode::Ahead {
                    self.wait_for(frames);
                }
                let heard = self.player.window(start, frames, self.shared.wrap());
                // A worker already inside a render can miss the callback
                // even though we asked for the steps back. Draining then
                // finishes after just a block or two. Retrying immediately
                // repeats that gap without ever reaching the 50 ms limit.
                let starved = !self.offline && self.starved(heard, block);
                let short = self.mode == Mode::Draining && wanted && self.locating == 0 && heard == Heard::Took(None);
                if !self.offline && (starved || short) && block.start >= self.live_until {
                    let second = u64::from(block.rate.hz());
                    self.live_until = if self.live_until != 0 && block.start < self.live_until.saturating_add(second) {
                        u64::MAX
                    } else {
                        block.end().saturating_add(second)
                    };
                    self.shared.fallbacks.fetch_add(1, Ordering::Relaxed);
                }
                let heard = if starved {
                    // Do not drain a queue that cannot supply this place.
                    // Reclaim only unclaimed steps. A busy pass retains its
                    // steps until it finishes, just as on a lost locate.
                    Heard::Elsewhere
                } else {
                    heard
                };
                match heard {
                    Heard::Took(_) => {
                        let _ = graph.process_live_into::<Audio>(block, &Lanes(self.player.heard()), outlet, out);
                        // A partial window can prime a new course within
                        // the block. The worker still owns the steps and
                        // needs the new start before the next offline wait.
                        if self.mode == Mode::Ahead {
                            self.player.hand_over();
                        }
                    }
                    Heard::Elsewhere => {
                        // A locate: whole at once when the steps are back
                        // (the transport declicks it), else live alone
                        // until they are.
                        self.lose(graph);
                        if self.back(graph) {
                            self.mode = Mode::Whole;
                            let _ = graph.process_into::<Audio>(block, outlet, out);
                        } else {
                            let _ = graph.process_live_into::<Audio>(block, &NoLanes, outlet, out);
                        }
                    }
                }
                self.follow(graph, block);
                if self.mode == Mode::Ahead && !self.next.is_some_and(|(_, playing)| playing) {
                    self.lose(graph);
                }
            }
            Mode::Lost => {
                if self.back(graph) {
                    self.mode = Mode::Whole;
                    let _ = graph.process_into::<Audio>(block, outlet, out);
                } else {
                    let _ = graph.process_live_into::<Audio>(block, &NoLanes, outlet, out);
                }
                self.follow(graph, block);
            }
        }
    }

    /// Allow 50 ms of consecutive empty windows. Count delivered
    /// frames, not sample amplitudes: a silent track is still delivery.
    fn starved(&mut self, heard: Heard, block: &Block) -> bool {
        if heard != Heard::Took(None) {
            self.missing = 0;
            return false;
        }
        self.missing += u64::from(block.frames);
        self.missing >= u64::from(block.rate.hz()).div_ceil(20)
    }

    /// The ahead steps back: at once on a device's thread (it never
    /// waits), offline once the render under way has handed its chunk over.
    fn back(&self, graph: &mut GraphProcessor) -> bool {
        let patience = Patience::new(&self.player);
        loop {
            if graph.take_back() || !self.offline || !patience.lasts(&self.player) {
                return graph.holds_everything();
            }
            std::thread::yield_now();
        }
    }

    fn lose(&mut self, graph: &mut GraphProcessor) {
        let _ = graph.take_back();
        self.player.pause();
        self.mode = Mode::Lost;
    }

    /// Whether a held run has been played to its end: the steps are back
    /// (so every chunk rendered has been handed over: the render ahead lets
    /// them go only after) and none has the next block. Offline it waits
    /// for one or the other, so a block never runs whole early.
    fn drained(&mut self, graph: &mut GraphProcessor, frames: usize) -> bool {
        let patience = Patience::new(&self.player);
        loop {
            // Back first, then covered: a chunk handed over before the
            // steps came back is seen.
            let back = graph.take_back();
            if self.player.covers(frames) {
                return false;
            }
            if back || !self.offline || !patience.lasts(&self.player) {
                return back;
            }
            std::thread::yield_now();
        }
    }

    /// Offline: wait until the next block is rendered. Giving up early
    /// would play the block without it, and the render ahead would then go
    /// on past it, its processors a block behind the rest for the run.
    fn wait_for(&mut self, frames: usize) {
        if !self.offline {
            return;
        }
        let patience = Patience::new(&self.player);
        let taken = |shared: &Shared| shared.seen.load(Ordering::Acquire) == shared.print.load(Ordering::Acquire);
        while !(taken(&self.shared) && self.player.ready(frames)) && patience.lasts(&self.player) {
            std::thread::yield_now();
        }
    }

    /// Where the transport put the block it just ran, so where the next
    /// one starts: its last timeline event, on.
    pub(crate) fn follow(&mut self, graph: &GraphProcessor, block: &Block) {
        // A locate starting: the transport lands a declick on, on its
        // target a declick on. Rendering ahead, the render ahead is told
        // (the new place rendered from the landing, heard from the landing
        // plus the graph's latency); else, or refused, the steps come back
        // and the block runs whole through it.
        self.locating = self.locating.saturating_sub(u64::from(block.frames));
        // A play fade also arrives here, with playing=false. It has no
        // second position to land on and must never recall the ahead pass.
        let declick = graph
            .output::<Timeline>(self.transport, 1)
            .and_then(|events| events.iter().find(|event| event.playing).copied());
        if let Some(event) = declick {
            let declick = transport::DECLICK_FRAMES;
            let landing = block.start + u64::from(event.offset) + declick;
            let to = event.position.0 as f64 + declick as f64;
            let played = self.player.played();
            let frame = (played + landing).checked_sub(block.end());
            let foreseen =
                self.mode == Mode::Ahead && frame.is_some_and(|frame| self.player.jump(frame, to, frame + u64::from(graph.latency())));
            if !foreseen {
                self.locating = u64::from(event.offset) + declick + u64::from(block.frames);
            }
        }
        let Some(events) = graph.output::<Timeline>(self.transport, 0) else {
            return;
        };
        if let Some(last) = events.iter().rfind(|event| event.offset < block.frames) {
            let moved = if last.playing { u64::from(block.frames - last.offset) } else { 0 };
            // A block ending on the loop's end: the next starts at its start.
            self.next = Some((Wrap::advanced(self.shared.wrap(), last.position.0 as f64, moved), last.playing));
        }
    }
}

/// No lanes: silence where the tracks ahead would be.
struct NoLanes;

impl LaneSource for NoLanes {
    fn lane(&self, _: usize) -> Option<&[f32]> {
        None
    }
}

#[cfg(test)]
mod starvation {
    use super::*;
    use processor::{Format, Inputs, Outputs, Port, Processor};

    struct Ramp(u32);

    impl Processor for Ramp {
        fn name(&self) -> &'static str {
            "ramp"
        }

        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::output::<Audio>("out")];
            PORTS
        }

        fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            let out = outputs.get_mut::<Audio>(0).unwrap();
            for sample in &mut out.channel_mut(0)[..block.frames as usize] {
                self.0 += 1;
                *sample = self.0 as f32;
            }
        }
    }

    #[test]
    fn a_starved_guard_leaves_the_callback_the_unclaimed_work_and_allocates_nothing() {
        without_worker(false, false);
    }

    #[test]
    fn a_pending_locate_without_delivery_falls_back_to_live_after_50_ms() {
        without_worker(true, false);
    }

    #[test]
    fn two_short_misses_leave_the_rest_of_the_performance_live() {
        without_worker(false, true);
    }

    fn without_worker(locating: bool, late: bool) {
        let format = Format {
            max_frames: 128,
            channels: 2,
            events: 8,
        };
        let (mut control, mut graph) = graph_engine::graph(format, 8);
        let source = control.add(Ramp(0)).unwrap();
        let outlet = control.add_outlet::<Audio>().unwrap();
        control.connect(source, "out", outlet, "in").unwrap();
        control.set_ahead(source, true).unwrap();
        control.commit().unwrap();

        let shared = Arc::new(Shared::default());
        shared.on.store(true, Ordering::Relaxed);
        let counters = Arc::new(render_ahead_player::Counters::default());
        // No thread consumes the ring. The device must never wait or
        // lose a sample, including on successive attempts to hand over.
        let (player, _rings) = Player::new(Arc::default(), counters.clone(), 128, 16);
        let mut guard = Guarded::new(shared, player, outlet, false);
        let mut out = AudioBuffer::new(2, 128);
        if late {
            let mut worker = graph.ahead_pass(0);
            let mut claims = Vec::new();
            for k in 0..1200 {
                let block = Block::new(k * 128, 128, time::SampleRate::constant(48000));
                guard.next = Some((block.start as f64, k != 1100));
                let busy = guard.mode == Mode::Ahead;
                if busy {
                    // Take the steps just before the callback and release
                    // just after it, without a single 50 ms stall.
                    assert!(worker.begin());
                    claims.push(k);
                }
                architect::rt::assert_no_alloc(|| guard.block(&mut graph, &block, outlet, &mut out));
                if busy {
                    worker.end();
                } else {
                    assert!(out.channel(0).iter().all(|sample| *sample > 0.));
                }
            }
            // One retry, then a new attempt only after stop and play.
            assert_eq!(claims, [2, 379, 1102]);
            assert_eq!(guard.shared.fallbacks.load(Ordering::Relaxed), 3);
            return;
        }
        if locating {
            // The private fill of a long latency line normally prevents
            // immediate reclaim. No worker ever supplies a single chunk.
            // Consume the graph commit before handing the steps over.
            let rate = time::SampleRate::constant(48000);
            guard.block(&mut graph, &Block::new(0, 128, rate), outlet, &mut out);
            guard.next = Some((128., true));
            guard.block(&mut graph, &Block::new(128, 128, rate), outlet, &mut out);
            assert_eq!(guard.mode, Mode::Ahead);
            assert!(guard.player.jump(128, 96_000., 48_000));
            for k in 1..=25 {
                let block = Block::new((k + 1) * 128, 128, rate);
                guard.next = Some((block.start as f64, true));
                architect::rt::assert_no_alloc(|| guard.block(&mut graph, &block, outlet, &mut out));
                if k < 19 {
                    assert_eq!(guard.mode, Mode::Ahead);
                } else {
                    assert_eq!(guard.mode, Mode::Whole);
                    assert!(out.channel(0).iter().all(|sample| *sample > 0.));
                }
            }
            assert_eq!(guard.shared.fallbacks.load(Ordering::Relaxed), 1);
            return;
        }
        let mut handed = 0;
        for k in 0..400 {
            let block = Block::new(k * 128, 128, time::SampleRate::constant(48000));
            guard.next = Some((block.start as f64, true));
            architect::rt::assert_no_alloc(|| guard.block(&mut graph, &block, outlet, &mut out));
            handed += usize::from(guard.mode == Mode::Ahead);
            for (j, &sample) in out.channel(0).iter().enumerate() {
                assert_eq!(sample, (block.start + j as u64 + 1) as f32);
            }
        }
        assert!(handed > 0);
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 0);
    }
}
