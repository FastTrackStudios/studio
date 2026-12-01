//! What the controller refuses, and when: every refusal is a value, found on
//! the control side, and leaves the graph as it was.

use audio::Audio;
use dmx::Dmx;
use graph::GraphError;
use graph_engine::{CHANGES_IN_FLIGHT, graph};
use processor::{ConnectError, Direction, Format, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use video::Video;

const FORMAT: Format = Format {
    max_frames: 64,
    channels: 1,
    events: 8,
};
const BLOCK: Block = Block::new(0, 64, SampleRate::constant(48_000));

/// A processor that does nothing, with whatever ports it's given.
struct Stub(&'static [Port]);

impl Processor for Stub {
    fn name(&self) -> &'static str {
        "stub"
    }
    fn ports(&self) -> &[Port] {
        self.0
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
}

const AUDIO: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const LIGHTS: &[Port] = &[Port::input::<Dmx>("in"), Port::output::<Dmx>("out")];
const PICTURES: &[Port] = &[Port::input::<Video>("in"), Port::output::<Video>("out")];

#[test]
fn audio_into_a_dmx_port_is_refused_when_the_graph_is_built() {
    let (mut graph, _) = graph(FORMAT, 8);
    let (sound, lights) = (graph.add(Stub(AUDIO)).unwrap(), graph.add(Stub(LIGHTS)).unwrap());
    assert_eq!(
        graph.connect(sound, "out", lights, "in"),
        Err(GraphError::Connect(ConnectError::KindMismatch { from: "audio", to: "dmx" }))
    );
    assert_eq!(
        graph.disconnect(sound, "out", lights, "in"),
        Err(GraphError::Connect(ConnectError::KindMismatch { from: "audio", to: "dmx" }))
    );
}

#[test]
fn a_second_video_source_into_one_input_is_refused() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [camera, titles, screen] = [(); 3].map(|_| graph.add(Stub(PICTURES)).unwrap());
    graph.connect(camera, "out", screen, "in").unwrap();
    assert_eq!(
        graph.connect(titles, "out", screen, "in"),
        Err(GraphError::FanIn { media: "video" })
    );
}

#[test]
fn audio_and_dmx_take_several_sources() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [a, b, mix] = [(); 3].map(|_| graph.add(Stub(AUDIO)).unwrap());
    graph.connect(a, "out", mix, "in").unwrap();
    graph.connect(b, "out", mix, "in").unwrap();
    let [c, d, desk] = [(); 3].map(|_| graph.add(Stub(LIGHTS)).unwrap());
    graph.connect(c, "out", desk, "in").unwrap();
    graph.connect(d, "out", desk, "in").unwrap();
}

#[test]
fn a_loop_is_refused() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [a, b, c] = [(); 3].map(|_| graph.add(Stub(AUDIO)).unwrap());
    graph.connect(a, "out", b, "in").unwrap();
    graph.connect(b, "out", c, "in").unwrap();
    assert_eq!(graph.connect(c, "out", a, "in"), Err(GraphError::Loop));
    assert_eq!(
        graph.connect(a, "out", a, "in"),
        Err(GraphError::Loop),
        "a processor into itself is a loop"
    );
}

#[test]
fn unknown_ports_nodes_and_repeats_are_refused() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [a, b] = [(); 2].map(|_| graph.add(Stub(AUDIO)).unwrap());
    assert_eq!(
        graph.connect(a, "sidechain", b, "in"),
        Err(GraphError::UnknownPort {
            node: a,
            port: "sidechain".into(),
            direction: Direction::Output
        })
    );
    assert_eq!(
        graph.connect(a, "in", b, "in"),
        Err(GraphError::UnknownPort {
            node: a,
            port: "in".into(),
            direction: Direction::Output
        }),
        "`in` is not an output"
    );
    graph.connect(a, "out", b, "in").unwrap();
    assert_eq!(graph.connect(a, "out", b, "in"), Err(GraphError::AlreadyConnected));
    graph.remove(b).unwrap();
    assert_eq!(graph.connect(a, "out", b, "in"), Err(GraphError::UnknownNode(b)));
    assert_eq!(graph.disconnect(a, "out", a, "in"), Err(GraphError::NotConnected));
}

#[test]
fn a_full_graph_refuses_another_processor() {
    let (mut graph, _) = graph(FORMAT, 2);
    graph.add(Stub(AUDIO)).unwrap();
    graph.add(Stub(AUDIO)).unwrap();
    assert!(matches!(graph.add(Stub(AUDIO)), Err(GraphError::Full { capacity: 2 })));
}

#[test]
fn changes_wait_for_the_real_time_side_and_their_memory_comes_back() {
    let (mut graph, mut processor) = graph(FORMAT, 8);
    for _ in 0..CHANGES_IN_FLIGHT {
        graph.commit().unwrap();
    }
    assert_eq!(
        graph.commit(),
        Err(GraphError::Busy {
            pending: CHANGES_IN_FLIGHT
        }),
        "the real-time side hasn't run"
    );
    processor.process(&BLOCK).unwrap();
    assert_eq!(processor.changes_applied(), CHANGES_IN_FLIGHT as u64);
    assert_eq!(graph.collect(), CHANGES_IN_FLIGHT, "every change came back to be freed here");
    graph.commit().unwrap();
}

#[test]
fn a_removed_processor_s_id_never_names_another() {
    let (mut graph, mut processor) = graph(FORMAT, 1);
    let first = graph.add(Stub(AUDIO)).unwrap();
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    graph.remove(first).unwrap();
    graph.commit().unwrap();
    let second = graph.add(Stub(AUDIO)).unwrap();
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    assert_ne!(first, second, "same slot, new id");
    assert!(processor.output::<Audio>(first, 0).is_none());
    assert!(processor.output::<Audio>(second, 0).is_some());
    assert_eq!(graph.remove(first), Err(GraphError::UnknownNode(first)));
}

#[test]
fn a_block_longer_than_the_graph_was_made_for_is_refused() {
    let (_, mut processor) = graph(FORMAT, 1);
    assert_eq!(
        processor
            .process(&Block::new(0, 65, SampleRate::constant(48_000)))
            .map_err(|e| (e.frames, e.max)),
        Err((65, 64))
    );
}

#[test]
fn a_refused_change_leaves_the_graph_as_it_was() {
    let (mut graph, mut processor) = graph(FORMAT, 4);
    let (sound, lights) = (graph.add(Stub(AUDIO)).unwrap(), graph.add(Stub(LIGHTS)).unwrap());
    let outlet = graph.add_outlet::<Audio>().unwrap();
    graph.connect(sound, "out", outlet, "in").unwrap();
    assert!(graph.connect(sound, "out", lights, "in").is_err());
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    assert_eq!(graph.meters().len(), 2 + 3, "the graph, three processors, the lateness");
}
