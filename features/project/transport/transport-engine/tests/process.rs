//! The processor, called by hand: what it writes on its timeline port,
//! frame by frame, and when an action takes effect.

use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent, TransportAction::*, TransportState};
use transport_engine::transport;

const RATE: SampleRate = SampleRate::constant(48_000);
const FORMAT: Format = Format {
    max_frames: 512,
    channels: 0,
    events: 8,
};
const START: TransportState = TransportState::new(RATE, 120.0);

/// (offset, position, playing) of each event the block wrote.
fn timeline(rig: &Rig) -> Vec<(u32, i64, bool)> {
    let events = rig.output::<Timeline>(0).expect("the transport declares a timeline output");
    events
        .iter()
        .map(|event: &TimelineEvent| (event.offset, event.position.0, event.playing))
        .collect()
}

#[test]
fn every_block_says_where_its_first_frame_is_on_the_timeline() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, 256, RATE);
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 0, false)], "stopped at the start");

    controller.execute(Seek { seconds: 1.0 }).unwrap();
    controller.execute(Play).unwrap();
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 48_000, true)], "both actions on the block's first frame");
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 48_256, true)], "one sample a frame");
    assert_eq!(controller.now(), 768, "the clock is where the next block starts");
}

#[test]
fn a_loop_jumps_back_on_the_frame_it_reaches_the_end() {
    // A loop from 0.25 s to 0.5 s: 12,000 to 24,000. Playing from 23,900,
    // the block of 512 frames starting at clock 1,000 reaches the end 100
    // frames in, and jumps back to 12,000 there.
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    for action in [
        SetLoopRange { start: 0.25, end: 0.5 },
        SetLooping { on: true },
        Seek {
            seconds: 23_900.0 / 48_000.0,
        },
        Play,
    ] {
        controller.execute(action).unwrap();
    }
    rig.run(&mut processor, &Block::new(1_000, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 23_900, true), (100, 12_000, true)]);
    let state = processor.state();
    assert_eq!(state.position_at(1_512), Samples(12_412), "and the state agrees on every frame");
}

#[test]
fn a_short_loop_jumps_back_as_often_as_it_must() {
    // 10 ms is 480 frames: a block of 512 starting on the loop's start
    // jumps back once, on frame 480.
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    for action in [SetLoopRange { start: 0.0, end: 0.01 }, SetLooping { on: true }, Play] {
        controller.execute(action).unwrap();
    }
    rig.run(&mut processor, &Block::new(0, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 0, true), (480, 0, true)]);
    rig.run(&mut processor, &Block::new(512, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 32, true), (448, 0, true)]);
}

#[test]
fn a_refused_action_never_reaches_the_processor() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    assert!(controller.execute(Stop).is_err());
    assert!(controller.execute(SetTempo { bpm: 1.0 }).is_err());
    rig.run(&mut processor, &Block::new(0, 64, RATE));
    assert_eq!(processor.state(), START);
}

#[test]
fn a_full_queue_says_busy_and_loses_nothing_accepted() {
    let (controller, mut processor) = transport(START);
    let accepted = (0..1_000)
        .take_while(|n| {
            controller
                .execute(SetTempo {
                    bpm: 60.0 + f64::from(*n % 100),
                })
                .is_ok()
        })
        .count();
    assert_eq!(controller.execute(SetMetronome { on: false }), Err(transport::TransportError::Busy));
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.run(&mut processor, &Block::new(0, 64, RATE));
    assert_eq!(
        processor.state().bpm,
        60.0 + ((accepted - 1) % 100) as f64,
        "every accepted action applied, in order"
    );
    assert!(processor.state().metronome, "the refused one wasn't");
}

/// An action sent before a block is what the controller reads once that
/// block returns: no wait, no more blocks. A caller that drives the blocks
/// itself (the offline engine, the app's tests) relies on it. Before
/// architect's state-read fix, the read came from the state pump thread's
/// copy: stale after one block in 1,995 runs of 2,000, and after 16 blocks
/// of the whole offline engine in about 1 in 18. 2,000 runs here, each
/// reading straight after the block, would all but never pass by luck.
#[test]
fn the_controller_reads_what_the_block_just_applied() {
    for _ in 0..2_000 {
        let (controller, mut processor) = transport(START);
        let mut rig = Rig::new(&processor, &FORMAT);
        let block = Block::new(0, 256, RATE);
        rig.run(&mut processor, &block);
        controller.execute(Seek { seconds: 2.0 }).unwrap();
        controller.execute(Play).unwrap();
        let block = block.next();
        rig.run(&mut processor, &block);
        assert_eq!(processor.state().position_at(block.start).0, 96_000, "applied on the block's first frame");
        let state = controller.state();
        assert!(state.playing, "and read by the controller once the block returns");
        assert_eq!(state.position_at(controller.now()).0, 96_256, "the playhead a block on from 2 s");
    }
}
