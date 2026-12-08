//! The processor graph, as values: what a graph is, the rule for each
//! connection, how one graph differs from the next, and the service that
//! hands a new graph to the audio thread.
//!
//! - [`Description`]: a graph as plain values, its nodes named by a key the
//!   describer chooses (a role in the project, a test's number) and its
//!   [`Connection`]s typed by port name. [`Description::check`] is the
//!   rule every graph keeps, given each node's [`Port`]s: an output into an
//!   input of the same media ([`processor::ConnectError`]), no second source
//!   into an input whose media can't merge, no loop, no connection twice.
//! - [`Changes`]: what turns one description into the next
//!   ([`Description::changes_to`]): nodes to remove and add, connections to
//!   break and make. Whoever builds the real graph applies only these, so
//!   an edit to one track touches one track's processors.
//! - [`Graph`]: the service. Add and remove processors, connect and
//!   disconnect ports, each refused with a [`GraphError`] and nothing
//!   changed; [`commit`](Graph::commit) hands the graph as it now stands to
//!   the real-time side. `graph-engine` is the real one, `graph-fake` keeps
//!   the same promises in memory (`graph-conformance`).
//!
//! The errors are the spike's (`spikes/processor-graph/DESIGN.md`, "The
//! contract, as decided"), moved here from `graph-engine` so a caller
//! names the contract, never the implementation.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;

use processor::{ConnectError, Direction, Port, Processor};

/// A processor in a running graph. Stays valid until it's removed; an id is
/// never reused for another processor (its generation goes up).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    slot: u32,
    generation: u32,
}

impl NodeId {
    /// The processor in `slot`, the `generation`th to sit there.
    pub const fn new(slot: u32, generation: u32) -> NodeId {
        NodeId { slot, generation }
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.slot, self.generation)
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Why a change to a graph was refused, naming nodes by `N`: a running
/// graph's [`NodeId`], or a description's key. Every one is found on the
/// control side, before anything reaches the real-time thread, and leaves
/// the graph as it was.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError<N: fmt::Debug = NodeId> {
    #[error("there's no processor {0:?} in the graph")]
    UnknownNode(N),
    #[error("processor {node:?} has no {direction:?} port called `{port}`")]
    UnknownPort { node: N, port: String, direction: Direction },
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

/// One connection: output `output` of `from` into input `input` of `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Connection<K> {
    pub from: K,
    pub output: &'static str,
    pub to: K,
    pub input: &'static str,
}

impl<K> Connection<K> {
    pub const fn new(from: K, output: &'static str, to: K, input: &'static str) -> Connection<K> {
        Connection { from, output, to, input }
    }
}

/// A graph as values: its nodes, each named once by a key, and its
/// connections in the order they're made. The order matters where several
/// sources merge into one input: the first connected comes first.
///
/// Built through [`node`](Self::node) and [`connect`](Self::connect), any
/// key: each is looked for in what's there (a scan). Keys that are `Ord`
/// can be built through [`node_ordered`](Self::node_ordered) and
/// [`connect_ordered`](Self::connect_ordered) instead, which keep an
/// ordered index beside the lists (made on first use, dropped by anything
/// that changes the lists without it): a whole song's graph (hundreds of
/// connections) is described without the scans. The index is never part
/// of what the description is: equality is the lists'.
#[derive(Debug, Clone)]
pub struct Description<K> {
    nodes: Vec<K>,
    connections: Vec<Connection<K>>,
    index: Option<Index<K>>,
}

/// The ordered index of a description's nodes and connections.
#[derive(Debug, Clone)]
struct Index<K> {
    nodes: alloc::collections::BTreeSet<K>,
    connections: alloc::collections::BTreeSet<Connection<K>>,
}

impl<K: PartialEq> PartialEq for Description<K> {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes && self.connections == other.connections
    }
}

impl<K: Eq> Eq for Description<K> {}

impl<K> Default for Description<K> {
    fn default() -> Self {
        Description {
            nodes: Vec::new(),
            connections: Vec::new(),
            index: None,
        }
    }
}

