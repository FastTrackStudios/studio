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
mod pool;

pub use pool::{WorkerPriority, WorkerReading, Workers, workers_for_this_machine};
mod compile;
mod outlet;

use std::collections::{BTreeMap, HashMap};

use architect::rt::{self, BlockRecorder, BlockStats, Meter};
use audio::Audio;
use graph::{Description, GraphError, NodeId, TooLong};
use processor::{DelayLine, Direction, Format, Inputs, Kind, Media, Outputs, Port, PortBuffer, Processor};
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
        let depth = fed.into_iter().filter_map(|from| depth_of.get(&from)).map(|d| d + 1).max().unwrap_or(0);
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
        format,
        nodes: BTreeMap::new(),
        edges: Vec::new(),
        staged: Vec::new(),
        removed: Vec::new(),
        free: (0..capacity as u32).rev().collect(),
        generations: vec![0; capacity],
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
        pool,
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
    /// The steps by depth (one past the deepest step feeding it), each
    /// depth's in schedule order: what can run side by side ([`pool`]).
    depths: Vec<Vec<usize>>,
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
    /// The same connection at another delay: what its line still holds is
    /// moved into this one, so the path jumps by the difference and no more.
    transfer: Option<(usize, usize)>,
    /// A sound connection's delay, in place of `delay`: one that changes
    /// fades as the old engine's did ([`audio_line`]), never a cut.
    audio: Option<audio_line::AudioLine>,
    /// Whether it has run a block: a change fades only on a connection
    /// that has played (one the graph hasn't run since starts at its delay,
    /// as the old engine's primed render did).
    ran: bool,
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
    /// The latency compensated for each processor from this update's first
    /// block, by slot: every processor added, and every one whose latency
    /// changed ([`GraphController::set_latency`]).
    grants: Vec<(usize, u32)>,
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
    /// Each connection's place and delay in the running schedule.
    placed: HashMap<Edge, (usize, usize, u32)>,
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
        let id = NodeId::new(slot, generation.expect("a free slot is one the graph was made with"));
        let ports = processor.ports().to_vec();
        let latency = processor.latency();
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
        self.returns
            .reserve()
            .map_err(|busy| GraphError::Busy { pending: busy.in_flight })?;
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
        let mut placed = HashMap::new();
        let mut steps = Vec::with_capacity(plan.order.len());
        for (s, id) in plan.order.iter().enumerate() {
            let mut links = Vec::new();
            for (n, edge) in self.edges.iter().enumerate().filter(|(_, edge)| edge.to == *id) {
                let delay = plan.delays.get(n).copied().unwrap_or(0);
                let kind = self.kind(edge);
                placed.insert(*edge, (s, links.len(), delay));
                let before = self.placed.get(edge).copied();
                // Sound: a line that changes its delay without a click.
                let was = before.map(|(_, _, was)| was);
                if kind == Some(processor::Kind::of::<Audio>()) && (delay > 0 || was.is_some_and(|was| was != delay)) {
                    if delay > 0 {
                        running.insert((*edge, delay), (s, links.len()));
                    }
                    let carry = self.running.get(&(*edge, delay)).copied().filter(|_| was == Some(delay));
                    let (line, transfer) = match was {
                        Some(was) if was != delay => (
                            audio_line::AudioLine::changing(was, delay, &self.format),
                            before.map(|(at, link, _)| (at, link)),
                        ),
                        _ => (audio_line::AudioLine::new(delay, &self.format), None),
                    };
                    links.push(Link {
                        from: edge.from.slot() as usize,
                        output: edge.output,
                        input: edge.input,
                        delay: None,
                        carry,
                        transfer,
                        audio: Some(line),
                        ran: false,
                    });
                    continue;
                }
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
                // The same connection, delayed differently before: carry
                // what its old line holds into this one.
                let transfer = match (carry, before) {
                    (None, Some((at, link, was))) if was > 0 && was != delay && delayed.is_some() => Some((at, link)),
                    _ => None,
                };
                links.push(Link {
                    from: edge.from.slot() as usize,
                    output: edge.output,
                    input: edge.input,
                    delay: delayed,
                    carry,
                    transfer,
                    audio: None,
                    ran: false,
                });
            }
            steps.push(Step {
                slot: id.slot() as usize,
                links,
            });
        }

        // Each step's depth: one past the deepest step feeding it.
        let mut depths: Vec<Vec<usize>> = Vec::new();
        let fed = steps.iter().map(|step| (step.slot, step.links.iter().map(|link| link.from)));
        for (s, depth) in depths_of(fed).into_iter().enumerate() {
            if depths.len() <= depth {
                depths.resize_with(depth + 1, Vec::new);
            }
            depths[depth].push(s);
        }

        let inserts: Vec<(usize, Option<Node>)> = self.staged.drain(..).map(|node| (node.id.slot() as usize, Some(node))).collect();
        let granted = inserts.iter().filter_map(|(_, node)| node.as_ref().map(|node| node.id)).chain(self.regranted.drain(..));
        let grants = granted
            .filter_map(|id| self.nodes.get(&id).map(|info| (id.slot() as usize, info.latency)))
            .collect();
        let update = Box::new(Update {
            removals: self.removed.iter().map(|id| (id.slot() as usize, None)).collect(),
            inserts,
            schedule: Schedule {
                steps,
                latency: plan.latency,
                depths,
            },
            grants,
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

/// The real-time half. One thread owns it and calls
/// [`process`](Self::process) once per block.
pub struct GraphProcessor {
    max_frames: u32,
    slots: Vec<Option<Node>>,
    schedule: Schedule,
    updates: rtrb::Consumer<Box<Update>>,
    returns: rt::GiveBack<Box<Update>>,
    thread: BlockRecorder,
    late: BlockRecorder,
    applied: u64,
    pool: pool::Pool,
}

/// One depth of a block: the steps a [`pool::Pool`] runs side by side.
struct Depth<'a> {
    slots: *mut Option<Node>,
    len: usize,
    steps: *mut Step,
    indices: &'a [usize],
    block: &'a Block,
    budget: u64,
}

// SAFETY: the steps of one depth touch disjoint data: each its own node
// (`slots[step.slot]`, mutably) and its own links, and the outputs of the
// nodes feeding it (earlier depths, read only); a node is in one step only.
unsafe impl Sync for Depth<'_> {}

impl pool::Steps for Depth<'_> {
    fn run(&self, index: usize) {
        let s = self.indices[index];
        // SAFETY: see `Sync` above: step `s` is run once in this depth, and
        // nothing else touches it or its node while it runs.
        unsafe { run(self.slots, self.len, &mut *self.steps.add(s), self.block, self.budget) }
    }
}

