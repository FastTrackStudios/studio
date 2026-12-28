//! Runs a graph of `dyn` processors whose ports carry typed media: each
//! processor after everything that feeds it, each one timed, and parallel
//! paths delayed so that they arrive together.
//!
//! Two halves, made together by [`graph`]:
//!
//! - **[`GraphController`]**, on the control side. Add and remove
//!   processors, connect and disconnect ports. Every connection is checked
//!   as it's made and a bad one is refused with a [`GraphError`]: two kinds
//!   of media, a loop, a second source into an input that can't merge.
//!   [`commit`](GraphController::commit) works out the order and the delays
//!   and hands the result over. Everything is allocated here.
//! - **[`GraphProcessor`]**, on the real-time thread. Once per block it
//!   takes any change waiting for it, then runs every processor: fills its
//!   inputs from what feeds them (summed or merged, delayed where the plan
//!   says), times one `process` call, and moves on. It never allocates,
//!   frees, locks or waits.
//!
//! A change crosses as one boxed value in a queue: the new processors, the
//! slots of the removed ones, and the new schedule. The real-time side swaps
//! them in and sends the box straight back, now holding the old schedule and
//! the removed processors, and the controller drops it. So memory is only
//! ever freed on the control side.
//!
//! The graph knows no media kind. A port's buffer is made, cleared, merged
//! and delayed through the [`processor::Kind`] the processor declared.

mod audio_line;
mod batch;
mod event_line;
mod export;
mod pool;
mod pump;
pub use pump::Pumped;

pub use pool::{HOT, OFFLINE_WATCH, WorkerPriority, WorkerReading, Workers, workers_for_this_machine};
#[cfg(test)]
mod ahead_tests;
mod compile;
mod outlet;

use std::{
    cell::UnsafeCell,
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use architect::rt::{self, BlockRecorder, BlockStats, Meter};
use audio::Audio;
use event_line::EventLine;
use graph::{Description, GraphError, NodeId, TooLong};
use processor::{Direction, Format, Inputs, Kind, Media, Outputs, Port, PortBuffer, Processor};
use telemetry::metric;
use time::Block;

pub use outlet::Outlet;

/// How many committed changes may wait for the real-time side at once.
/// More means the real-time side isn't running, and
/// [`commit`](GraphController::commit) says [`GraphError::Busy`].
pub const CHANGES_IN_FLIGHT: usize = 8;

/// One processor's meter, and which processor it is (`None` for the meters
/// that aren't a processor's: the whole graph, and how late it was woken).
#[derive(Clone)]
pub struct NodeMeter {
    pub node: Option<NodeId>,
    pub meter: Meter,
}

/// Make a graph of at most `capacity` processors, with buffers sized by
/// `format`: the controller for everyone, the processor for the real-time
/// thread.
/// Each node's depth, nodes in the order they run (each after every node
/// feeding it), given as the node and the nodes feeding it: 0 for one
/// nothing feeds, else one past the deepest node feeding it. The nodes of
/// one depth read only what shallower ones wrote, so they run side by side
/// ([`graph_with_workers`]). A source not among the nodes before is left
/// out (a link from a node removed).
pub fn depths_of<N, F>(nodes: impl IntoIterator<Item = (N, F)>) -> Vec<usize>
where
    N: Eq + core::hash::Hash,
    F: IntoIterator<Item = N>,
{
    let mut depth_of: HashMap<N, usize> = HashMap::new();
    let mut depths = Vec::new();
    for (node, fed) in nodes {
        let depth = fed
            .into_iter()
            .filter_map(|from| depth_of.get(&from))
            .map(|d| d + 1)
            .max()
            .unwrap_or(0);
        depth_of.insert(node, depth);
        depths.push(depth);
    }
    depths
}

pub fn graph(format: Format, capacity: usize) -> (GraphController, GraphProcessor) {
    graph_with_workers(format, capacity, 0)
}

/// [`graph`], its independent processors run on `workers` threads besides
/// the real-time one ([`pool`]; 0: everything on the real-time thread, in
/// schedule order). [`workers_for_this_machine`] says how many suit this
/// machine.
pub fn graph_with_workers(format: Format, capacity: usize, workers: usize) -> (GraphController, GraphProcessor) {
    let pool = pool::Pool::new(workers);
    let (updates, take_updates) = rtrb::RingBuffer::new(CHANGES_IN_FLIGHT);
    let (returns, give_back) = rt::give_back(CHANGES_IN_FLIGHT);
    let (thread_meter, thread) = rt::block_meter("graph");
    let (late_meter, late) = rt::block_meter("wake-up lateness");
    let controller = GraphController {
        event_block_frames: format.max_frames.max(1),
        timeline_drops: Arc::new(AtomicU64::new(0)),
        format,
        nodes: BTreeMap::new(),
        edges: Vec::new(),
        staged: Vec::new(),
        removed: Vec::new(),
        free: (0..capacity as u32).rev().collect(),
        generations: vec![0; capacity],
        grown: None,
        running: HashMap::new(),
        placed: HashMap::new(),
        regranted: Vec::new(),
        order: Vec::new(),
        latency: 0,
        updates,
        returns,
        thread: thread_meter,
        late: late_meter,
        reported: HashMap::new(),
        workers: pool.handle(),
        export: false,
        held_gate: None,
        released_gate: None,
    };
    let processor = GraphProcessor {
        transition: MonitorTransition {
            channels: (0..usize::from(format.channels)).map(|_| MonitorChannel::default()).collect(),
            ..Default::default()
        },
        max_frames: format.max_frames,
        core: Arc::new(Core {
            slots: UnsafeCell::new((0..capacity).map(|_| UnsafeCell::new(None)).collect()),
            schedule: UnsafeCell::new(Schedule::default()),
            owner: AtomicBool::new(false),
            rendering: AtomicBool::new(false),
            generation: AtomicU64::new(0),
        }),
        updates: take_updates,
        returns: give_back,
        thread,
        late,
        applied: 0,
        pool,
        held: false,
        format,
    };
    (controller, processor)
}

// ── what crosses ────────────────────────────────────────────────────────

/// A processor and its ports' buffers, owned by the real-time side once
/// it's committed.
struct Node {
    id: NodeId,
    processor: Box<dyn Processor>,
    inputs: Vec<PortBuffer>,
    outputs: Vec<PortBuffer>,
    recorder: BlockRecorder,
}

/// What the real-time side runs: one step per processor, in order.
#[derive(Default)]
struct Schedule {
    order: Vec<NodeId>,
    export: Option<export::Plan>,
    hardware: Vec<(NodeId, DeviceOutput)>,
    monitor_generation: u64,
    steps: Vec<UnsafeCell<Step>>,
    latency: u32,
    /// The steps by depth (one past the deepest step feeding it), each
    /// depth's in schedule order: what can run side by side ([`pool`]).
    depths: Vec<Vec<usize>>,
    /// The connections from a node rendered ahead into a live one: run by
    /// the ahead pass into its lanes, or, the graph run whole, into the
    /// live node's input as any connection is.
    feeds: Vec<UnsafeCell<FeedLink>>,
    /// How many lanes the feeds sum into: one per live input fed from
    /// ahead.
    lanes: usize,
    /// The live nodes' outputs the ahead pass is handed instead (the
    /// transport's timeline: [`GraphController::set_substitute`]).
    subs: Vec<Sub>,
    /// The live steps and the ahead ones, each in schedule order, and the
    /// live ones by depth.
    live: Vec<usize>,
    ahead: Vec<usize>,
    live_depths: Vec<Vec<usize>>,
    ahead_depths: Vec<Vec<usize>>,
    /// Ranks in the ahead plan refer to the ahead subset. Map them back
    /// to the steps in the shared schedule before publishing it.
    ahead_plan: export::Plan,
    ahead_order: Vec<usize>,
}

// SAFETY: a schedule is read by the real-time thread and the ahead pass at
// once only while the ahead pass holds its steps ([`Core`]): each then
// touches only its own steps (`live` or `ahead`) and the feeds (the ahead
// pass's alone), through their cells; nothing changes its shape meanwhile.
unsafe impl Sync for Schedule {}

struct Step {
    slot: usize,
    /// Every connection into this processor, in the order they were made
    /// (but the feeds).
    links: Vec<Link>,
    /// Its connections from nodes rendered ahead (indices into the
    /// schedule's feeds), and the lanes they sum into, by input.
    feeds: Vec<usize>,
    lanes: Vec<(usize, usize)>,
}

/// A connection from a node rendered ahead into a live node's input, and
/// the lane it sums into there.
struct FeedLink {
    link: Link,
    lane: usize,
}

/// A live node's output the ahead pass is handed in its place.
struct Sub {
    slot: usize,
    output: usize,
    kind: Kind,
}

/// Where a connection sits in a schedule: a step's, or a feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkAt {
    Step(usize, usize),
    Feed(usize),
}

struct Link {
    from: usize,
    output: usize,
    input: usize,
    /// Into a node rendered ahead from a live one: the ahead pass reads
    /// its substitute `n` instead.
    sub: Option<usize>,
    delay: Option<Delayed>,
    /// Where the same delayed connection was in the schedule this one
    /// replaces, so what's in flight in its delay carries over.
    carry: Option<LinkAt>,
    /// The same connection at another delay: what its line still holds is
    /// moved into this one, so the path jumps by the difference and no more.
    transfer: Option<LinkAt>,
    /// A sound connection's delay, in place of `delay`: one that changes
    /// fades as the old engine's did ([`audio_line`]), never a cut.
    audio: Option<audio_line::AudioLine>,
    /// Whether it has run a block: a change fades only on a connection
    /// that has played (one the graph hasn't run since starts at its delay,
    /// as the old engine's primed render did).
    ran: bool,
}