impl<K: Clone + PartialEq + fmt::Debug> Description<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a node. Adding one that's there already changes nothing.
    pub fn node(&mut self, key: K) -> &mut Self {
        if !self.nodes.contains(&key) {
            self.nodes.push(key);
            self.index = None;
        }
        self
    }

    /// Connect two ports. Both nodes are added if they aren't there; a
    /// connection made twice is kept once.
    pub fn connect(&mut self, from: K, output: &'static str, to: K, input: &'static str) -> &mut Self {
        self.node(from.clone()).node(to.clone());
        let connection = Connection::new(from, output, to, input);
        if !self.connections.contains(&connection) {
            self.connections.push(connection);
            self.index = None;
        }
        self
    }

    pub fn nodes(&self) -> &[K] {
        &self.nodes
    }

    pub fn connections(&self) -> &[Connection<K>] {
        &self.connections
    }

    pub fn has_node(&self, key: &K) -> bool {
        self.nodes.contains(key)
    }

    /// The connections into `key`, in the order they were made.
    pub fn into_node<'a>(&'a self, key: &'a K) -> impl Iterator<Item = &'a Connection<K>> + 'a {
        self.connections.iter().filter(move |connection| connection.to == *key)
    }

    /// The rule every graph keeps, given each node's ports (`None` for a
    /// node nobody can make): every port named exists and faces the right
    /// way, carries the same media at both ends, an input whose media can't
    /// merge has one source, and nothing loops. The first broken rule, in
    /// connection order.
    pub fn check<'p>(&self, ports: impl Fn(&K) -> Option<&'p [Port]>) -> Result<(), GraphError<K>> {
        for key in &self.nodes {
            ports(key).ok_or_else(|| GraphError::UnknownNode(key.clone()))?;
        }
        for (n, connection) in self.connections.iter().enumerate() {
            let earlier = &self.connections[..n];
            let from = port(&ports, &connection.from, connection.output, Direction::Output)?;
            let to = port(&ports, &connection.to, connection.input, Direction::Input)?;
            check_connection(earlier, connection, from, to)?;
        }
        Ok(())
    }

    /// What turns this graph into `next`: the nodes it lacks and has extra,
    /// and the connections to break and make. A removed node takes its
    /// connections with it, so they aren't listed. Added nodes and new
    /// connections are in `next`'s order.
    pub fn changes_to(&self, next: &Description<K>) -> Changes<K> {
        Changes {
            remove: self.nodes.iter().filter(|key| !next.has_node(key)).cloned().collect(),
            add: next.nodes.iter().filter(|key| !self.has_node(key)).cloned().collect(),
            disconnect: self
                .connections
                .iter()
                .filter(|connection| !next.connections.contains(connection))
                .filter(|connection| next.has_node(&connection.from) && next.has_node(&connection.to))
                .cloned()
                .collect(),
            connect: next
                .connections
                .iter()
                .filter(|connection| !self.connections.contains(connection))
                .cloned()
                .collect(),
        }
    }

    /// This graph with `changes` made, in the order a builder makes them:
    /// break, remove, add, connect.
    pub fn with(&self, changes: &Changes<K>) -> Description<K> {
        let mut next = self.clone();
        next.index = None;
        next.connections.retain(|connection| !changes.disconnect.contains(connection));
        next.nodes.retain(|key| !changes.remove.contains(key));
        next.connections
            .retain(|connection| next.nodes.contains(&connection.from) && next.nodes.contains(&connection.to));
        for key in &changes.add {
            next.node(key.clone());
        }
        for connection in &changes.connect {
            next.connect(connection.from.clone(), connection.output, connection.to.clone(), connection.input);
        }
        next
    }
}

impl<K: Clone + Ord + fmt::Debug> Description<K> {
    /// The index, made from the lists when there isn't one.
    fn index(&mut self) -> &mut Index<K> {
        let (nodes, connections) = (&self.nodes, &self.connections);
        self.index.get_or_insert_with(|| Index {
            nodes: nodes.iter().cloned().collect(),
            connections: connections.iter().cloned().collect(),
        })
    }

    /// [`node`](Self::node), through the ordered index.
    pub fn node_ordered(&mut self, key: K) -> &mut Self {
        if self.index().nodes.insert(key.clone()) {
            self.nodes.push(key);
        }
        self
    }

    /// [`connect`](Self::connect), through the ordered index.
    pub fn connect_ordered(&mut self, from: K, output: &'static str, to: K, input: &'static str) -> &mut Self {
        self.node_ordered(from.clone()).node_ordered(to.clone());
        let connection = Connection::new(from, output, to, input);
        if self.index().connections.insert(connection.clone()) {
            self.connections.push(connection);
        }
        self
    }