impl GraphProcessor {
    /// How many workers run beside the real-time thread.
    pub fn workers(&self) -> usize {
        self.pool.workers()
    }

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
        let max_frames = self.max_frames;
        let pool = &mut self.pool;
        self.thread.time(budget, || {
            while let Ok(update) = updates.pop() {
                apply(slots, schedule, update, returns, max_frames);
                *applied += 1;
            }
            let (ptr, len) = (slots.as_mut_ptr(), slots.len());
            if pool.workers() == 0 {
                for step in &mut schedule.steps {
                    // SAFETY: one step at a time, on this thread.
                    unsafe { run(ptr, len, step, block, budget) };
                }
                return;
            }
            let steps = schedule.steps.as_mut_ptr();
            for indices in &schedule.depths {
                let depth = Depth {
                    slots: ptr,
                    len,
                    steps,
                    indices,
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
        let found = self.slots.get(node.slot() as usize)?.as_ref()?;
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
fn apply(slots: &mut [Option<Node>], schedule: &mut Schedule, mut update: Box<Update>, returns: &mut rt::GiveBack<Box<Update>>, max_frames: u32) {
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
            std::mem::swap(&mut link.audio, &mut previous.audio);
            link.ran = previous.ran;
        } else if let Some((s, l)) = link.transfer
            && let Some(next) = link.audio.as_mut()
        {
            match old.steps.get(s).and_then(|step| step.links.get(l)) {
                // It played: its sound changes over, faded.
                Some(previous) if previous.ran => {
                    if let Some(line) = &previous.audio {
                        next.take_over(line);
                    }
                    link.ran = true;
                }
                // Never played: nothing to fade from.
                _ => next.settle(),
            }
        } else if let Some((s, l)) = link.transfer
            && let Some(Some(previous)) = old.steps.get_mut(s).and_then(|step| step.links.get_mut(l)).map(|link| link.delay.as_mut())
            && let Some(next) = link.delay.as_mut()
        {
            transfer(previous, next, max_frames);
        }
    }
    // Every processor whose compensation changed hears it before this
    // block, so it moves on the same frame as the paths around it.
    for (slot, frames) in &update.grants {
        if let Some(Some(node)) = slots.get_mut(*slot) {
            node.processor.compensate(*frames);
            node.recorder.set_latency(*frames);
        }
    }
    // The queue back has room for every change in flight.
    returns.give(update);
}

/// One processor's turn: fill its inputs from what feeds them, empty its
/// outputs, and time one `process` call.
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

/// # Safety
///
/// `slots` points at `len` slots; while this runs nothing else touches
/// `slots[step.slot]`, and nothing writes the slots `step`'s links read.
unsafe fn run(slots: *mut Option<Node>, len: usize, step: &mut Step, block: &Block, budget: u64) {
    let frames = block.frames;
    if step.slot >= len {
        return;
    }
    // SAFETY: the caller's: this step's node is ours alone.
    let node = unsafe { &mut *slots.add(step.slot) };
    if let Some(node) = node.as_mut() {
        node.inputs.iter_mut().for_each(|input| input.clear(frames));
        node.outputs.iter_mut().for_each(|output| output.clear(frames));
    }
    for link in &mut step.links {
        if link.from >= len || link.from == step.slot {
            continue;
        }
        // SAFETY: the caller's: a feeding node is only read while we run.
        let (to, from) = unsafe { (&mut *slots.add(step.slot), &*slots.add(link.from)) };
        let (Some(to), Some(from)) = (to.as_mut(), from.as_ref()) else {
            continue;
        };
        let (Some(source), Some(input)) = (from.outputs.get(link.output), to.inputs.get_mut(link.input)) else {
            continue;
        };
        link.ran = true;
        if let Some(line) = &mut link.audio {
            input.merge_from(line.run(source, frames), frames);
            continue;
        }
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
    // SAFETY: as above.
    if let Some(Node {
        processor,
        inputs,
        outputs,
        recorder,
        ..
    }) = unsafe { &mut *slots.add(step.slot) }.as_mut()
    {
        recorder.time(budget, || {
            processor.process(block, &Inputs::new(inputs), &mut Outputs::new(outputs))
        });
    }
}