struct Delayed {
    line: EventLine,
    /// The source, copied so it can be delayed without changing it for its
    /// other listeners.
    scratch: PortBuffer,
}

/// One committed change. It goes to the real-time side and comes back
/// holding what it replaced, to be dropped on the control side.
struct Update {
    /// A larger table of slots, made here, empty: the real-time side moves
    /// every processor into it and sends the old one back.
    slots: Option<Vec<UnsafeCell<Option<Node>>>>,
    removals: Vec<(usize, Option<Node>)>,
    inserts: Vec<(usize, Option<Node>)>,
    schedule: Schedule,
    /// The latency compensated for each processor from this update's first
    /// block, by slot: every processor added, and every one whose latency
    /// changed ([`GraphController::set_latency`]).
    grants: Vec<(usize, u32)>,
    /// Held ([`GraphController::commit_held`]): taken on the first block
    /// starting at or after the frame this says ([`HELD`] until released),
    /// and every update after it waits behind it.
    gate: Option<Arc<AtomicU64>>,
}

/// A held update's frame until it's released: never.
pub const HELD: u64 = u64::MAX;

// ── the control side ────────────────────────────────────────────────────

// When an input appears or disappears, taper just the change in its
// contribution. Playback and the first block of a new device stay intact.
#[derive(Default)]
struct MonitorTransition {
    started: bool,
    channels: Vec<MonitorChannel>,
}

#[derive(Default)]
struct MonitorChannel {
    previous: Option<u64>,
    current: Option<u64>,
    first: f32,
    last: f32,
    held: f32,
    offset: f32,
    remaining: u32,
}

impl MonitorTransition {
    fn active(&self) -> bool {
        self.channels.iter().any(|c| c.previous.is_some() || c.remaining != 0)
    }

    fn observe(&mut self, channel: usize, generation: u64, first: f32, last: f32) {
        if let Some(c) = self.channels.get_mut(channel) {
            c.current = Some(generation);
            c.first += first;
            c.last += last;
        }
    }

    fn finish(&mut self, out: &mut audio::AudioBuffer, frames: u32) {
        const FADE: u32 = 64;
        let n = (frames as usize).min(out.frames());
        if n == 0 {
            return;
        }
        for (c, output) in self.channels.iter_mut().zip(out.channels_mut()) {
            if self.started && c.current != c.previous {
                c.offset = c.held - c.first;
                c.remaining = FADE;
            }
            c.held = c.last;
            for (i, sample) in output[..n.min(c.remaining as usize)].iter_mut().enumerate() {
                let adjustment = c.offset * (c.remaining as f32 / FADE as f32);
                *sample += adjustment;
                if i + 1 == n {
                    c.held += adjustment;
                }
                c.remaining -= 1;
            }
            c.previous = c.current.take();
            c.first = 0.;
            c.last = 0.;
        }
        self.started = true;
    }
}

#[derive(Clone, Copy)]
struct DeviceOutput {
    monitor: bool,
    start: usize,
    count: usize,
    gain: f32,
}

struct NodeInfo {
    hardware: Option<DeviceOutput>,
    ports: Vec<Port>,
    latency: u32,
    outlet: bool,
    meter: Meter,
    /// Asked to be rendered ahead ([`GraphController::set_ahead`]).
    ahead: bool,
    /// Its outputs are handed to the ahead pass in its place.
    substitute: bool,
    /// Its processor must run on the device's block
    /// ([`Processor::never_ahead`]).
    never_ahead: bool,
    /// Parked ([`GraphController::park`]): not run, nor its connections.
    parked: bool,
    /// Resting ([`GraphController::rest`]): as parked, its latency counted.
    resting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Edge {
    from: NodeId,
    output: usize,
    to: NodeId,
    input: usize,
}

/// The control half: changes the graph and hands each change to the
/// real-time side. Owned by one place (the engine's command handler); every
/// change is checked as it's made.
pub struct GraphController {
    format: Format,
    event_block_frames: u32,
    timeline_drops: Arc<AtomicU64>,
    nodes: BTreeMap<NodeId, NodeInfo>,
    edges: Vec<Edge>,
    /// Added since the last commit.
    staged: Vec<Node>,
    /// Removed since the last commit.
    removed: Vec<NodeId>,
    free: Vec<u32>,
    generations: Vec<u32>,
    /// The table of slots grew to this many since the last commit.
    grown: Option<usize>,
    /// The delayed connections in the schedule last sent, and where.
    running: HashMap<(Edge, u32), LinkAt>,
    /// Each connection's place and delay in the running schedule.
    placed: HashMap<Edge, (LinkAt, u32)>,
    /// Processors whose latency changed since the last commit.
    regranted: Vec<NodeId>,
    order: Vec<NodeId>,
    latency: u32,
    updates: rtrb::Producer<Box<Update>>,
    /// Changes in flight, and what comes back from them to be dropped here.
    returns: rt::Collector<Box<Update>>,
    thread: Meter,
    late: Meter,
    reported: HashMap<Option<NodeId>, BlockStats>,
    workers: pool::Workers,
    export: bool,
    /// The gate of the held commit not yet released, if one is.
    held_gate: Option<Arc<AtomicU64>>,
    /// The gate last released.
    released_gate: Option<Arc<AtomicU64>>,
}

impl GraphController {
    /// Timeline events lost in compensation since the graph was made.
    pub fn timeline_drops(&self) -> u64 {
        self.timeline_drops.load(Ordering::Relaxed)
    }

    /// Size new event delay lines for the device cadence even when the
    /// ahead pass uses a longer block. Set before the first commit.
    pub fn set_event_block_frames(&mut self, frames: u32) {
        self.event_block_frames = frames.max(1);
    }

    /// Schedule whole offline blocks by dependency from the next commit.
    pub fn for_export(&mut self) {
        self.export = true;
    }

    /// Add a processor. It runs from the next [`commit`](Self::commit).
    pub fn add(&mut self, processor: impl Processor + 'static) -> Result<NodeId, GraphError> {
        self.insert(Box::new(processor), false)
    }

    /// [`add`](Self::add), for a processor already boxed (one made by a
    /// registry, say).
    pub fn add_boxed(&mut self, processor: Box<dyn Processor>) -> Result<NodeId, GraphError> {
        self.insert(processor, false)
    }

    /// Add one of the graph's outputs for media `M`: whatever is connected
    /// to its `in` comes out of its `out`, aligned with every other outlet.
    pub fn add_outlet<M: Media>(&mut self) -> Result<NodeId, GraphError> {
        self.insert(Box::new(Outlet::<M>::default()), true)
    }

    /// A live outlet mapped to one physical channel or a pair. Its
    /// destination changes atomically with the schedule that feeds it.
    pub fn add_device_output(&mut self, start: u32, count: u32, gain: f32) -> Result<NodeId, GraphError> {
        self.physical_output(start, count, gain, true)
    }

    /// A single monitor path, summed at the device after compensated playback.
    /// Give each dry path and wet return its own output. Joining them earlier
    /// would make the shortest path wait for the longest one.
    pub fn add_monitor_output(&mut self, start: u32, count: u32, gain: f32) -> Result<NodeId, GraphError> {
        self.physical_output(start, count, gain, false)
    }

    fn physical_output(&mut self, start: u32, count: u32, gain: f32, aligned: bool) -> Result<NodeId, GraphError> {
        let id = self.insert(Box::new(Outlet::<Audio>::default()), aligned)?;
        self.nodes.get_mut(&id).expect("just added").never_ahead = true;
        self.nodes.get_mut(&id).expect("just added").hardware = Some(DeviceOutput {
            monitor: !aligned,
            start: start as usize,
            count: count as usize,
            gain,
        });
        Ok(id)
    }

    /// Add `processor` aligned with every outlet, as an outlet is: what
    /// reaches it is delayed as the graph's outputs are, so it hears its
    /// place in time with them (a tap a render reads beside the master: a
    /// stem, in time with the mix, whatever latency sits after it).
    pub fn add_aligned(&mut self, processor: Box<dyn Processor>) -> Result<NodeId, GraphError> {
        self.insert(processor, true)
    }

    /// Back newly armed ports with writable pages while they still
    /// belong to the controller. Never run an effect or move a clock.
    /// Stop after 8 MiB even on a very large simultaneous arm.
    pub fn prepare_live_ports(&mut self) {
        let mut left = 8 * 1024 * 1024;
        // Inputs and their monitor chains were usually staged last.
        for node in self.staged.iter_mut().rev() {
            for port in node.inputs.iter_mut().chain(&mut node.outputs) {
                if let Some(audio) = port.get_mut::<Audio>() {
                    for channel in audio.channels_mut() {
                        for page in channel.chunks_mut(4096 / size_of::<f32>()) {
                            if left < 4096 {
                                return;
                            }
                            left -= 4096;
                            // A slice can straddle two OS pages.
                            page[0] = core::hint::black_box(page[0]);
                            let end = page.len() - 1;
                            page[end] = core::hint::black_box(page[end]);
                        }
                    }
                } else if let Some(events) = port.get_mut::<transport::Timeline>() {
                    let count = self.format.events.min(64) as usize;
                    let bytes = count * size_of::<transport::TimelineEvent>();
                    if bytes > left {
                        return;
                    }
                    left -= bytes;
                    for _ in 0..count {
                        events.push(transport::TimelineEvent::default());
                    }
                    core::hint::black_box(events.as_slice());
                    events.clear();
                }
            }
        }
    }

