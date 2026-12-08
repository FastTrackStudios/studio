extern crate std;

use alloc::{string::ToString, vec, vec::Vec};

use processor::{ConnectError, Direction, Format, Media, Port};

use super::*;

/// Media that merges, standing for sound: nothing in it, so a graph can be
/// built of it without the audio crate.
struct Sound;

/// Media that can't merge, standing for pictures.
struct Picture;

macro_rules! empty_media {
    ($media:ident, $name:literal, $fan_in:literal) => {
        impl Media for $media {
            const NAME: &'static str = $name;
            const FAN_IN: bool = $fan_in;
            type Buffer = ();
            type Delay = ();
            fn buffer(_: &Format) {}
            fn clear(_: &mut (), _: u32) {}
            fn merge(_: &mut (), _: &(), _: u32) {}
            fn delay_line(_: u32, _: &Format) {}
            fn delay(_: &mut (), _: &mut (), _: u32) {}
        }
    };
}
empty_media!(Sound, "sound", true);
empty_media!(Picture, "picture", false);

const SOUND: &[Port] = &[Port::input::<Sound>("in"), Port::output::<Sound>("out")];
const PICTURE: &[Port] = &[Port::input::<Picture>("in"), Port::output::<Picture>("out")];

/// Nodes 0–9 carry sound, 10–19 pictures; anything else nobody can make.
fn ports(key: &u32) -> Option<&'static [Port]> {
    match key {
        0..10 => Some(SOUND),
        10..20 => Some(PICTURE),
        _ => None,
    }
}

fn chain(keys: &[u32]) -> Description<u32> {
    let mut description = Description::new();
    for pair in keys.windows(2) {
        description.connect(pair[0], "out", pair[1], "in");
    }
    description
}

#[test]
fn a_chain_of_sound_builds() {
    assert_eq!(chain(&[0, 1, 2]).check(ports), Ok(()));
    assert_eq!(chain(&[0, 1, 2]).nodes(), [0, 1, 2]);
}

#[test]
fn a_node_nobody_can_make_is_refused() {
    assert_eq!(chain(&[0, 99]).check(ports), Err(GraphError::UnknownNode(99)));
}

#[test]
fn a_port_that_isnt_there_is_refused() {
    let mut description = Description::new();
    description.connect(0, "sidechain", 1, "in");
    assert_eq!(
        description.check(ports),
        Err(GraphError::UnknownPort {
            node: 0,
            port: "sidechain".to_string(),
            direction: Direction::Output
        })
    );
}

#[test]
fn sound_into_a_picture_is_refused() {
    assert_eq!(
        chain(&[0, 10]).check(ports),
        Err(GraphError::Connect(ConnectError::KindMismatch {
            from: "sound",
            to: "picture"
        }))
    );
}

#[test]
fn two_sounds_merge_and_two_pictures_dont() {
    let mut sound = chain(&[0, 2]);
    sound.connect(1, "out", 2, "in");
    assert_eq!(sound.check(ports), Ok(()));

    let mut pictures = chain(&[10, 12]);
    pictures.connect(11, "out", 12, "in");
    assert_eq!(pictures.check(ports), Err(GraphError::FanIn { media: "picture" }));
}

#[test]
fn a_loop_is_refused() {
    let mut description = chain(&[0, 1, 2]);
    description.connect(2, "out", 0, "in");
    assert_eq!(description.check(ports), Err(GraphError::Loop));
}

#[test]
fn the_same_connection_twice_is_kept_once_but_refused_by_the_rule() {
    let mut description = chain(&[0, 1]);
    description.connect(0, "out", 1, "in");
    assert_eq!(description.connections().len(), 1);
    let connection = Connection::new(0, "out", 1, "in");
    assert_eq!(
        check_connection(&[connection], &connection, SOUND[1], SOUND[0]),
        Err(GraphError::AlreadyConnected)
    );
}

#[test]
fn no_change_is_an_empty_change() {
    let description = chain(&[0, 1, 2]);
    assert!(description.changes_to(&description).is_empty());
}