    /// [`changes_to`](Self::changes_to), the same changes in the same
    /// order, found through ordered sets rather than by scanning: for a
    /// whole song's graph against another's (going to another song of a
    /// setlist), where the scans took most of the time.
    pub fn diff(&self, next: &Description<K>) -> Changes<K> {
        use alloc::collections::BTreeSet;
        let (mine, theirs): (BTreeSet<&K>, BTreeSet<&K>) = (self.nodes.iter().collect(), next.nodes.iter().collect());
        let (made, making): (BTreeSet<&Connection<K>>, BTreeSet<&Connection<K>>) =
            (self.connections.iter().collect(), next.connections.iter().collect());
        Changes {
            remove: self.nodes.iter().filter(|key| !theirs.contains(key)).cloned().collect(),
            add: next.nodes.iter().filter(|key| !mine.contains(key)).cloned().collect(),
            disconnect: self
                .connections
                .iter()
                .filter(|connection| !making.contains(connection))
                .filter(|connection| theirs.contains(&connection.from) && theirs.contains(&connection.to))
                .cloned()
                .collect(),
            connect: next
                .connections
                .iter()
                .filter(|connection| !made.contains(connection))
                .cloned()
                .collect(),
        }
    }
}

/// Port `name` of `node`, facing `direction`.
fn port<'p, K: Clone + fmt::Debug>(
    ports: &impl Fn(&K) -> Option<&'p [Port]>,
    node: &K,
    name: &str,
    direction: Direction,
) -> Result<Port, GraphError<K>> {
    ports(node)
        .ok_or_else(|| GraphError::UnknownNode(node.clone()))?
        .iter()
        .find(|port| port.direction == direction && port.name == name)
        .copied()
        .ok_or_else(|| GraphError::UnknownPort {
            node: node.clone(),
            port: name.into(),
            direction,
        })
}

/// The rule for one more connection, beside `earlier` ones, between ports
/// already found: the media match ([`Port::can_feed`]), it isn't made
/// twice, an input that can't merge has one source, and it makes no loop.
/// The one rule a real graph and a fake both apply.
pub fn check_connection<K: Clone + PartialEq + fmt::Debug>(
    earlier: &[Connection<K>],
    connection: &Connection<K>,
    from: Port,
    to: Port,
) -> Result<(), GraphError<K>> {
    from.can_feed(&to)?;
    if earlier.contains(connection) {
        return Err(GraphError::AlreadyConnected);
    }
    if !from.kind.fan_in()
        && earlier
            .iter()
            .any(|other| other.to == connection.to && other.input == connection.input)
    {
        return Err(GraphError::FanIn { media: from.kind.name() });
    }
    if reaches(earlier, &connection.to, &connection.from) {
        return Err(GraphError::Loop);
    }
    Ok(())
}

/// Whether `to` can be reached from `from` along `connections` (a node
/// reaches itself).
pub fn reaches<K: PartialEq>(connections: &[Connection<K>], from: &K, to: &K) -> bool {
    let mut seen: Vec<&K> = Vec::new();
    let mut next: Vec<&K> = alloc::vec![from];
    while let Some(at) = next.pop() {
        if at == to {
            return true;
        }
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        next.extend(connections.iter().filter(|c| c.from == *at).map(|c| &c.to));
    }
    false
}

/// What turns one [`Description`] into another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes<K> {
    pub remove: Vec<K>,
    pub add: Vec<K>,
    pub disconnect: Vec<Connection<K>>,
    pub connect: Vec<Connection<K>>,
}

impl<K> Changes<K> {
    pub fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.add.is_empty() && self.disconnect.is_empty() && self.connect.is_empty()
    }
}

/// A graph being built on the control side and handed to the real-time
/// side whole. Every change is checked as it's made and a bad one is
/// refused with nothing changed; nothing reaches the audio thread until
/// [`commit`](Graph::commit).
///
/// Not an `architect::service`: it takes boxed processors, which no front
/// end can send. Only an assembly holds one.
pub trait Graph {
    /// Add a processor. It runs from the next commit.
    fn add(&mut self, processor: Box<dyn Processor>) -> Result<NodeId, GraphError>;

    /// Remove a processor and its connections. It stops at the next commit.
    fn remove(&mut self, node: NodeId) -> Result<(), GraphError>;

    /// Connect output `output` of `from` to input `input` of `to`, by the
    /// rule in [`check_connection`].
    fn connect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError>;

    fn disconnect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError>;

    /// Hand the graph as it now stands to the real-time side, which takes it
    /// at its next block. Refused with [`GraphError::Busy`] while too many
    /// earlier ones are still waiting.
    fn commit(&mut self) -> Result<(), GraphError>;

    /// The processors and connections as the next commit will hand over
    /// (outlets included), by node id.
    fn description(&self) -> Description<NodeId>;
}

#[cfg(test)]
mod tests;