    fn insert(&mut self, processor: Box<dyn Processor>, outlet: bool) -> Result<NodeId, GraphError> {
        if self.free.is_empty() {
            self.grow()?;
        }
        let capacity = self.generations.len();
        let slot = self.free.pop().ok_or(GraphError::Full { capacity })?;
        let generation = self.generations.get_mut(slot as usize).map(|generation| {
            *generation += 1;
            *generation
        });
        let id = NodeId::new(slot, generation.expect("a free slot is one the graph was made with"));
        let ports = processor.ports().to_vec();
        let latency = processor.latency();
        let never_ahead = processor.never_ahead();
        let (meter, recorder) = rt::block_meter(processor.name());
        recorder.set_latency(latency);
        let buffers = |direction| {
            ports
                .iter()
                .filter(|port| port.direction == direction)
                .map(|port| PortBuffer::new(port.kind, &self.format))
                .collect()
        };
        let node = Node {
            id,
            inputs: buffers(Direction::Input),
            outputs: buffers(Direction::Output),
            processor,
            recorder,
        };
        self.nodes.insert(
            id,
            NodeInfo {
                hardware: None,
                ports,
                latency,
                outlet,
                meter,
                ahead: false,
                substitute: false,
                never_ahead,
                parked: false,
                resting: false,
            },
        );
        self.staged.push(node);
        Ok(id)
    }

    /// Room for as many processors again (64 at least): the larger table
    /// of slots goes to the real-time side with the next commit, which
    /// moves every processor into it (nothing allocated there) and sends
    /// the old one back to be dropped here. A project is never too big for
    /// its graph.
    fn grow(&mut self) -> Result<(), GraphError> {
        let old = self.generations.len();
        let new = (old * 2).max(64).min(u32::MAX as usize);
        if new <= old {
            return Err(GraphError::Full { capacity: old });
        }
        self.generations.resize(new, 0);
        self.free.extend((old as u32..new as u32).rev());
        self.grown = Some(new);
        Ok(())
    }

    /// How many processors the graph has room for now.
    pub fn capacity(&self) -> usize {
        self.generations.len()
    }

    /// Remove a processor and its connections. It stops at the next commit.
    /// Processor `id`'s latency is now `frames` (its controller said so).
    /// The next [`commit`](Self::commit) compensates it: from the block that
    /// commit takes effect, the processor is told ([`Processor::compensate`])
    /// and every path around it is delayed to match, on the same frame.
    pub fn set_latency(&mut self, id: NodeId, frames: u32) -> Result<(), GraphError> {
        let info = self.nodes.get_mut(&id).ok_or(GraphError::UnknownNode(id))?;
        if info.latency != frames {
            info.latency = frames;
            if !self.regranted.contains(&id) {
                self.regranted.push(id);
            }
        }
        Ok(())
    }

    /// Processor `id` rendered ahead of the playhead (`true`) or with the
    /// device's block (`false`, as every node starts), from the next
    /// commit. Asked, not promised: a node fed by a live one (but a
    /// substitute's outputs) is live, and so is one that feeds a live node
    /// anything but sound ([`Self::is_ahead`]). An outlet read after each
    /// device block must not be asked: what reads it is the caller's to
    /// know (a MIDI outlet nothing plays out may be ahead with its track).
    pub fn set_ahead(&mut self, id: NodeId, ahead: bool) -> Result<(), GraphError> {
        self.nodes.get_mut(&id).ok_or(GraphError::UnknownNode(id))?.ahead = ahead;
        Ok(())
    }

    /// Live processor `id`'s outputs are handed to the ahead pass in its
    /// place (the transport's timeline: the ahead pass is told where each
    /// of its blocks is), so the nodes it feeds can still be rendered
    /// ahead.
    pub fn set_substitute(&mut self, id: NodeId) -> Result<(), GraphError> {
        self.nodes.get_mut(&id).ok_or(GraphError::UnknownNode(id))?.substitute = true;
        Ok(())
    }

    /// Park processor `id` (or take it out of the park) from the next
    /// commit: parked, it isn't run, and nor is any connection to or from
    /// it; it keeps its slot and its state, and runs on as the same instance
    /// when it's taken out. For a setlist song's players, made ready ahead
    /// and not yet heard (a meter, a MIDI out: a node feeding no outlet that
    /// must run all the same, so nothing is parked by the shape of the graph).
    pub fn park(&mut self, id: NodeId, parked: bool) -> Result<(), GraphError> {
        self.nodes.get_mut(&id).ok_or(GraphError::UnknownNode(id))?.parked = parked;
        Ok(())
    }

    /// Rest processor `id` (or wake it) from the next commit: as
    /// [parked](Self::park), but the graph is still aligned as if it ran.
    /// For an effect nobody hears for now (its track muted): what is heard
    /// stays where it was when it goes to rest, and when it wakes.
    pub fn rest(&mut self, id: NodeId, resting: bool) -> Result<(), GraphError> {
        self.nodes.get_mut(&id).ok_or(GraphError::UnknownNode(id))?.resting = resting;
        Ok(())
    }

    /// Whether node `id` runs as the next commit will have it.
    fn runs(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|info| !info.parked && !info.resting)
    }

