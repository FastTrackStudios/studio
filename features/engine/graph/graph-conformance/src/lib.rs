//! What every [`graph::Graph`] promises. Each implementation, the fake
//! included, runs these with `graph_conformance::suite!(<make an empty
//! graph>)` in a test.

use graph::{Connection, Graph, GraphError};
use processor::{ConnectError, Format, Inputs, Media, Outputs, Port, Processor};
use time::Block;

/// A processor that does nothing, with the ports it's given.
pub struct Stub(pub &'static [Port]);

impl Processor for Stub {
    fn name(&self) -> &'static str {
        "stub"
    }
    fn ports(&self) -> &[Port] {
        self.0
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
}

/// Media that merges, standing for sound: nothing in it, so a graph can be
/// built of it without the audio crate.
pub struct Sound;

/// Media that can't merge, standing for pictures.
pub struct Picture;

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

pub const SOUND: &[Port] = &[Port::input::<Sound>("in"), Port::output::<Sound>("out")];
pub const PICTURE: &[Port] = &[Port::input::<Picture>("in"), Port::output::<Picture>("out")];

fn stub(ports: &'static [Port]) -> Box<dyn Processor> {
    Box::new(Stub(ports))
}

/// What it was given comes back as its description: every processor, and
/// every connection in the order made, by port name. Removing a processor
/// takes its connections with it.
pub fn it_describes_what_it_was_given<G: Graph>(new: impl Fn() -> G) {
    let mut graph = new();
    let (a, b, c) = (
        graph.add(stub(SOUND)).unwrap(),
        graph.add(stub(SOUND)).unwrap(),
        graph.add(stub(SOUND)).unwrap(),
    );
    graph.connect(a, "out", b, "in").unwrap();
    graph.connect(b, "out", c, "in").unwrap();
    graph.connect(a, "out", c, "in").unwrap();
    let described = graph.description();
    let mut nodes = described.nodes().to_vec();
    nodes.sort();
    let mut expected = vec![a, b, c];
    expected.sort();
    assert_eq!(nodes, expected);
    assert_eq!(
        described.connections(),
        [
            Connection::new(a, "out", b, "in"),
            Connection::new(b, "out", c, "in"),
            Connection::new(a, "out", c, "in")
        ]
    );

    graph.remove(b).unwrap();
    assert_eq!(graph.description().connections(), [Connection::new(a, "out", c, "in")]);
    assert!(!graph.description().has_node(&b));
}

/// Every bad change is refused with the rule's reason, and leaves the
/// graph as it was.
pub fn it_refuses_what_the_rule_refuses<G: Graph>(new: impl Fn() -> G) {
    let mut graph = new();
    let (sound, other_sound) = (graph.add(stub(SOUND)).unwrap(), graph.add(stub(SOUND)).unwrap());
    let (picture, other_picture, screen) = (
        graph.add(stub(PICTURE)).unwrap(),
        graph.add(stub(PICTURE)).unwrap(),
        graph.add(stub(PICTURE)).unwrap(),
    );
    graph.connect(sound, "out", other_sound, "in").unwrap();
    graph.connect(picture, "out", screen, "in").unwrap();
    let before = graph.description();

    assert_eq!(
        graph.connect(sound, "out", picture, "in"),
        Err(GraphError::Connect(ConnectError::KindMismatch {
            from: "sound",
            to: "picture"
        }))
    );
    assert_eq!(
        graph.connect(other_picture, "out", screen, "in"),
        Err(GraphError::FanIn { media: "picture" })
    );
    assert_eq!(graph.connect(other_sound, "out", sound, "in"), Err(GraphError::Loop));
    assert_eq!(graph.connect(sound, "out", other_sound, "in"), Err(GraphError::AlreadyConnected));
    assert!(matches!(
        graph.connect(sound, "sidechain", other_sound, "in"),
        Err(GraphError::UnknownPort { .. })
    ));
    assert_eq!(graph.disconnect(other_sound, "out", sound, "in"), Err(GraphError::NotConnected));
    assert_eq!(graph.description(), before, "a refusal changes nothing");

    graph.remove(other_picture).unwrap();
    assert_eq!(graph.remove(other_picture), Err(GraphError::UnknownNode(other_picture)));
    assert_eq!(
        graph.connect(other_picture, "out", screen, "in"),
        Err(GraphError::UnknownNode(other_picture))
    );
}

/// Committing hands the graph over as it stands and changes nothing in it;
/// a removed processor's id is never given to another.
pub fn it_commits_what_it_describes<G: Graph>(new: impl Fn() -> G) {
    let mut graph = new();
    let a = graph.add(stub(SOUND)).unwrap();
    let b = graph.add(stub(SOUND)).unwrap();
    graph.connect(a, "out", b, "in").unwrap();
    let described = graph.description();
    graph.commit().expect("a first commit is taken");
    assert_eq!(graph.description(), described);

    graph.remove(a).unwrap();
    graph.commit().expect("a second commit is taken");
    let c = graph.add(stub(SOUND)).unwrap();
    assert_ne!(c, a, "an id is never reused");
    assert_eq!(graph.disconnect(b, "out", c, "in"), Err(GraphError::NotConnected));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make an empty graph.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The graph's promises (`graph-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_describes_what_it_was_given() {
                $crate::it_describes_what_it_was_given($new);
            }

            #[test]
            fn it_refuses_what_the_rule_refuses() {
                $crate::it_refuses_what_the_rule_refuses($new);
            }

            #[test]
            fn it_commits_what_it_describes() {
                $crate::it_commits_what_it_describes($new);
            }
        }
    };
}
