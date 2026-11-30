//! The control side's arithmetic, as pure functions over plain values: the
//! order processors run in, and how long each connection is delayed so that
//! everything feeding a processor arrives together.

use std::collections::{BTreeMap, BTreeSet};

/// A processor as the plan sees it.
#[derive(Debug, Clone, Copy)]
pub struct Node<Id> {
    pub id: Id,
    /// The frames it delays its output by.
    pub latency: u32,
    /// Whether it's one of the graph's outputs. Outputs are aligned with
    /// each other, so audio, MIDI, DMX and video leave the graph together.
    pub outlet: bool,
}

/// What a graph compiles to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan<Id> {
    /// Every processor, each after everything that feeds it.
    pub order: Vec<Id>,
    /// For each connection, in the order given: how many frames it's delayed.
    pub delays: Vec<u32>,
    /// How many frames the graph's outputs are behind its sources.
    pub latency: u32,
}

/// The order to run `nodes` in, the delay on each of `edges` (from, to),
/// and the graph's latency.
///
/// A processor's inputs arrive when the latest of them does; every earlier
/// connection into it is delayed by the difference. Then every outlet is
/// delayed to the latest outlet, so all the graph's outputs line up.
pub fn plan<Id: Copy + Ord>(nodes: &[Node<Id>], edges: &[(Id, Id)]) -> Plan<Id> {
    let ids: Vec<Id> = nodes.iter().map(|node| node.id).collect();
    let order = order(&ids, edges);
    let latency: BTreeMap<Id, u32> = nodes.iter().map(|node| (node.id, node.latency)).collect();
    let outlets: BTreeSet<Id> = nodes.iter().filter(|node| node.outlet).map(|node| node.id).collect();
    let mut into: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for (from, to) in edges {
        into.entry(*to).or_default().push(*from);
    }

    // When each processor's inputs arrive, with the outlets raised to `aligned`.
    let arrivals = |aligned: u32| {
        let mut arrival: BTreeMap<Id, u32> = BTreeMap::new();
        for id in &order {
            let fed = into
                .get(id)
                .into_iter()
                .flatten()
                .map(|from| arrival.get(from).copied().unwrap_or(0) + latency.get(from).copied().unwrap_or(0))
                .max()
                .unwrap_or(0);
            arrival.insert(*id, if outlets.contains(id) { fed.max(aligned) } else { fed });
        }
        arrival
    };
    let latest_outlet = |arrival: &BTreeMap<Id, u32>| outlets.iter().filter_map(|id| arrival.get(id).copied()).max().unwrap_or(0);

    let arrival = arrivals(latest_outlet(&arrivals(0)));
    let leaves = |id: &Id| arrival.get(id).copied().unwrap_or(0) + latency.get(id).copied().unwrap_or(0);
    let delays = edges
        .iter()
        .map(|(from, to)| arrival.get(to).copied().unwrap_or(0).saturating_sub(leaves(from)))
        .collect();
    Plan {
        latency: latest_outlet(&arrival),
        order,
        delays,
    }
}

/// `nodes` in an order where each comes after everything that feeds it.
/// Ties go to the smaller id, so the same graph always runs the same way.
/// A node on a loop never becomes ready and is left out; connecting refuses
/// loops, so in a graph that never happens.
pub fn order<Id: Copy + Ord>(nodes: &[Id], edges: &[(Id, Id)]) -> Vec<Id> {
    let mut waiting: BTreeMap<Id, usize> = nodes.iter().map(|id| (*id, 0)).collect();
    let mut out_of: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for (from, to) in edges {
        if let Some(count) = waiting.get_mut(to) {
            *count += 1;
        }
        out_of.entry(*from).or_default().push(*to);
    }
    let mut ready: BTreeSet<Id> = waiting.iter().filter(|(_, count)| **count == 0).map(|(id, _)| *id).collect();
    let mut order = Vec::with_capacity(nodes.len());
    while let Some(id) = ready.pop_first() {
        order.push(id);
        for to in out_of.get(&id).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(to) {
                *count -= 1;
                if *count == 0 {
                    ready.insert(*to);
                }
            }
        }
    }
    order
}

/// Whether `to` can be reached from `from` by following `edges`.
pub fn reaches<Id: Copy + Ord>(edges: &[(Id, Id)], from: Id, to: Id) -> bool {
    let (mut seen, mut todo) = (BTreeSet::new(), vec![from]);
    while let Some(next) = todo.pop() {
        if next == to {
            return true;
        }
        if seen.insert(next) {
            todo.extend(edges.iter().filter(|(a, _)| *a == next).map(|(_, b)| *b));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, latency: u32) -> Node<u32> {
        Node {
            id,
            latency,
            outlet: false,
        }
    }

    fn outlet(id: u32) -> Node<u32> {
        Node {
            id,
            latency: 0,
            outlet: true,
        }
    }

    #[test]
    fn each_processor_runs_after_everything_that_feeds_it() {
        // 4 feeds 2 and 3, which both feed 1.
        let order = order(&[1, 2, 3, 4], &[(4, 2), (4, 3), (2, 1), (3, 1)]);
        assert_eq!(order, [4, 2, 3, 1]);
    }

    #[test]
    fn two_paths_of_different_latency_arrive_together() {
        // 1 → 2 (latency 100) → 4, and 1 → 3 (latency 0) → 4.
        let plan = plan(
            &[node(1, 0), node(2, 100), node(3, 0), outlet(4)],
            &[(1, 2), (1, 3), (2, 4), (3, 4)],
        );
        assert_eq!(plan.delays, [0, 0, 0, 100], "only the short path is delayed");
        assert_eq!(plan.latency, 100);
    }

    #[test]
    fn a_sidechain_is_compensated_like_any_other_input() {
        // 1 → 2 (latency 64) → 3's main input; 1 → 3's sidechain directly.
        let plan = plan(&[node(1, 0), node(2, 64), node(3, 0), outlet(4)], &[(1, 2), (2, 3), (1, 3), (3, 4)]);
        assert_eq!(plan.delays, [0, 0, 64, 0]);
    }

    #[test]
    fn every_outlet_is_aligned_to_the_latest() {
        // Audio through 30 frames of latency to 3; DMX straight from 4 to 5.
        let plan = plan(
            &[node(1, 0), node(2, 30), outlet(3), node(4, 0), outlet(5)],
            &[(1, 2), (2, 3), (4, 5)],
        );
        assert_eq!(plan.delays, [0, 0, 30], "the DMX outlet waits for the audio");
        assert_eq!(plan.latency, 30);
    }

    #[test]
    fn latencies_add_up_along_a_path() {
        let plan = plan(&[node(1, 10), node(2, 20), outlet(3), outlet(4)], &[(1, 2), (2, 3), (1, 4)]);
        assert_eq!((plan.delays.as_slice(), plan.latency), ([0, 0, 20].as_slice(), 30));
    }

    #[test]
    fn a_loop_is_found_before_it_is_made() {
        let edges = [(1, 2), (2, 3)];
        assert!(reaches(&edges, 1, 3));
        assert!(!reaches(&edges, 3, 1), "so 3 → 1 may not be added... ");
        assert!(reaches(&edges, 2, 3), "...and 3 → 2 would close a loop");
    }

    #[test]
    fn a_graph_with_no_outlets_has_no_latency() {
        assert_eq!(plan(&[node(1, 50)], &[]).latency, 0);
    }
}