    /// Whether node `id` is parked as the next commit will have it.
    pub fn is_parked(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|info| info.parked)
    }

    /// Whether node `id` is rendered ahead as the next commit will have it.
    pub fn is_ahead(&self, id: NodeId) -> bool {
        self.sides().get(&id).copied().unwrap_or(false)
    }

    /// Each node's side: ahead if asked, but one whose processor says it
    /// never may be ([`Processor::never_ahead`]), any fed by a live node (a
    /// substitute's outputs aside), and any feeding a live node anything
    /// but sound.
    fn sides(&self) -> HashMap<NodeId, bool> {
        let mut ahead: HashMap<NodeId, bool> = self
            .nodes
            .iter()
            .map(|(id, info)| (*id, info.ahead && !info.substitute && !info.never_ahead))
            .collect();
        loop {
            let mut changed = false;
            // A connection of a node that doesn't run decides nothing.
            for edge in self.edges.iter().filter(|edge| self.runs(edge.from) && self.runs(edge.to)) {
                let (from, to) = (ahead[&edge.from], ahead[&edge.to]);
                if !from && to && !self.nodes[&edge.from].substitute {
                    ahead.insert(edge.to, false);
                    changed = true;
                } else if from && !to && self.kind(edge) != Some(Kind::of::<Audio>()) {
                    ahead.insert(edge.from, false);
                    changed = true;
                }
            }
            if !changed {
                return ahead;
            }
        }
    }

    /// The latency the graph compensates for processor `id`.
    pub fn latency_of(&self, id: NodeId) -> Option<u32> {
        self.nodes.get(&id).map(|info| info.latency)
    }

    pub fn remove(&mut self, id: NodeId) -> Result<(), GraphError> {
        self.nodes.remove(&id).ok_or(GraphError::UnknownNode(id))?;
        self.edges.retain(|edge| edge.from != id && edge.to != id);
        self.reported.remove(&Some(id));
        match self.staged.iter().position(|node| node.id == id) {
            Some(n) => {
                self.staged.swap_remove(n);
                self.free.push(id.slot());
            }
            None => self.removed.push(id),
        }
        Ok(())
    }

    /// Connect output `output` of `from` to input `input` of `to`. Refused,
    /// with nothing changed, if the ports carry different media, if it would
    /// make a loop, or if `input` already has a source and its media can't
    /// be merged.
    pub fn connect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError> {
        let (edge, kind) = self.edge(from, output, to, input)?;
        if self.edges.contains(&edge) {
            return Err(GraphError::AlreadyConnected);
        }
        if !kind.fan_in() && self.edges.iter().any(|other| other.to == to && other.input == edge.input) {
            return Err(GraphError::FanIn { media: kind.name() });
        }
        let pairs: Vec<(NodeId, NodeId)> = self.edges.iter().map(|edge| (edge.from, edge.to)).collect();
        if compile::reaches(&pairs, to, from) {
            return Err(GraphError::Loop);
        }
        self.edges.push(edge);
        Ok(())
    }

    pub fn disconnect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError> {
        let (edge, _) = self.edge(from, output, to, input)?;
        let n = self.edges.iter().position(|other| *other == edge).ok_or(GraphError::NotConnected)?;
        self.edges.remove(n);
        Ok(())
    }

    fn edge(&self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(Edge, Kind), GraphError> {
        let (output, from_port) = self.port(from, output, Direction::Output)?;
        let (input, to_port) = self.port(to, input, Direction::Input)?;
        from_port.can_feed(&to_port)?;
        Ok((Edge { from, output, to, input }, from_port.kind))
    }

    /// Port `name` of `node`, facing `direction`, and its number among those.
    fn port(&self, node: NodeId, name: &str, direction: Direction) -> Result<(usize, Port), GraphError> {
        let info = self.nodes.get(&node).ok_or(GraphError::UnknownNode(node))?;
        info.ports
            .iter()
            .filter(|port| port.direction == direction)
            .enumerate()
            .find(|(_, port)| port.name == name)
            .map(|(n, port)| (n, *port))
            .ok_or_else(|| GraphError::UnknownPort {
                node,
                port: name.to_string(),
                direction,
            })
    }

    /// Work out the order and the delays, and hand the graph as it now
    /// stands to the real-time side, which takes it at its next block.
    pub fn commit(&mut self) -> Result<(), GraphError> {
        self.commit_gated(None)
    }

    /// [`commit`](Self::commit), held: the real-time side has it, but takes
    /// it only once [`release_at`](Self::release_at) says from which frame,
    /// on the first block starting there or after (the frame a locate lands
    /// on, so the graph and the playhead change on one block). Commits after
    /// it wait behind it.
    pub fn commit_held(&mut self) -> Result<(), GraphError> {
        let gate = Arc::new(AtomicU64::new(HELD));
        self.commit_gated(Some(gate.clone()))?;
        // One held before it, never released: taken now, or it and all after
        // it would wait for good.
        if let Some(before) = self.held_gate.replace(gate) {
            before.store(0, Ordering::Release);
        }
        Ok(())
    }

    /// Whether a held commit waits to be released.
    pub fn is_holding(&self) -> bool {
        self.held_gate.is_some()
    }

    /// The held commit taken on the first block starting at or after
    /// `frame` (0: the next block). Nothing when none is held.
    pub fn release_at(&mut self, frame: u64) {
        if let Some(gate) = self.held_gate.take() {
            // One released before for later is in its way.
            self.release_sooner(frame);
            gate.store(frame.min(HELD - 1), Ordering::Release);
            self.released_gate = Some(gate);
        }
    }

    /// The commit last released, if it's still to be taken, taken at
    /// `frame` when that is sooner.
    pub fn release_sooner(&mut self, frame: u64) {
        if let Some(gate) = &self.released_gate {
            gate.fetch_min(frame, Ordering::AcqRel);
        }
    }

    /// Playback compensation of the staged graph, before choosing monitor routes.
    pub fn planned_latency(&self) -> u32 {
        self.alignment().0.latency
    }

    fn alignment(&self) -> (compile::Plan<NodeId>, Vec<Edge>) {
        // What the graph is aligned by: every node not parked, and the
        // connections between them. What runs: those not resting.
        let nodes: Vec<compile::Node<NodeId>> = self
            .nodes
            .iter()
            .filter(|(_, info)| !info.parked)
            .map(|(id, info)| compile::Node {
                id: *id,
                latency: info.latency,
                outlet: info.outlet,
            })
            .collect();
        let parked = |id: &NodeId| self.nodes.get(id).is_some_and(|info| info.parked);
        let aligned: Vec<Edge> = self
            .edges
            .iter()
            .filter(|edge| !parked(&edge.from) && !parked(&edge.to))
            .copied()
            .collect();
        let pairs: Vec<(NodeId, NodeId)> = aligned.iter().map(|edge| (edge.from, edge.to)).collect();
        let plan = compile::plan(&nodes, &pairs);
        (plan, aligned)
    }

    fn commit_gated(&mut self, gate: Option<Arc<AtomicU64>>) -> Result<(), GraphError> {
        self.returns
            .reserve()
            .map_err(|busy| GraphError::Busy { pending: busy.in_flight })?;
        let (mut plan, aligned) = self.alignment();
        plan.order.retain(|id| self.runs(*id));
        let (edges, delays): (Vec<Edge>, Vec<u32>) = aligned
            .into_iter()
            .zip(plan.delays)
            .filter(|(edge, _)| self.runs(edge.from) && self.runs(edge.to))
            .unzip();

        let sides = self.sides();
        let mut running = HashMap::new();
        let mut placed = HashMap::new();
        let mut steps: Vec<Step> = Vec::with_capacity(plan.order.len());
        let mut feeds: Vec<FeedLink> = Vec::new();
        let mut subs: Vec<Sub> = Vec::new();
        let mut lanes: HashMap<(usize, usize), usize> = HashMap::new();
        let mut ahead_steps: Vec<bool> = Vec::with_capacity(plan.order.len());
        for (s, id) in plan.order.iter().enumerate() {
            let to_ahead = sides.get(id).copied().unwrap_or(false);
            ahead_steps.push(to_ahead);
            let mut step = Step {
                slot: id.slot() as usize,
                links: Vec::new(),
                feeds: Vec::new(),
                lanes: Vec::new(),
            };
            for (n, edge) in edges.iter().enumerate().filter(|(_, edge)| edge.to == *id) {
                let delay = delays.get(n).copied().unwrap_or(0);
                let from_ahead = sides.get(&edge.from).copied().unwrap_or(false);
                let fed = from_ahead && !to_ahead;
                let at = if fed {
                    LinkAt::Feed(feeds.len())
                } else {
                    LinkAt::Step(s, step.links.len())
                };
                let mut link = self.link(edge, delay, at, &mut running, &mut placed);
                if fed {
                    let count = lanes.len();
                    let lane = *lanes.entry((s, edge.input)).or_insert(count);
                    if !step.lanes.contains(&(lane, edge.input)) {
                        step.lanes.push((lane, edge.input));
                    }
                    step.feeds.push(feeds.len());
                    feeds.push(FeedLink { link, lane });
                    continue;
                }
                if to_ahead && !from_ahead {
                    let (slot, output) = (edge.from.slot() as usize, edge.output);
                    let n = if let Some(n) = subs.iter().position(|sub| sub.slot == slot && sub.output == output) {
                        n
                    } else {
                        let kind = self.kind(edge).unwrap_or(Kind::of::<Audio>());
                        subs.push(Sub { slot, output, kind });
                        subs.len() - 1
                    };
                    link.sub = Some(n);
                }
                step.links.push(link);
            }
            steps.push(step);
        }

        // Each step's depth: one past the deepest step feeding it (feeds
        // too: the graph run whole runs them in their live step).
        let mut depths: Vec<Vec<usize>> = Vec::new();
        let fed = steps.iter().map(|step| {
            let from: Vec<usize> = step
                .links
                .iter()
                .map(|link| link.from)
                .chain(step.feeds.iter().map(|f| feeds[*f].link.from))
                .collect();
            (step.slot, from)
        });
        let export = self.export.then(|| export::Plan::new(fed.clone()));
        for (s, depth) in depths_of(fed).into_iter().enumerate() {
            if depths.len() <= depth {
                depths.resize_with(depth + 1, Vec::new);
            }
            depths[depth].push(s);
        }
        let live: Vec<usize> = (0..steps.len()).filter(|s| !ahead_steps[*s]).collect();
        let ahead: Vec<usize> = (0..steps.len()).filter(|s| ahead_steps[*s]).collect();
        // Substitute outputs are already filled when the ahead job starts.
        // The remaining links all come from other steps in this pass.
        let ahead_plan = export::Plan::new(ahead.iter().map(|&i| {
            let step = &steps[i];
            (
                step.slot,
                step.links.iter().filter(|link| link.sub.is_none()).map(|link| link.from).collect(),
            )
        }));
        let ahead_order = ahead_plan.order.iter().map(|&i| ahead[i]).collect();
        let side = |ahead: bool| -> Vec<Vec<usize>> {
            depths
                .iter()
                .map(|depth| depth.iter().copied().filter(|s| ahead_steps[*s] == ahead).collect::<Vec<usize>>())
                .filter(|depth| !depth.is_empty())
                .collect()
        };
        let (live_depths, ahead_depths) = (side(false), side(true));

        let inserts: Vec<(usize, Option<Node>)> = self.staged.drain(..).map(|node| (node.id.slot() as usize, Some(node))).collect();
        let granted = inserts
            .iter()
            .filter_map(|(_, node)| node.as_ref().map(|node| node.id))
            .chain(self.regranted.drain(..));
        let grants = granted
            .filter_map(|id| self.nodes.get(&id).map(|info| (id.slot() as usize, info.latency)))
            .collect();
        let update = Box::new(Update {
            slots: self.grown.take().map(|n| (0..n).map(|_| UnsafeCell::new(None)).collect()),
            removals: self.removed.iter().map(|id| (id.slot() as usize, None)).collect(),
            inserts,
            schedule: Schedule {
                order: plan.order.clone(),
                export,
                monitor_generation: 0,
                hardware: self
                    .nodes
                    .iter()
                    .filter_map(|(&id, node)| node.hardware.filter(|_| !node.parked && !node.resting).map(|output| (id, output)))
                    .collect(),
                steps: steps.into_iter().map(UnsafeCell::new).collect(),
                latency: plan.latency,
                depths,
                lanes: lanes.len(),
                feeds: feeds.into_iter().map(UnsafeCell::new).collect(),
                subs,
                live,
                ahead,
                live_depths,
                ahead_depths,
                ahead_plan,
                ahead_order,
            },
            grants,
            gate,
        });
        if self.updates.push(update).is_err() {
            unreachable!("fewer than CHANGES_IN_FLIGHT are in flight (reserved above), so the queue has room");
        }
        self.free.extend(self.removed.drain(..).map(|id| id.slot()));
        self.running = running;
        self.placed = placed;
        self.order = plan.order;
        self.latency = plan.latency;
        Ok(())
    }

    /// The connection `edge` delayed by `delay`, at `at` in the schedule
    /// being made: what its line holds carried over from the running one.
    fn link(
        &self,
        edge: &Edge,
        delay: u32,
        at: LinkAt,
        running: &mut HashMap<(Edge, u32), LinkAt>,
        placed: &mut HashMap<Edge, (LinkAt, u32)>,
    ) -> Link {
        let kind = self.kind(edge);
        placed.insert(*edge, (at, delay));
        let before = self.placed.get(edge).copied();
        let was = before.map(|(_, was)| was);
        let plain = |delay, carry, transfer, audio| Link {
            from: edge.from.slot() as usize,
            output: edge.output,
            input: edge.input,
            sub: None,
            delay,
            carry,
            transfer,
            audio,
            ran: false,
        };
        // Sound: a line that changes its delay without a click.
        if kind == Some(processor::Kind::of::<Audio>()) && (delay > 0 || was.is_some_and(|was| was != delay)) {
            if delay > 0 {
                running.insert((*edge, delay), at);
            }
            let carry = self.running.get(&(*edge, delay)).copied().filter(|_| was == Some(delay));
            let (line, transfer) = match was {
                Some(was) if was != delay => (audio_line::AudioLine::changing(was, delay, &self.format), before.map(|(at, _)| at)),
                _ => (audio_line::AudioLine::new(delay, &self.format), None),
            };
            return plain(None, carry, transfer, Some(line));
        }
        let (delayed, carry) = match (delay, kind) {
            (1.., Some(kind)) => {
                running.insert((*edge, delay), at);
                let delayed = Delayed {
                    line: EventLine::new(kind, delay, &self.format, self.event_block_frames, &self.timeline_drops),
                    scratch: PortBuffer::new(kind, &self.format),
                };
                (Some(delayed), self.running.get(&(*edge, delay)).copied())
            }
            _ => (None, None),
        };
        // The same connection, delayed differently before: carry what its
        // old line holds into this one.
        let transfer = match (carry, before) {
            (None, Some((at, was))) if was > 0 && was != delay && delayed.is_some() => Some(at),
            _ => None,
        };
        plain(delayed, carry, transfer, None)
    }

    fn kind(&self, edge: &Edge) -> Option<Kind> {
        let ports = &self.nodes.get(&edge.from)?.ports;
        ports
            .iter()
            .filter(|port| port.direction == Direction::Output)
            .nth(edge.output)
            .map(|port| port.kind)
    }

    /// Drop what the real-time side has finished with: replaced schedules,
    /// removed processors and their buffers. [`commit`](Self::commit) does
    /// this first; call it on a timer too, so memory is freed when nothing
    /// is being changed. Returns how many changes it collected.
    pub fn collect(&mut self) -> usize {
        self.returns.collect()
    }

    /// How far the graph's outputs are behind its sources, in frames, as of
    /// the last commit.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Every meter, in the order things run: the whole graph, each processor,
    /// and how late the thread was woken.
    /// The workers beside the real-time thread: their priority, and what
    /// they cost it ([`Workers`]).
    pub fn workers(&self) -> &Workers {
        &self.workers
    }

    pub fn meters(&self) -> Vec<NodeMeter> {
        let mut meters = vec![NodeMeter {
            node: None,
            meter: self.thread.clone(),
        }];
        let committed = self.order.iter().filter(|id| self.nodes.contains_key(id));
        let staged = self.staged.iter().map(|node| &node.id);
        for id in committed.chain(staged) {
            if let Some(info) = self.nodes.get(id) {
                meters.push(NodeMeter {
                    node: Some(*id),
                    meter: info.meter.clone(),
                });
            }
        }
        meters.push(NodeMeter {
            node: None,
            meter: self.late.clone(),
        });
        meters
    }

    /// Report every meter as one event each, at debug level, with what
    /// changed since the last report; the graph's latency at info. Call it
    /// every few seconds from the control side.
    pub fn report(&mut self) {
        for NodeMeter { node, meter } in self.meters() {
            let now = meter.stats();
            let before = self.reported.insert(node, now).unwrap_or_default();
            let node = node.map_or_else(|| "-".to_string(), |id| id.to_string());
            tracing::debug!(
                processor = meter.name(),
                node = %node,
                { metric::PROCESSOR_BLOCKS } = now.blocks.saturating_sub(before.blocks),
                { metric::PROCESSOR_BLOCKS_OVER_BUDGET } = now.over_budget.saturating_sub(before.over_budget),
                { metric::PROCESSOR_LOAD_PERCENT } = now.load_percent,
                { metric::PROCESSOR_PEAK_LOAD_PERCENT } = now.peak_load_percent,
                { metric::PROCESSOR_BLOCK_P50_US } = now.p50_micros,
                { metric::PROCESSOR_BLOCK_P99_US } = now.p99_micros,
                { metric::PROCESSOR_BLOCK_MAX_US } = now.max_micros,
                { metric::PROCESSOR_LATENCY_FRAMES } = meter.latency_frames(),
                "processor report"
            );
        }
        tracing::info!({ metric::GRAPH_LATENCY_FRAMES } = self.latency, "graph report");
    }
}

