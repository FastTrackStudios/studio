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
