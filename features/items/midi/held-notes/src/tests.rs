use processor::{Direction, Format, PortBuffer};
use time::{Block, SampleRate};

use super::*;

/// A block of `node`: the messages it sends, `room` at most.
fn sent(node: &mut LetGo, room: u32) -> Vec<[u8; 3]> {
    let format = Format {
        max_frames: 64,
        channels: 2,
        events: room,
    };
    let block = Block {
        start: 0,
        frames: 64,
        rate: SampleRate::constant(48_000),
    };
    let mut outputs: Vec<PortBuffer> = node
        .ports()
        .iter()
        .filter(|port| port.direction == Direction::Output)
        .map(|port| PortBuffer::new(port.kind, &format))
        .collect();
    node.process(&block, &Inputs::new(&[]), &mut Outputs::new(&mut outputs));
    let out = outputs[0].get::<Midi>().unwrap();
    out.iter().map(|event| event.bytes).collect()
}

#[test]
fn a_source_gone_from_the_graph_has_its_notes_and_pedals_let_go_once() {
    let mut held = Held::default();
    for bytes in [
        [0x90, 60, 100],
        [0x92, 100, 90],
        [0x90, 64, 80],
        [0x80, 64, 0],
        [0xb0, 64, 127],
        [0xe1, 0, 0x50],
    ] {
        held.heard(&MidiEvent { offset: 0, bytes });
    }
    let shared = Arc::new(Shared::default());
    let (mut node, done) = LetGo::new(shared.clone());
    // The source's last block, after the change was prepared.
    shared.store(&held);
    // No room for it all: the rest the block after.
    let mut all = sent(&mut node, 3);
    assert_eq!(all.len(), 3);
    assert!(!done.load(Ordering::Acquire));
    all.extend(sent(&mut node, 3));
    assert_eq!(all, [[0x80, 60, 0], [0x82, 100, 0], [0xb0, 64, 0], [0xe1, 0, 0x40]]);
    assert!(done.load(Ordering::Acquire));
    assert_eq!(sent(&mut node, 3), [[0u8; 3]; 0]);
}
