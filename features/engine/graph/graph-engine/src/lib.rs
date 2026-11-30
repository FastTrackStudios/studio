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

mod compile;
mod outlet;

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
};

use architect::rt::{self, BlockRecorder, BlockStats, Meter};
use processor::{ConnectError, DelayLine, Direction, Format, Inputs, Kind, Media, Outputs, Port, PortBuffer, Processor};
use telemetry::metric;
use time::Block;

pub use outlet::Outlet;

/// How many committed changes may wait for the real-time side at once.
/// More means the real-time side isn't running, and
/// [`commit`](GraphController::commit) says [`GraphError::Busy`].
pub const CHANGES_IN_FLIGHT: usize = 8;

/// A processor in the graph. Stays valid until it's removed; an id is never
/// reused for another processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    slot: u32,
    generation: u32,
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.slot, self.generation)
    }
}

/// Why a change to the graph was refused. Every one is found on the control
/// side, before anything reaches the real-time thread.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    #[error("there's no processor {0} in the graph")]
    UnknownNode(NodeId),
    #[error("processor {node} has no {direction:?} port called `{port}`")]
    UnknownPort { node: NodeId, port: String, direction: Direction },
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("a {media} input takes one source: {media} can't be merged")]
    FanIn { media: &'static str },
    #[error("that connection would make a loop")]
    Loop,
    #[error("those ports are already connected")]
    AlreadyConnected,
    #[error("those ports aren't connected")]
    NotConnected,
    #[error("the graph holds at most {capacity} processors")]
    Full { capacity: usize },
    #[error("{pending} changes are still waiting for the real-time thread")]
    Busy { pending: usize },
}

