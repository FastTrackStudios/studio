//! The processor, called by hand: what it writes on its timeline port,
//! frame by frame, and when an action takes effect.

use crate::transport;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent, TransportAction::*, TransportState};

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
        assert_eq!(
            processor.state().position_at(block.start).0,
            96_000,
            "applied on the block's first frame"
        );
        let state = controller.state();
        assert!(state.playing, "and read by the controller once the block returns");
        assert_eq!(state.position_at(controller.now()).0, 96_256, "the playhead a block on from 2 s");
    }
}

/// The parity check for the transport (parity/project.md, `project/
/// transport`): 48 kHz, 128-frame blocks, a loop from 1.0 to 2.0 s,
/// playing from `from` for ten blocks: every block's first frame, and the
/// frame any jump lands on, exact to the sample.
fn ten_blocks_round_the_loop(from: i64) -> Vec<Vec<(u32, i64, bool)>> {
    const FORMAT_128: Format = Format { max_frames: 128, ..FORMAT };
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT_128);
    for action in [
        SetLoopRange { start: 1.0, end: 2.0 },
        SetLooping { on: true },
        Seek {
            seconds: from as f64 / 48_000.0,
        },
        Play,
    ] {
        controller.execute(action).unwrap();
    }
    let mut block = Block::new(0, 128, RATE);
    let mut heard = Vec::new();
    for _ in 0..10 {
        rig.run(&mut processor, &block);
        heard.push(timeline(&rig));
        block = block.next();
    }
    heard
}

#[test]
fn ten_blocks_from_1_9_s_play_on_one_sample_a_frame() {
    // As the check is written: 1.9 s is 4,800 frames before the loop's
    // end, more than ten blocks of 128, so no jump: every block starts 128
    // frames on.
    let heard = ten_blocks_round_the_loop(91_200);
    let starts: Vec<Vec<(u32, i64, bool)>> = (0..10).map(|n| vec![(0, 91_200 + 128 * n, true)]).collect();
    assert_eq!(heard, starts);
}

#[test]
fn ten_blocks_from_1_99_s_jump_back_to_1_s_on_the_loops_end() {
    // 480 frames before the end: blocks 0 to 2 run on, block 3 (frames
    // 384 to 511 from the start) reaches 96,000 96 frames in and jumps
    // back to 48,000, and the blocks after carry on from there.
    let heard = ten_blocks_round_the_loop(95_520);
    assert_eq!(heard[2], [(0, 95_776, true)]);
    assert_eq!(heard[3], [(0, 95_904, true), (96, 48_000, true)]);
    assert_eq!(heard[4], [(0, 48_032, true)]);
    assert_eq!(heard[9], [(0, 48_032 + 5 * 128, true)]);
}

/// A locate on a block lands on the first frame of the first block that
/// starts at or after its frame (one due inside a block waits for the next
/// to start), with no declick; stopped, it's there at once.
#[test]
fn a_locate_on_a_block_lands_on_the_first_block_from_its_frame() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, 256, RATE);
    controller.execute(Play).unwrap();
    rig.run(&mut processor, &block);
    // Due on frame 600: inside the block from 512, so on the block from 768.
    controller.execute(LocateOnBlock { seconds: 10.0, from: 600 }).unwrap();
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 256, true)], "not yet: the old place plays on");
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(
        timeline(&rig),
        [(0, 512, true)],
        "the block from 512 holds frame 600 but doesn't land it inside"
    );
    assert!(rig.output::<Timeline>(1).unwrap().iter().next().is_none(), "no declick");
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 480_000, true)], "on the block from 768, its first frame: 10 s");
    assert!(rig.output::<Timeline>(1).unwrap().iter().next().is_none(), "no declick");
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 480_256, true)], "and on from there, landed once");

    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller
        .execute(LocateOnBlock {
            seconds: 2.0,
            from: 10_000,
        })
        .unwrap();
    rig.run(&mut processor, &Block::new(0, 256, RATE));
    assert_eq!(timeline(&rig), [(0, 96_000, false)], "stopped: at once");
}

#[test]
fn a_stop_put_for_a_frame_ends_the_timeline_inside_its_block() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(Play).unwrap();
    controller.execute(StopAt { at: 812 }).unwrap();
    rig.run(&mut processor, &Block::new(0, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 0, true)]);
    rig.run(&mut processor, &Block::new(512, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 512, true), (300, 812, false)]);
    rig.run(&mut processor, &Block::new(1_024, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 812, false)]);
    use transport::Transport as _;
    assert!(!controller.sent().playing, "what's sent next is checked against it stopped");
    controller.execute(Play).unwrap();
    rig.run(&mut processor, &Block::new(1_536, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 812, true)]);
}

#[test]
fn a_jump_put_for_a_frame_tells_the_master_a_fade_ahead_and_is_there_on_it() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(Play).unwrap();
    controller.execute(LocateAt { seconds: 2.0, at: 2_000 }).unwrap();
    let notices = |rig: &Rig| -> Vec<(u32, bool)> {
        let events = rig.output::<Timeline>(1).unwrap();
        events.iter().map(|event| (event.offset, event.playing)).collect()
    };
    let mut told = Vec::new();
    let mut jumped = Vec::new();
    for n in 0..6 {
        rig.run(&mut processor, &Block::new(n * 512, 512, RATE));
        told.extend(
            notices(&rig)
                .into_iter()
                .filter(|(_, playing)| *playing)
                .map(|(offset, _)| n * 512 + u64::from(offset)),
        );
        jumped.extend(
            timeline(&rig)
                .into_iter()
                .skip(1)
                .map(|(offset, to, _)| (n * 512 + u64::from(offset), to)),
        );
    }
    // On frame 2,000 it's at 96,000: jumped to 256 before it, 256 ahead,
    // and faded for 256 before that.
    assert_eq!((told, jumped), (vec![1_488], vec![(1_744, 95_744)]));
}

#[test]
fn a_play_rate_put_for_a_frame_is_on_the_timeline_from_it_with_no_fade() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(Play).unwrap();
    controller.execute(SetPlayRateAt { rate: 1.05, at: 812 }).unwrap();
    rig.run(&mut processor, &Block::new(0, 512, RATE));
    rig.run(&mut processor, &Block::new(512, 512, RATE));
    let rates = |rig: &Rig| -> Vec<(u32, f64)> {
        let events = rig.output::<Timeline>(0).unwrap();
        events.iter().map(|event| (event.offset, event.rate)).collect()
    };
    assert_eq!(timeline(&rig), [(0, 512, true), (300, 812, true)]);
    assert_eq!(rates(&rig), [(0, 1.0), (300, 1.05)]);
    assert!(rig.output::<Timeline>(1).unwrap().iter().next().is_none(), "no fade");
    rig.run(&mut processor, &Block::new(1_024, 512, RATE));
    // 212 frames on at 1.05: 1,034.6.
    assert_eq!((timeline(&rig), rates(&rig)), (vec![(0, 1_034, true)], vec![(0, 1.05)]));
}
