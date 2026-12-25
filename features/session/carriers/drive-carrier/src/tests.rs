//! The carrier's promises over a node as Drive's is: it hands presence to
//! everyone else in the document, keeps each one's last for newcomers, and
//! says when a connection has gone.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::*;

/// The node: each connection's carrier and its last word.
#[derive(Clone, Default)]
struct Node(Rc<RefCell<Connections>>);

#[derive(Default)]
struct Connections {
    next: u64,
    each: BTreeMap<u64, (DriveCarrier, Option<String>)>,
}

impl Node {
    fn connect(&self, carrier: &DriveCarrier) -> u64 {
        let mut node = self.0.borrow_mut();
        node.next += 1;
        let connection = node.next;
        // Its old connection, if the node has yet to miss it, is dead.
        for (old, _) in node.each.values_mut().filter(|(old, _)| old.me() == carrier.me()) {
            *old = DriveCarrier::new(carrier.me());
        }
        carrier.online();
        for (other, (_, last)) in &node.each {
            if let Some(last) = last {
                carrier.heard(*other, last);
            }
        }
        node.each.insert(connection, (carrier.clone(), None));
        connection
    }

    fn disconnect(&self, connection: u64) {
        let mut node = self.0.borrow_mut();
        node.each.remove(&connection);
        node.each.values().for_each(|(carrier, _)| carrier.left(connection));
    }

    fn carry(&self) {
        let mut node = self.0.borrow_mut();
        let connections: Vec<u64> = node.each.keys().copied().collect();
        for connection in connections {
            let said = node.each[&connection].0.take_outgoing();
            for one in said {
                for (other, (carrier, _)) in &node.each {
                    if *other != connection {
                        carrier.heard(connection, &one);
                    }
                }
                node.each.get_mut(&connection).expect("there").1 = Some(one);
            }
        }
    }
}

/// A device: dropped, its connection ends.
struct Device {
    node: Node,
    connection: u64,
    carrier: DriveCarrier,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.node.disconnect(self.connection);
    }
}

impl Carrier for Device {
    fn me(&self) -> PeerId {
        self.carrier.me()
    }
    fn peers(&self) -> Vec<PeerId> {
        self.carrier.peers()
    }
    fn max_message(&self) -> usize {
        self.carrier.max_message()
    }
    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        self.carrier.send(to, bytes)
    }
    fn receive(&self) -> Vec<Event> {
        self.carrier.receive()
    }
}

#[derive(Default)]
struct Rig(Node);

impl carrier_conformance::Rig for Rig {
    type Carrier = Device;

    fn join(&mut self, peer: PeerId) -> Device {
        let carrier = DriveCarrier::new(peer);
        Device {
            node: self.0.clone(),
            connection: self.0.connect(&carrier),
            carrier,
        }
    }

    fn settle(&mut self) {
        self.0.carry();
    }
}

carrier_conformance::suite!(Rig::default);

fn two() -> (Node, DriveCarrier, DriveCarrier, u64) {
    let (node, a, b) = (Node::default(), DriveCarrier::new(PeerId(1)), DriveCarrier::new(PeerId(2)));
    let first = node.connect(&a);
    node.connect(&b);
    node.carry();
    a.receive();
    b.receive();
    (node, a, b, first)
}

#[test]
fn a_device_back_on_a_new_connection_before_its_old_is_missed_never_left() {
    let (node, a, b, old) = two();
    a.cut();
    assert_eq!(a.receive(), [Event::Left { peer: PeerId(2) }], "out of reach");
    a.send(To::Everyone, vec![1]).expect("nobody to hear it");
    node.connect(&a);
    node.carry();
    assert_eq!(a.receive(), [Event::Joined { peer: PeerId(2) }]);
    node.disconnect(old);
    assert!(
        b.receive().is_empty(),
        "the same device throughout, and nothing said while it was cut"
    );
    assert_eq!(b.peers(), [PeerId(1)]);
}

#[test]
fn a_message_we_came_in_the_middle_of_is_let_go_and_the_next_is_whole() {
    let (node, a, b, _) = two();
    a.send(To::Everyone, vec![7; 600 * 1024]).expect("sent");
    node.carry();
    assert!(matches!(&b.receive()[..], [Event::Received { bytes, .. }] if bytes.len() == 600 * 1024));
    let late = DriveCarrier::new(PeerId(3));
    node.connect(&late);
    assert_eq!(
        late.receive(),
        [Event::Joined { peer: PeerId(1) }, Event::Joined { peer: PeerId(2) }]
    );
    node.carry();
    a.send(To::Everyone, vec![8]).expect("sent");
    node.carry();
    assert_eq!(
        late.receive(),
        [Event::Received {
            from: PeerId(1),
            bytes: vec![8]
        }]
    );
}

