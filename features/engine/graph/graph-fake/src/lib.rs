//! A graph for tests: it keeps the processors and connections it's given
//! and checks each change with the contract's rule, and nothing runs. A
//! commit is counted, never refused. It keeps the same promises as the
//! engine's graph (`graph-conformance`), so code that builds a graph can be
//! tested against it with no real-time thread.

use std::collections::BTreeMap;

use graph::{Connection, Description, Graph, GraphError, NodeId, check_connection};
use processor::{Direction, Port, Processor};

#[derive(Default)]
pub struct FakeGraph {
    nodes: BTreeMap<NodeId, (&'static str, Vec<Port>)>,
    connections: Vec<Connection<NodeId>>,
    next_slot: u32,
    /// How many times the graph was handed over.
    pub commits: usize,
}

impl FakeGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// The name of the processor at `node`, if it's there.
    pub fn name(&self, node: NodeId) -> Option<&'static str> {
        self.nodes.get(&node).map(|(name, _)| *name)
    }

    fn port(&self, node: NodeId, name: &str, direction: Direction) -> Result<Port, GraphError> {
        let (_, ports) = self.nodes.get(&node).ok_or(GraphError::UnknownNode(node))?;
        ports
            .iter()
            .find(|port| port.direction == direction && port.name == name)
            .copied()
            .ok_or_else(|| GraphError::UnknownPort {
                node,
                port: name.into(),
                direction,
            })
    }

    fn connection(&self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(Connection<NodeId>, Port, Port), GraphError> {
        let from_port = self.port(from, output, Direction::Output)?;
        let to_port = self.port(to, input, Direction::Input)?;
        Ok((Connection::new(from, from_port.name, to, to_port.name), from_port, to_port))
    }
}

impl Graph for FakeGraph {
    fn add(&mut self, processor: Box<dyn Processor>) -> Result<NodeId, GraphError> {
        // Every slot once: ids are never reused.
        let id = NodeId::new(self.next_slot, 1);
        self.next_slot += 1;
        self.nodes.insert(id, (processor.name(), processor.ports().to_vec()));
        Ok(id)
    }

    fn remove(&mut self, node: NodeId) -> Result<(), GraphError> {
        self.nodes.remove(&node).ok_or(GraphError::UnknownNode(node))?;
        self.connections
            .retain(|connection| connection.from != node && connection.to != node);
        Ok(())
    }

    fn connect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError> {
        let (connection, from_port, to_port) = self.connection(from, output, to, input)?;
        check_connection(&self.connections, &connection, from_port, to_port)?;
        self.connections.push(connection);
        Ok(())
    }

    fn disconnect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) -> Result<(), GraphError> {
        let (connection, ..) = self.connection(from, output, to, input)?;
        let n = self
            .connections
            .iter()
            .position(|other| *other == connection)
            .ok_or(GraphError::NotConnected)?;
        self.connections.remove(n);
        Ok(())
    }

    fn commit(&mut self) -> Result<(), GraphError> {
        self.commits += 1;
        Ok(())
    }

    fn description(&self) -> Description<NodeId> {
        let mut description = Description::new();
        for id in self.nodes.keys() {
            description.node(*id);
        }
        for connection in &self.connections {
            description.connect(connection.from, connection.output, connection.to, connection.input);
        }
        description
    }
}

#[cfg(test)]
mod tests;