impl GraphController {
    /// Port number `n` of `node` facing `direction`, by name.
    fn port_name(&self, node: NodeId, direction: Direction, n: usize) -> Option<&'static str> {
        let ports = &self.nodes.get(&node)?.ports;
        ports.iter().filter(|port| port.direction == direction).nth(n).map(|port| port.name)
    }
}

impl graph::Graph for GraphController {
    fn add(&mut self, processor: Box<dyn Processor>) -> Result<NodeId, GraphError> {
        self.add_boxed(processor)
    }

    fn remove(&mut self, node: NodeId) -> Result<(), GraphError> {
        GraphController::remove(self, node)
    }

    fn connect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError> {
        GraphController::connect(self, from, output, to, input)
    }

    fn disconnect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError> {
        GraphController::disconnect(self, from, output, to, input)
    }

    fn commit(&mut self) -> Result<(), GraphError> {
        GraphController::commit(self)
    }

    fn description(&self) -> Description<NodeId> {
        let mut description = Description::new();
        for id in self.nodes.keys() {
            description.node(*id);
        }
        for edge in &self.edges {
            let (Some(output), Some(input)) = (
                self.port_name(edge.from, Direction::Output, edge.output),
                self.port_name(edge.to, Direction::Input, edge.input),
            ) else {
                unreachable!("an edge is made between ports its nodes have, and goes with them");
            };
            description.connect(edge.from, output, edge.to, input);
        }
        description
    }
}

// ── the real-time side ──────────────────────────────────────────────────

/// What the real-time half and the ahead pass share: the processors, the
/// schedule, and who runs the steps rendered ahead.
///
/// The hand-over, with no lock and no wait on the real-time side: the
/// real-time thread hands the ahead steps over by setting `owner`
/// ([`GraphProcessor::hand_over`]), and asks for them back by clearing it
/// ([`GraphProcessor::take_back`]); the ahead pass says it is rendering by
/// setting `rendering` before it looks at `owner`, and the real-time thread
/// holds them again only once it has cleared `owner` and seen `rendering`
/// clear (both sequentially consistent: one of the two always sees the
/// other). Changes to the schedule are taken in only while the real-time
/// thread holds everything.
struct Core {
    /// The processors by slot. The table itself is replaced (grown) only
    /// by [`apply`], while this side holds everything.
    slots: UnsafeCell<Vec<UnsafeCell<Option<Node>>>>,
    schedule: UnsafeCell<Schedule>,
    owner: AtomicBool,
    rendering: AtomicBool,
    /// Counted up at each schedule taken in: the ahead pass sizes its
    /// lanes again.
    generation: AtomicU64,
}

// SAFETY: see [`Core`] and [`Schedule`]: a node is touched only by the
// side running its step, and the schedule changes only while the real-time
// thread holds everything.
unsafe impl Sync for Core {}

impl Core {
    /// The slots as they stand: read by whichever side runs steps; the
    /// table changes only in [`apply`], when nothing else runs any.
    fn slots(&self) -> &[UnsafeCell<Option<Node>>] {
        // SAFETY: as above.
        unsafe { &*self.slots.get() }
    }
}

/// What a live block reads in place of the connections from nodes rendered
/// ahead: lane `n`'s frames for the block, interleaved stereo (`None`:
/// silence).
pub trait LaneSource {
    fn lane(&self, lane: usize) -> Option<&[f32]>;
}

/// No lanes: silence where the nodes ahead would be.
struct NoLanes;

impl LaneSource for NoLanes {
    fn lane(&self, _: usize) -> Option<&[f32]> {
        None
    }
}

/// How a step's inputs are filled.
enum Fill<'a> {
    /// The graph run whole: every connection from its node.
    Whole,
    /// A live step: its feeds from the lanes.
    Live(&'a dyn LaneSource),
    /// An ahead step: a substitute's outputs from these.
    Ahead(&'a [PortBuffer]),
}

/// The real-time half. One thread owns it and calls
/// [`process`](Self::process) once per block.
pub struct GraphProcessor {
    transition: MonitorTransition,
    max_frames: u32,
    core: Arc<Core>,
    updates: rtrb::Consumer<Box<Update>>,
    returns: rt::GiveBack<Box<Update>>,
    thread: BlockRecorder,
    late: BlockRecorder,
    applied: u64,
    pool: pool::Pool,
    /// The ahead pass holds the ahead steps (as this side last knew).
    held: bool,
    format: Format,
}

/// One depth of a block: the steps a [`pool::Pool`] runs side by side.
struct Depth<'a> {
    pumped: Option<usize>,
    core: &'a Core,
    schedule: &'a Schedule,
    indices: &'a [usize],
    fill: &'a Fill<'a>,
    block: &'a Block,
    budget: u64,
}