#[test]
fn other_presence_in_the_document_is_passed_over() {
    let (_, a, _, _) = two();
    a.heard(9, r#"{"cursor":3}"#);
    a.heard(9, "not json");
    a.heard(9, r#"{"room":2,"from":5}"#);
    assert!(a.receive().is_empty());
}

#[test]
fn devices_behind_one_connection_are_each_there_until_it_ends() {
    let a = DriveCarrier::new(PeerId(1));
    a.online();
    let _ = a.take_outgoing();
    let long = vec![7; 300 * 1024];
    let from = |peer: u64| {
        wire::pieces(PeerId(peer), None, 1, &long)
            .map(|piece| piece.encode())
            .collect::<Vec<_>>()
    };
    // Two devices on a linked node, their messages' pieces between each other's.
    for (second, third) in from(2).iter().zip(&from(3)) {
        a.heard(9, second);
        a.heard(9, third);
    }
    assert_eq!(
        a.receive(),
        [
            Event::Joined { peer: PeerId(2) },
            Event::Joined { peer: PeerId(3) },
            Event::Received {
                from: PeerId(2),
                bytes: long.clone()
            },
            Event::Received {
                from: PeerId(3),
                bytes: long
            },
        ]
    );
    assert_eq!(a.take_outgoing().len(), 2, "each newcomer hears of us");
    a.left(9);
    assert_eq!(a.receive(), [Event::Left { peer: PeerId(2) }, Event::Left { peer: PeerId(3) }]);
}

/// `said`, as the node hands on what someone let in by a link of `level` says.
fn by_link(level: &str, said: &str) -> String {
    serde_json::json!({ "link": level, "said": said }).to_string()
}

fn frame(from: PeerId, bytes: &[u8]) -> String {
    wire::pieces(from, None, 1, bytes).next().expect("a piece").encode()
}

#[test]
fn what_a_link_lets_its_holder_do_is_the_nodes_word() {
    use carrier::Standing;
    let me = DriveCarrier::new(PeerId(1));
    me.online();
    me.heard(10, &by_link("view", &frame(PeerId(50_000), b"a")));
    // Their own word for it is only something they said, and no piece.
    me.heard(11, &by_link("view", &by_link("edit", &frame(PeerId(60_000), b"b"))));
    me.heard(12, &by_link("edit", &frame(PeerId(70_000), b"c")));
    me.heard(13, &frame(PeerId(80_000), b"d"));
    assert_eq!(me.peers(), [PeerId(50_000), PeerId(70_000), PeerId(80_000)]);
    let standings = [50_000, 70_000, 80_000].map(|peer| me.standing(PeerId(peer)));
    assert_eq!(standings, [Standing::Looks, Standing::Edits, Standing::Member]);
    // Gone, what they said last is still a guest's.
    me.left(10);
    assert_eq!(me.standing(PeerId(50_000)), Standing::Looks);
}

#[test]
fn someone_let_in_by_a_link_goes_by_no_other_name() {
    use carrier::Standing;
    let me = DriveCarrier::new(PeerId(1));
    me.online();
    me.heard(10, &frame(PeerId(20_000), b"mine"));
    // A member's name, and then a second of their own.
    me.heard(11, &by_link("edit", &frame(PeerId(20_000), b"not mine")));
    // Nor one that writes as the member does.
    me.heard(11, &by_link("edit", &frame(PeerId(19_999), b"beside it")));
    me.heard(11, &by_link("edit", &frame(PeerId(30_000), b"theirs")));
    me.heard(11, &by_link("edit", &frame(PeerId(40_000), b"again")));
    assert_eq!(me.peers(), [PeerId(20_000), PeerId(30_000)]);
    assert_eq!(me.standing(PeerId(20_000)), Standing::Member);
    let heard: Vec<Vec<u8>> = me
        .receive()
        .into_iter()
        .filter_map(|event| match event {
            Event::Received { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(heard, [b"mine".to_vec(), b"theirs".to_vec()]);
    // Theirs also while they're away.
    me.left(10);
    me.heard(12, &by_link("edit", &frame(PeerId(20_000), b"posing")));
    assert_eq!(me.peers(), [PeerId(30_000)]);
    // Taken before the member first came: it's the member's as they do, and
    // nothing said in it is taken for theirs.
    me.receive();
    me.heard(12, &by_link("edit", &frame(PeerId(90_000), b"posing")));
    me.heard(13, &frame(PeerId(90_000), b"here"));
    assert_eq!(me.standing(PeerId(90_000)), Standing::Member);
    let said: Vec<Event> = me.receive();
    assert!(
        !said
            .iter()
            .any(|event| matches!(event, Event::Received { bytes, .. } if bytes == b"posing")),
        "{said:?}"
    );
    assert!(matches!(said.last(), Some(Event::Received { bytes, .. }) if bytes == b"here"));
}

/// One connection that says it is device after device.
#[test]
fn a_room_holds_only_so_many_devices() {
    let carrier = DriveCarrier::new(PeerId(1));
    carrier.online();
    carrier.heard(7, &frame(PeerId(1_000_000), b"first"));
    for made_up in 2..1_000 {
        carrier.heard(8, &frame(PeerId(made_up * 1_000_000), b"here"));
    }
    assert_eq!(carrier.peers().len(), 128);
    carrier.receive();
    carrier.heard(7, &frame(PeerId(1_000_000), b"again"));
    assert_eq!(carrier.receive().len(), 1, "who is in is still heard");
    carrier.left(8);
    carrier.heard(9, &frame(PeerId(5_000_000_000), b"here"));
    assert_eq!(carrier.peers().len(), 2, "there is room once they have gone");
}