#[test]
fn changes_add_and_remove_only_what_differs() {
    let before = chain(&[0, 1, 2]);
    let after = chain(&[0, 3, 2]);
    let changes = before.changes_to(&after);
    assert_eq!(changes.remove, [1]);
    assert_eq!(changes.add, [3]);
    // 0→1 and 1→2 go with node 1.
    assert!(changes.disconnect.is_empty());
    assert_eq!(
        changes.connect,
        [Connection::new(0, "out", 3, "in"), Connection::new(3, "out", 2, "in")]
    );
}

#[test]
fn a_rerouted_connection_is_broken_and_made() {
    let before = chain(&[0, 1, 2]);
    let mut after = chain(&[0, 1]);
    after.connect(0, "out", 2, "in");
    let changes = before.changes_to(&after);
    assert_eq!(changes.disconnect, [Connection::new(1, "out", 2, "in")]);
    assert_eq!(changes.connect, [Connection::new(0, "out", 2, "in")]);
    assert!(changes.remove.is_empty() && changes.add.is_empty());
}

/// Every pair of graphs over four sound nodes, each a subset of the six
/// forward connections: the changes from one make the other.
#[test]
fn changes_always_turn_one_graph_into_the_other() {
    let all: Vec<Connection<u32>> = (0..4)
        .flat_map(|from| (from + 1..4).map(move |to| Connection::new(from, "out", to, "in")))
        .collect();
    let graph = |mask: u32| {
        let mut description = Description::new();
        description.node(0);
        for (_, connection) in all.iter().enumerate().filter(|(n, _)| mask & (1 << n) != 0) {
            description.connect(connection.from, connection.output, connection.to, connection.input);
        }
        description
    };
    let sorted = |description: &Description<u32>| {
        let mut nodes = description.nodes().to_vec();
        let mut connections = description.connections().to_vec();
        nodes.sort();
        connections.sort();
        (nodes, connections)
    };
    for a in 0..64 {
        for b in 0..64 {
            let (before, after) = (graph(a), graph(b));
            let made = before.with(&before.changes_to(&after));
            assert_eq!(sorted(&made), sorted(&after), "{a:06b} → {b:06b}");
            assert_eq!(made.check(ports), Ok(()));
        }
    }
}

#[test]
fn a_node_id_reads_as_slot_and_generation() {
    let id = NodeId::new(3, 2);
    assert_eq!((id.slot(), id.generation()), (3, 2));
    assert_eq!(std::format!("{id} {id:?}"), "3.2 3.2");
    assert_eq!(vec![id].len(), 1);
}

/// `diff` finds what `changes_to` finds, in the same order: nodes kept,
/// gone and new; connections kept, broken, made, and those a removed node
/// takes with it (not listed).
#[test]
fn diff_is_changes_to() {
    let mut before: Description<u32> = Description::new();
    before
        .connect(1, "out", 2, "in")
        .connect(2, "out", 3, "in")
        .connect(4, "out", 3, "in")
        .connect(1, "out", 5, "in");
    let mut after: Description<u32> = Description::new();
    after
        .connect(1, "out", 2, "in")
        .connect(6, "out", 3, "in")
        .connect(2, "out", 5, "in")
        .node(7);
    after.connect(1, "out", 5, "in");
    for (a, b) in [(&before, &after), (&after, &before), (&before, &before)] {
        assert_eq!(a.diff(b), a.changes_to(b));
    }
}

/// Built through the ordered index or by scanning, the same description:
/// a node or connection given twice kept once, in the order first given;
/// the scanning methods after the ordered ones (the index dropped) still
/// right, and the ordered ones after them (the index made again).
#[test]
fn the_ordered_index_builds_what_the_scans_build() {
    let (mut scanned, mut ordered): (Description<u32>, Description<u32>) = (Description::new(), Description::new());
    for (from, to) in [(1, 2), (2, 3), (1, 2), (4, 3), (2, 3), (5, 1)] {
        scanned.connect(from, "out", to, "in");
        ordered.connect_ordered(from, "out", to, "in");
    }
    scanned.node(9).node(1);
    ordered.node_ordered(9).node_ordered(1);
    assert_eq!(scanned, ordered);
    ordered.connect(6, "out", 9, "in");
    ordered.connect_ordered(6, "out", 9, "in").connect_ordered(9, "out", 2, "in");
    scanned.connect(6, "out", 9, "in").connect(9, "out", 2, "in");
    assert_eq!(scanned, ordered);
    assert_eq!(ordered.connections().len(), 6);
}