// SAFETY: the steps of one depth touch disjoint data: each its own node
// (`slots[step.slot]`, mutably), its own links and feeds, and the outputs
// of the nodes feeding it (earlier depths, read only); a node is in one
// step only. During export and ahead processing the ready bits replace the depth barrier:
// a step is claimed once and only after acquiring every producer's
// writes, including those through feeds (see export::Plan).
unsafe impl Sync for Depth<'_> {}

impl pool::Steps for Depth<'_> {
    fn run(&self, index: usize) {
        let s = self.indices[index];
        if self.pumped == Some(s) {
            return;
        }
        // SAFETY: see `Sync` above: step `s` is run once in this job, and
        // nothing else touches it or its node while it runs.
        unsafe { run(self.core, self.schedule, s, self.fill, self.block, self.budget) }
    }
}

impl GraphProcessor {
    /// How many workers run beside the real-time thread.
    pub fn workers(&self) -> usize {
        self.pool.workers()
    }

    /// Run one block through the whole graph; while the ahead pass holds
    /// its steps, only the live ones, silence where the nodes ahead feed
    /// them. Real-time safe: no allocation, no freeing, no lock, no
    /// waiting.
    pub fn process(&mut self, block: &Block) -> Result<(), TooLong> {
        self.process_with(block, None, None)
    }

    /// One block of the live steps only, the nodes ahead read from `lanes`,
    /// whether or not the ahead pass still holds its steps (a block playing
    /// what was rendered ahead to its end, the steps already back): no
    /// change is taken in, the lanes being the running schedule's.
    /// Real-time safe.
    pub fn process_live(&mut self, block: &Block, lanes: &dyn LaneSource) -> Result<(), TooLong> {
        self.process_with(block, Some(lanes), None)
    }

    fn process_with(&mut self, block: &Block, lanes: Option<&dyn LaneSource>, pumped: Option<usize>) -> Result<(), TooLong> {
        if block.frames > self.max_frames {
            return Err(TooLong {
                frames: block.frames,
                max: self.max_frames,
            });
        }
        if self.held && !self.core.owner.load(Ordering::SeqCst) && !self.core.rendering.load(Ordering::SeqCst) {
            self.held = false;
        }
        let budget = block.budget_nanos();
        let core = &*self.core;
        // Live steps alone with lanes given, or while the ahead pass holds
        // its steps (silence where they feed); else the whole graph.
        let live_only = lanes.is_some() || self.held;
        let lanes = lanes.unwrap_or(&NoLanes);
        let held = live_only;
        let (updates, returns, applied) = (&mut self.updates, &mut self.returns, &mut self.applied);
        let max_frames = self.max_frames;
        let pool = &mut self.pool;
        self.thread.time(budget, || {
            // Once the clock has run the block belongs to this schedule.
            if !held && pumped.is_none() {
                while let Ok(next) = updates.peek() {
                    // Held, and not yet to be taken on this block: it and
                    // everything after it wait.
                    if next.gate.as_ref().is_some_and(|gate| gate.load(Ordering::Acquire) > block.start) {
                        break;
                    }
                    let Ok(update) = updates.pop() else { break };
                    // SAFETY: nothing else touches the schedule or the
                    // slots: the ahead pass holds nothing.
                    unsafe { apply(core, update, returns, max_frames) };
                    *applied += 1;
                }
            }
            // SAFETY: read only here; its cells are written by whoever runs them.
            let schedule = unsafe { &*core.schedule.get() };
            let fill = if held { Fill::Live(lanes) } else { Fill::Whole };
            if pool.workers() == 0 || (schedule.export.is_some() && pool.serial_export()) {
                let one = |s: usize| {
                    if pumped == Some(s) {
                        return;
                    }
                    // SAFETY: one step at a time, on this thread; an ahead
                    // step only when nothing else holds it.
                    unsafe { run(core, schedule, s, &fill, block, budget) }
                };
                if held {
                    schedule.live.iter().copied().for_each(one)
                } else {
                    (0..schedule.steps.len()).for_each(one)
                }
                return;
            }
            if !held
                && pumped.is_none()
                && let Some(plan) = &schedule.export
            {
                plan.process(
                    pool,
                    Depth {
                        core,
                        schedule,
                        pumped: None,
                        indices: &plan.order,
                        fill: &fill,
                        block,
                        budget,
                    },
                );
                pool.end_block();
                return;
            }
            for indices in if held { &schedule.live_depths } else { &schedule.depths } {
                let depth = Depth {
                    pumped,
                    core,
                    schedule,
                    indices,
                    fill: &fill,
                    block,
                    budget,
                };
                pool.run(&depth, indices.len());
            }
            pool.end_block();
        });
        Ok(())
    }

    /// Run one block, then copy what outlet `outlet` produced into `out`:
    /// what a device's callback does each block. Real-time safe.
    pub fn process_into<M: Media>(&mut self, block: &Block, outlet: NodeId, out: &mut M::Buffer) -> Result<(), TooLong> {
        self.process(block)?;
        self.read_outlet::<M>(block, outlet, out);
        Ok(())
    }

    /// [`process_live`](Self::process_live), then outlet `outlet` into `out`.
    pub fn process_live_into<M: Media>(
        &mut self,
        block: &Block,
        lanes: &dyn LaneSource,
        outlet: NodeId,
        out: &mut M::Buffer,
    ) -> Result<(), TooLong> {
        self.process_live(block, lanes)?;
        self.read_outlet::<M>(block, outlet, out);
        Ok(())
    }

    /// Copy an outlet after running a block, including a pump that woke.
    pub fn read_outlet<M: Media>(&self, block: &Block, outlet: NodeId, out: &mut M::Buffer) {
        M::clear(out, block.frames);
        if let Some(from) = self.output::<M>(outlet, 0) {
            M::merge(out, from, block.frames);
        }
    }

    /// Hand the steps rendered ahead to the ahead pass, from the next
    /// block on: the live blocks run the rest. Refused (`false`) with
    /// changes waiting to be taken in, or nothing to render ahead. Real-time
    /// safe.
    pub fn hand_over(&mut self) -> bool {
        if self.held {
            return true;
        }
        // SAFETY: read only.
        let schedule = unsafe { &*self.core.schedule.get() };
        if !self.updates.is_empty() || schedule.ahead.is_empty() {
            return false;
        }
        self.core.owner.store(true, Ordering::SeqCst);
        self.held = true;
        true
    }

    /// Ask for the steps rendered ahead back: the ahead pass renders no
    /// more, and once its last render is done ([`holds_everything`]) this
    /// side runs everything again. Never waits. Real-time safe.
    ///
    /// [`holds_everything`]: Self::holds_everything
    pub fn take_back(&mut self) -> bool {
        self.core.owner.store(false, Ordering::SeqCst);
        if self.held && !self.core.rendering.load(Ordering::SeqCst) {
            self.held = false;
        }
        !self.held
    }

    /// Whether this side runs every step (the ahead pass holds none).
    pub fn holds_everything(&self) -> bool {
        !self.held
    }

    /// Whether changes are waiting to be taken in.
    pub fn changes_waiting(&self) -> bool {
        !self.updates.is_empty()
    }

    /// Whether the running schedule has steps to render ahead.
    pub fn has_ahead(&self) -> bool {
        // SAFETY: read only.
        !unsafe { &*self.core.schedule.get() }.ahead.is_empty()
    }

    /// The other half of the steps: what a thread rendering ahead runs,
    /// its independent steps on `workers` threads of its own beside it (0:
    /// all on its own thread; the output is the same bit for bit), made
    /// the first time it renders: an engine whose render-ahead stays off
    /// has no second set of workers sitting idle. One at a time: two
    /// rendering at once break the hand-over.
    pub fn ahead_pass(&self, workers: usize) -> AheadPass {
        AheadPass {
            core: Arc::clone(&self.core),
            format: self.format,
            lanes: Vec::new(),
            subs: Vec::new(),
            generation: u64::MAX,
            groups: None,
            workers,
            pool: None,
        }
    }

    /// Record how late the thread was woken for this block, against the
    /// block's own length. The loop that waits for the device calls it.
    pub fn woke_late(&self, nanos: u64, budget_nanos: u64) {
        self.late.record(nanos, budget_nanos);
    }

    /// Output `port` of `node` as kind `M`, as the last block left it: how
    /// the device loop reads an outlet (a live node).
    pub fn output<M: Media>(&self, node: NodeId, port: usize) -> Option<&M::Buffer> {
        // SAFETY: read only, of a node this side runs.
        let found = unsafe { &*self.core.slots().get(node.slot() as usize)?.get() }.as_ref()?;
        if found.id != node {
            return None;
        }
        found.outputs.get(port)?.get::<M>()
    }