/// A block was longer than the graph was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a block of {frames} frames is longer than the {max} the graph was made for")]
pub struct TooLong {
    pub frames: u32,
    pub max: u32,
}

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
pub fn graph(format: Format, capacity: usize) -> (GraphController, GraphProcessor) {
    let (updates, take_updates) = rtrb::RingBuffer::new(CHANGES_IN_FLIGHT);
    let (give_back, returns) = rtrb::RingBuffer::new(CHANGES_IN_FLIGHT);
    let (thread_meter, thread) = rt::block_meter("graph");
    let (late_meter, late) = rt::block_meter("wake-up lateness");
    let controller = GraphController {
        format,
        nodes: BTreeMap::new(),
        edges: Vec::new(),
        staged: Vec::new(),
        removed: Vec::new(),
        free: (0..capacity as u32).rev().collect(),
        generations: vec![0; capacity],
        running: HashMap::new(),
        order: Vec::new(),
        latency: 0,
        updates,
        returns,
        pending: 0,
        thread: thread_meter,
        late: late_meter,
        reported: HashMap::new(),
    };
    let processor = GraphProcessor {
        max_frames: format.max_frames,
        slots: (0..capacity).map(|_| None).collect(),
        schedule: Schedule::default(),
        updates: take_updates,
        returns: give_back,
        thread,
        late,
        applied: 0,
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
    steps: Vec<Step>,
    latency: u32,
}

struct Step {
    slot: usize,
    /// Every connection into this processor, in the order they were made.
    links: Vec<Link>,
}

struct Link {
    from: usize,
    output: usize,
    input: usize,
    delay: Option<Delayed>,
    /// Where the same delayed connection was in the schedule this one
    /// replaces, so what's in flight in its delay carries over.
    carry: Option<(usize, usize)>,
}

struct Delayed {
    line: DelayLine,
    /// The source, copied so it can be delayed without changing it for its
    /// other listeners.
    scratch: PortBuffer,
}

/// One committed change. It goes to the real-time side and comes back
/// holding what it replaced, to be dropped on the control side.
struct Update {
    removals: Vec<(usize, Option<Node>)>,
    inserts: Vec<(usize, Option<Node>)>,
    schedule: Schedule,
}

// ── the control side ────────────────────────────────────────────────────

struct NodeInfo {
    ports: Vec<Port>,
    latency: u32,
    outlet: bool,
    meter: Meter,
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
    nodes: BTreeMap<NodeId, NodeInfo>,
    edges: Vec<Edge>,
    /// Added since the last commit.
    staged: Vec<Node>,
    /// Removed since the last commit.
    removed: Vec<NodeId>,
    free: Vec<u32>,
    generations: Vec<u32>,
    /// The delayed connections in the schedule last sent, and where.
    running: HashMap<(Edge, u32), (usize, usize)>,
    order: Vec<NodeId>,
    latency: u32,
    updates: rtrb::Producer<Box<Update>>,
    returns: rtrb::Consumer<Box<Update>>,
    pending: usize,
    thread: Meter,
    late: Meter,
    reported: HashMap<Option<NodeId>, BlockStats>,
}

impl GraphController {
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

    fn insert(&mut self, processor: Box<dyn Processor>, outlet: bool) -> Result<NodeId, GraphError> {
        let capacity = self.generations.len();
        let slot = self.free.pop().ok_or(GraphError::Full { capacity })?;
        let generation = self.generations.get_mut(slot as usize).map(|generation| {
            *generation += 1;
            *generation
        });
        let id = NodeId {
            slot,
            generation: generation.expect("a free slot is one the graph was made with"),
        };
        let ports = processor.ports().to_vec();
        let latency = processor.latency();
        let (meter, recorder) = rt::block_meter(processor.name());
        // lean-0.1.1: `set_latency` is `#[doc(hidden)]` in lean-0.1.0; a host
        // of `dyn` processors needs it public (spikes/processor-graph/architect-changes.patch).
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
                ports,
                latency,
                outlet,
                meter,
            },
        );
        self.staged.push(node);
        Ok(id)
    }

    /// Remove a processor and its connections. It stops at the next commit.
    pub fn remove(&mut self, id: NodeId) -> Result<(), GraphError> {
        self.nodes.remove(&id).ok_or(GraphError::UnknownNode(id))?;
        self.edges.retain(|edge| edge.from != id && edge.to != id);
        self.reported.remove(&Some(id));
        match self.staged.iter().position(|node| node.id == id) {
            Some(n) => {
                self.staged.swap_remove(n);
                self.free.push(id.slot);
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
        self.collect();
        if self.pending >= CHANGES_IN_FLIGHT {
            return Err(GraphError::Busy { pending: self.pending });
        }
        let nodes: Vec<compile::Node<NodeId>> = self
            .nodes
            .iter()
            .map(|(id, info)| compile::Node {
                id: *id,
                latency: info.latency,
                outlet: info.outlet,
            })
            .collect();
        let pairs: Vec<(NodeId, NodeId)> = self.edges.iter().map(|edge| (edge.from, edge.to)).collect();
        let plan = compile::plan(&nodes, &pairs);

        let mut running = HashMap::new();
        let mut steps = Vec::with_capacity(plan.order.len());
        for (s, id) in plan.order.iter().enumerate() {
            let mut links = Vec::new();
            for (n, edge) in self.edges.iter().enumerate().filter(|(_, edge)| edge.to == *id) {
                let delay = plan.delays.get(n).copied().unwrap_or(0);
                let kind = self.kind(edge);
                let (delayed, carry) = match (delay, kind) {
                    (1.., Some(kind)) => {
                        running.insert((*edge, delay), (s, links.len()));
                        let delayed = Delayed {
                            line: DelayLine::new(kind, delay, &self.format),
                            scratch: PortBuffer::new(kind, &self.format),
                        };
                        (Some(delayed), self.running.get(&(*edge, delay)).copied())
                    }
                    _ => (None, None),
                };
                links.push(Link {
                    from: edge.from.slot as usize,
                    output: edge.output,
                    input: edge.input,
                    delay: delayed,
                    carry,
                });
            }
            steps.push(Step {
                slot: id.slot as usize,
                links,
            });
        }

        let update = Box::new(Update {
            removals: self.removed.iter().map(|id| (id.slot as usize, None)).collect(),
            inserts: self.staged.drain(..).map(|node| (node.id.slot as usize, Some(node))).collect(),
            schedule: Schedule {
                steps,
                latency: plan.latency,
            },
        });
        if self.updates.push(update).is_err() {
            unreachable!("fewer than CHANGES_IN_FLIGHT are pending, so the queue has room");
        }
        self.pending += 1;
        self.free.extend(self.removed.drain(..).map(|id| id.slot));
        self.running = running;
        self.order = plan.order;
        self.latency = plan.latency;
        Ok(())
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
        let mut collected = 0;
        while let Ok(update) = self.returns.pop() {
            drop(update);
            collected += 1;
        }
        self.pending = self.pending.saturating_sub(collected);
        collected
    }

    /// How far the graph's outputs are behind its sources, in frames, as of
    /// the last commit.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Every meter, in the order things run: the whole graph, each processor,
    /// and how late the thread was woken.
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

// ── the real-time side ──────────────────────────────────────────────────

/// The real-time half. One thread owns it and calls
/// [`process`](Self::process) once per block.
pub struct GraphProcessor {
    max_frames: u32,
    slots: Vec<Option<Node>>,
    schedule: Schedule,
    updates: rtrb::Consumer<Box<Update>>,
    returns: rtrb::Producer<Box<Update>>,
    thread: BlockRecorder,
    late: BlockRecorder,
    applied: u64,
}

impl GraphProcessor {
    /// Run one block through the whole graph. Real-time safe: no
    /// allocation, no freeing, no lock, no waiting.
    pub fn process(&mut self, block: &Block) -> Result<(), TooLong> {
        if block.frames > self.max_frames {
            return Err(TooLong {
                frames: block.frames,
                max: self.max_frames,
            });
        }
        let budget = block.budget_nanos();
        let slots = &mut self.slots;
        let schedule = &mut self.schedule;
        let (updates, returns, applied) = (&mut self.updates, &mut self.returns, &mut self.applied);
        self.thread.time(budget, || {
            while let Ok(update) = updates.pop() {
                apply(slots, schedule, update, returns);
                *applied += 1;
            }
            for step in &mut schedule.steps {
                run(slots, step, block, budget);
            }
        });
        Ok(())
    }

    /// Run one block, then copy what outlet `outlet` produced into `out`:
    /// what a device's callback does each block. Real-time safe.
    pub fn process_into<M: Media>(&mut self, block: &Block, outlet: NodeId, out: &mut M::Buffer) -> Result<(), TooLong> {
        self.process(block)?;
        M::clear(out, block.frames);
        if let Some(from) = self.output::<M>(outlet, 0) {
            M::merge(out, from, block.frames);
        }
        Ok(())
    }

    /// Record how late the thread was woken for this block, against the
    /// block's own length. The loop that waits for the device calls it.
    pub fn woke_late(&self, nanos: u64, budget_nanos: u64) {
        self.late.record(nanos, budget_nanos);
    }

    /// Output `port` of `node` as kind `M`, as the last block left it: how
    /// the device loop reads an outlet.
    pub fn output<M: Media>(&self, node: NodeId, port: usize) -> Option<&M::Buffer> {
        let found = self.slots.get(node.slot as usize)?.as_ref()?;
        if found.id != node {
            return None;
        }
        found.outputs.get(port)?.get::<M>()
    }

    /// How many committed changes have been taken in.
    pub fn changes_applied(&self) -> u64 {
        self.applied
    }

    /// The latency of the schedule running now.
    pub fn latency(&self) -> u32 {
        self.schedule.latency
    }
}

/// Take one change in: swap the removed processors out and the new ones in,
/// swap the schedule, carry over what's in flight in unchanged delays, and
/// send the box back holding everything replaced.
fn apply(slots: &mut [Option<Node>], schedule: &mut Schedule, mut update: Box<Update>, returns: &mut rtrb::Producer<Box<Update>>) {
    for (slot, held) in update.removals.iter_mut().chain(update.inserts.iter_mut()) {
        if let Some(place) = slots.get_mut(*slot) {
            std::mem::swap(place, held);
        }
    }
    std::mem::swap(schedule, &mut update.schedule);
    let old = &mut update.schedule;
    for link in schedule.steps.iter_mut().flat_map(|step| step.links.iter_mut()) {
        if let Some((s, l)) = link.carry
            && let Some(previous) = old.steps.get_mut(s).and_then(|step| step.links.get_mut(l))
        {
            std::mem::swap(&mut link.delay, &mut previous.delay);
        }
    }
    // The queue back has room for every change in flight, so this only fails
    // once the controller is gone, when nobody is left to free it anyway.
    if let Err(rtrb::PushError::Full(update)) = returns.push(update) {
        drop(update);
    }
}

/// One processor's turn: fill its inputs from what feeds them, empty its
/// outputs, and time one `process` call.
fn run(slots: &mut [Option<Node>], step: &mut Step, block: &Block, budget: u64) {
    let frames = block.frames;
    if let Some(Some(node)) = slots.get_mut(step.slot) {
        node.inputs.iter_mut().for_each(|input| input.clear(frames));
        node.outputs.iter_mut().for_each(|output| output.clear(frames));
    }
    for link in &mut step.links {
        let Ok([Some(to), Some(from)]) = slots.get_disjoint_mut([step.slot, link.from]) else {
            continue;
        };
        let (Some(source), Some(input)) = (from.outputs.get(link.output), to.inputs.get_mut(link.input)) else {
            continue;
        };
        match &mut link.delay {
            None => input.merge_from(source, frames),
            Some(Delayed { line, scratch }) => {
                scratch.clear(frames);
                scratch.merge_from(source, frames);
                line.apply(scratch, frames);
                input.merge_from(scratch, frames);
            }
        }
    }
    if let Some(Some(Node {
        processor,
        inputs,
        outputs,
        recorder,
        ..
    })) = slots.get_mut(step.slot)
    {
        recorder.time(budget, || {
            processor.process(block, &Inputs::new(inputs), &mut Outputs::new(outputs))
        });
    }
}