    /// Add live physical outlets after the ordinary stereo outlet. A
    /// partially available pair is unavailable as a unit.
    #[inline]
    pub fn mix_device_outputs(&mut self, out: &mut audio::AudioBuffer, frames: u32) {
        // SAFETY: like latency(), reading the current schedule on its owner.
        let schedule = unsafe { &*self.core.schedule.get() };
        if schedule.hardware.is_empty() && !self.transition.active() {
            self.transition.started = true;
            return;
        }
        let mut transition = std::mem::take(&mut self.transition);
        for &(
            node,
            DeviceOutput {
                start,
                count,
                gain,
                monitor,
            },
        ) in &schedule.hardware
        {
            if !(1..=2).contains(&count) || start.saturating_add(count) > out.channels() {
                continue;
            }
            let Some(src) = self.output::<Audio>(node, 0) else { continue };
            if src.channels() == 0 {
                continue;
            }
            let n = (frames as usize).min(src.frames()).min(out.frames());
            if monitor && n > 0 {
                for side in 0..count {
                    let a = src.channel(side.min(src.channels() - 1));
                    let b = src.channel(if count == 1 {
                        1.min(src.channels() - 1)
                    } else {
                        side.min(src.channels() - 1)
                    });
                    transition.observe(
                        start + side,
                        schedule.monitor_generation,
                        (a[0] + b[0]) * (gain * 0.5),
                        (a[n - 1] + b[n - 1]) * (gain * 0.5),
                    );
                }
            }
            if count == 1 {
                let (left, right) = (src.channel(0), src.channel(1.min(src.channels() - 1)));
                let dst = out.channel_mut(start);
                for i in 0..n {
                    dst[i] += (left[i] + right[i]) * (gain * 0.5);
                }
            } else {
                for ch in 0..count {
                    let src = src.channel(ch.min(src.channels() - 1));
                    let dst = out.channel_mut(start + ch);
                    for i in 0..n {
                        dst[i] += src[i] * gain;
                    }
                }
            }
        }
        transition.finish(out, frames);
        self.transition = transition;
    }

    /// How many committed changes have been taken in.
    pub fn changes_applied(&self) -> u64 {
        self.applied
    }

    /// The latency of the schedule running now.
    pub fn latency(&self) -> u32 {
        // SAFETY: read only.
        unsafe { &*self.core.schedule.get() }.latency
    }
}

/// The steps rendered ahead, run by a thread of their own in blocks of
/// its own size (the guard's), at the timeline position it is told: what
/// each live input fed from them gets is summed into a lane
/// ([`lane`](Self::lane)), and the live nodes they read (the transport's
/// timeline) are handed in by the caller ([`process`](Self::process)).
pub struct AheadPass {
    core: Arc<Core>,
    format: Format,
    lanes: Vec<PortBuffer>,
    subs: Vec<PortBuffer>,
    groups: Option<Vec<Vec<batch::Group>>>,
    generation: u64,
    /// Its own workers, at normal priority: they never hold the device's
    /// block up. Not shared with the graph's (real-time) ones, which would
    /// leave the device's block running alone while they render ahead.
    /// Made the first time it renders with any.
    workers: usize,
    pool: Option<pool::Pool>,
}

impl AheadPass {
    /// Opt into synchronous same-depth processing. Choose before the first
    /// hand-over. Processors without a batch family run as usual.
    pub fn with_batches(mut self) -> Self {
        self.groups = Some(Vec::new());
        self.generation = u64::MAX;
        self
    }

    /// Start rendering: `false` (render nothing) unless the real-time side
    /// has handed the ahead steps over and not asked for them back. Sizes
    /// its lanes to a new schedule (allocating only then). Pair it with
    /// [`end`](Self::end).
    pub fn begin(&mut self) -> bool {
        self.core.rendering.store(true, Ordering::SeqCst);
        if !self.core.owner.load(Ordering::SeqCst) {
            self.core.rendering.store(false, Ordering::SeqCst);
            return false;
        }
        let generation = self.core.generation.load(Ordering::Acquire);
        if generation != self.generation {
            self.generation = generation;
            // SAFETY: read only; it changes only while this side holds nothing.
            let schedule = unsafe { &*self.core.schedule.get() };
            if let Some(groups) = &mut self.groups {
                // SAFETY: begin holds the ahead steps and no job has started.
                *groups = unsafe { batch::plan(&self.core, schedule, self.workers) };
            }
            let audio = Kind::of::<Audio>();
            self.lanes = (0..schedule.lanes).map(|_| PortBuffer::new(audio, &self.format)).collect();
            self.subs = schedule.subs.iter().map(|sub| PortBuffer::new(sub.kind, &self.format)).collect();
        }
        true
    }

    /// Done rendering for now: the real-time side may take the steps back.
    pub fn end(&mut self) {
        self.core.rendering.store(false, Ordering::SeqCst);
    }

    /// One block of the steps rendered ahead (between [`begin`] and
    /// [`end`], at most the graph's longest block): each substitute output
    /// filled by `fill(slot, output, buffer)` first, then every ahead step,
    /// then the feeds into their lanes.
    ///
    /// [`begin`]: Self::begin
    /// [`end`]: Self::end
    pub fn process(&mut self, block: &Block, fill: &mut dyn FnMut(u32, usize, &mut PortBuffer)) {
        let frames = block.frames.min(self.format.max_frames);
        let block = &Block::new(block.start, frames, block.rate);
        let budget = block.budget_nanos();
        // SAFETY: read only; this side holds the ahead steps and the feeds.
        let schedule = unsafe { &*self.core.schedule.get() };
        for (buffer, sub) in self.subs.iter_mut().zip(&schedule.subs) {
            buffer.clear(frames);
            fill(sub.slot as u32, sub.output, buffer);
        }
        for lane in &mut self.lanes {
            lane.clear(frames);
        }
        let fill = Fill::Ahead(&self.subs);
        if let Some(groups) = self.groups.as_ref().filter(|groups| !groups.is_empty()) {
            let pool = self.pool.get_or_insert_with(|| pool::Pool::new(self.workers));
            for jobs in groups {
                let round = batch::Round {
                    core: &self.core,
                    schedule,
                    jobs,
                    fill: &fill,
                    block,
                };
                pool.run(&round, jobs.len());
            }
            pool.end_block();
        } else if self.workers == 0 || schedule.ahead.len() < 2 {
            for &s in &schedule.ahead {
                // SAFETY: the ahead steps are this side's while it holds them.
                unsafe { run(&self.core, schedule, s, &fill, block, budget) };
            }
        } else {
            let pool = self.pool.get_or_insert_with(|| pool::Pool::new(self.workers));
            schedule.ahead_plan.process(
                pool,
                Depth {
                    pumped: None,
                    core: &self.core,
                    schedule,
                    indices: &schedule.ahead_order,
                    fill: &fill,
                    block,
                    budget,
                },
            );
            pool.end_block();
        }
        for feed in &schedule.feeds {
            // SAFETY: the feeds are this side's; their sources are ahead
            // nodes, run above.
            let feed = unsafe { &mut *feed.get() };
            let Some(Some(from)) = self.core.slots().get(feed.link.from).map(|slot| unsafe { &*slot.get() }) else {
                continue;
            };
            let (Some(source), Some(lane)) = (from.outputs.get(feed.link.output), self.lanes.get_mut(feed.lane)) else {
                continue;
            };
            pass(&mut feed.link, source, lane, frames);
        }
    }

    /// How many lanes it fills.
    pub fn lanes(&self) -> usize {
        self.lanes.len()
    }

    /// Lane `n` as the last block left it.
    pub fn lane(&self, n: usize) -> Option<&audio::AudioBuffer> {
        self.lanes.get(n)?.get::<Audio>()
    }
}

/// Take one change in: swap the removed processors out and the new ones in,
/// swap the schedule, carry over what's in flight in unchanged delays, and
/// send the box back holding everything replaced.
///
/// # Safety
///
/// Nothing else touches the core's slots or schedule meanwhile.
unsafe fn apply(core: &Core, mut update: Box<Update>, returns: &mut rt::GiveBack<Box<Update>>, max_frames: u32) {
    // A larger table: every processor moved into it (pointers, no
    // allocation), the old one sent back.
    if let Some(grown) = update.slots.as_mut() {
        // SAFETY: the caller's: nothing else touches the table.
        let slots = unsafe { &mut *core.slots.get() };
        for (old, new) in slots.iter_mut().zip(grown.iter_mut()) {
            std::mem::swap(old.get_mut(), new.get_mut());
        }
        std::mem::swap(slots, grown);
    }
    for (slot, held) in update.removals.iter_mut().chain(update.inserts.iter_mut()) {
        if let Some(place) = core.slots().get(*slot) {
            // SAFETY: the caller's.
            std::mem::swap(unsafe { &mut *place.get() }, held);
        }
    }
    // SAFETY: the caller's.
    let schedule = unsafe { &mut *core.schedule.get() };
    std::mem::swap(schedule, &mut update.schedule);
    let old = &mut update.schedule;
    let changed = schedule.hardware.iter().filter(|(_, o)| o.monitor).map(|(id, _)| id).ne(old
        .hardware
        .iter()
        .filter(|(_, o)| o.monitor)
        .map(|(id, _)| id));
    schedule.monitor_generation = old.monitor_generation.wrapping_add(u64::from(changed));
    let steps = schedule.steps.iter_mut().flat_map(|step| step.get_mut().links.iter_mut());
    let feeds = schedule.feeds.iter_mut().map(|feed| &mut feed.get_mut().link);
    for link in steps.chain(feeds) {
        if let Some(at) = link.carry
            && let Some(previous) = link_at(old, at)
        {
            std::mem::swap(&mut link.delay, &mut previous.delay);
            std::mem::swap(&mut link.audio, &mut previous.audio);
            link.ran = previous.ran;
        } else if let Some(at) = link.transfer
            && link.audio.is_some()
        {
            match link_at(old, at) {
                // It played: its sound changes over, faded.
                Some(previous) if previous.ran => {
                    if let (Some(next), Some(line)) = (link.audio.as_mut(), &previous.audio) {
                        next.take_over(line);
                    }
                    link.ran = true;
                }
                // Never played: nothing to fade from.
                _ => {
                    if let Some(next) = link.audio.as_mut() {
                        next.settle();
                    }
                }
            }
        } else if let Some(at) = link.transfer
            && let Some(Some(previous)) = link_at(old, at).map(|link| link.delay.as_mut())
            && let Some(next) = link.delay.as_mut()
        {
            transfer(previous, next, max_frames);
        }
    }
    // Every processor whose compensation changed hears it before this
    // block, so it moves on the same frame as the paths around it.
    for (slot, frames) in &update.grants {
        // SAFETY: the caller's.
        if let Some(Some(node)) = core.slots().get(*slot).map(|slot| unsafe { &mut *slot.get() }) {
            node.processor.compensate(*frames);
            node.recorder.set_latency(*frames);
        }
    }
    core.generation.fetch_add(1, Ordering::Release);
    // The queue back has room for every change in flight.
    returns.give(update);
}

/// The connection at `at` in `schedule`.
fn link_at(schedule: &mut Schedule, at: LinkAt) -> Option<&mut Link> {
    match at {
        LinkAt::Step(s, l) => schedule.steps.get_mut(s)?.get_mut().links.get_mut(l),
        LinkAt::Feed(f) => Some(&mut schedule.feeds.get_mut(f)?.get_mut().link),
    }
}

/// Move what `from`'s line still holds into `into`'s, in blocks of up to
/// `max_frames`: `from` is played out with nothing behind it and `into` is
/// fed what comes out, its own output dropped. A line that got longer by Δ
/// then plays Δ frames of silence before the held sound; one that got
/// shorter drops the first Δ frames of it. Real-time safe: two lines and
/// their scratch buffers, made on the control side.
fn transfer(from: &mut Delayed, into: &mut Delayed, max_frames: u32) {
    let mut left = from.line.frames();
    while left > 0 {
        let frames = left.min(max_frames.max(1));
        from.scratch.clear(frames);
        from.line.apply(&mut from.scratch, frames);
        into.line.apply(&mut from.scratch, frames);
        left -= frames;
    }
}

/// `source` through `link` (its delay, faded or not) into `input`.
fn pass(link: &mut Link, source: &PortBuffer, input: &mut PortBuffer, frames: u32) {
    link.ran = true;
    if let Some(line) = &mut link.audio {
        input.merge_from(line.run(source, frames), frames);
        return;
    }
    match &mut link.delay {
        None => input.merge_from(source, frames),
        Some(Delayed { line, scratch }) => {
            scratch.clear(frames);
            scratch.merge_from(source, frames);
            line.apply(scratch, frames);
            line.deliver(input, scratch, frames);
        }
    }
}

/// Lane `samples` (interleaved stereo) added into `input`.
fn add_lane(input: &mut PortBuffer, samples: &[f32], frames: u32) {
    let Some(buffer) = input.get_mut::<Audio>() else { return };
    let frames = (frames as usize).min(buffer.frames()).min(samples.len() / 2);
    for c in 0..buffer.channels().min(2) {
        let channel = buffer.channel_mut(c);
        for (k, sample) in channel.iter_mut().enumerate().take(frames) {
            *sample += samples[k * 2 + c];
        }
    }
}

/// One processor's turn: fill its inputs from what feeds them, empty its
/// outputs, and time one `process` call.
///
/// # Safety
///
/// While this runs nothing else touches step `s`, its node, or its feeds,
/// and nothing writes the nodes its links read.
unsafe fn run(core: &Core, schedule: &Schedule, s: usize, fill: &Fill<'_>, block: &Block, budget: u64) {
    if let Fill::Ahead(subs) = fill {
        // SAFETY: the caller owns this step. Its sole source, if
        // present, stays immutable until this call returns.
        if unsafe { borrow_audio(core, schedule, s, subs, block, budget) } {
            return;
        }
    }
    // SAFETY: this call owns the step and its inputs until processing finishes.
    unsafe { prepare(core, schedule, s, fill, block, |node| process_node(node, block, budget)) }
}

/// # Safety
/// As for `run`. No borrow escapes the call.
unsafe fn borrow_audio(core: &Core, schedule: &Schedule, s: usize, subs: &[PortBuffer], block: &Block, budget: u64) -> bool {
    let Some(step) = schedule.steps.get(s) else { return false };
    // SAFETY: the caller owns step s and no other step runs this node.
    let step = unsafe { &mut *step.get() };
    let [link] = step.links.as_mut_slice() else { return false };
    if link.from == step.slot || link.input != 0 || link.delay.is_some() {
        return false;
    }
    let Some(node) = core.slots().get(step.slot).and_then(|slot| unsafe { &mut *slot.get() }.as_mut()) else {
        return false;
    };
    let [input] = node.inputs.as_slice() else { return false };
    let Some(dst) = input.get::<Audio>() else { return false };
    // SAFETY: the source is a different, completed producer.
    let Some(source) = (match link.sub {
        Some(n) => subs.get(n),
        None => core
            .slots()
            .get(link.from)
            .and_then(|slot| unsafe { &*slot.get() }.as_ref())
            .and_then(|node| node.outputs.get(link.output)),
    }) else {
        return false;
    };
    let Some(src) = source.get::<Audio>() else { return false };
    let frames = block.frames as usize;
    if src.frames() != frames || dst.frames() != frames || src.channels() != dst.channels() {
        return false;
    }
    // Ordinary summing canonicalises signed zero. Fall back when
    // borrowing could expose a different bit pattern.
    if src.iter_channels().any(|ch| ch.iter().any(|x| (0.0 + *x).to_bits() != x.to_bits())) {
        return false;
    }
    let source = match &mut link.audio {
        Some(line) => {
            let delayed = line.run(source, block.frames);
            if let Some(a) = delayed.get::<Audio>()
                && a.iter_channels().any(|ch| ch.iter().any(|x| (0.0 + *x).to_bits() != x.to_bits()))
            {
                link.ran = true;
                node.inputs[0].clear(block.frames);
                node.inputs[0].merge_from(delayed, block.frames);
                node.outputs.iter_mut().for_each(|output| output.clear(block.frames));
                process_node(node, block, budget);
                return true;
            }
            delayed
        }
        None => source,
    };
    link.ran = true;
    node.outputs.iter_mut().for_each(|output| output.clear(block.frames));
    node.recorder.time(budget, || {
        node.processor.process(
            block,
            &Inputs::new(std::slice::from_ref(source)),
            &mut Outputs::new(&mut node.outputs),
        )
    });
    true
}

/// # Safety
/// As for `run`, until the borrow passed to `ready` ends.
#[inline]
unsafe fn prepare<'a>(core: &'a Core, schedule: &Schedule, s: usize, fill: &Fill<'_>, block: &Block, ready: impl FnOnce(&'a mut Node)) {
    let frames = block.frames;
    let Some(step) = schedule.steps.get(s) else { return };
    // SAFETY: the caller owns this step and its node.
    let step = unsafe { &mut *step.get() };
    let Some(cell) = core.slots().get(step.slot) else { return };
    // SAFETY: no other step borrows this node for the duration of the call.
    let Some(node) = (unsafe { &mut *cell.get() }).as_mut() else {
        return;
    };
    node.inputs.iter_mut().for_each(|input| input.clear(frames));
    node.outputs.iter_mut().for_each(|output| output.clear(frames));
    // What comes from the nodes ahead first, then the live connections:
    // a bus sums in the same order split or whole, so the two agree to the
    // bit (a graph with nothing ahead sums exactly as it always has).
    match fill {
        Fill::Whole => {
            for &f in &step.feeds {
                // SAFETY: the graph runs whole: the feeds are this side's.
                let Some(feed) = schedule.feeds.get(f).map(|feed| unsafe { &mut *feed.get() }) else {
                    continue;
                };
                // SAFETY: as for any connection.
                let from = core.slots().get(feed.link.from).and_then(|from| unsafe { &*from.get() }.as_ref());
                let (Some(source), Some(input)) = (
                    from.and_then(|from| from.outputs.get(feed.link.output)),
                    node.inputs.get_mut(feed.link.input),
                ) else {
                    continue;
                };
                pass(&mut feed.link, source, input, frames);
            }
        }
        Fill::Live(lanes) => {
            for &(lane, input) in &step.lanes {
                if let (Some(samples), Some(input)) = (lanes.lane(lane), node.inputs.get_mut(input)) {
                    add_lane(input, samples, frames);
                }
            }
        }
        Fill::Ahead(_) => {}
    }
    for link in &mut step.links {
        if link.from == step.slot {
            continue;
        }
        let source = match (link.sub, fill) {
            (Some(n), Fill::Ahead(subs)) => subs.get(n),
            _ => {
                // SAFETY: the caller's: a feeding node is only read while we run.
                let from = core.slots().get(link.from).and_then(|from| unsafe { &*from.get() }.as_ref());
                from.and_then(|from| from.outputs.get(link.output))
            }
        };
        let (Some(source), Some(input)) = (source, node.inputs.get_mut(link.input)) else {
            continue;
        };
        pass(link, source, input, frames);
    }
    ready(node);
}

#[inline]
fn process_node(node: &mut Node, block: &Block, budget: u64) {
    let Node {
        processor,
        inputs,
        outputs,
        recorder,
        ..
    } = node;
    recorder.time(budget, || {
        processor.process(block, &Inputs::new(inputs), &mut Outputs::new(outputs))
    });
}

#[cfg(test)]
mod tests;
