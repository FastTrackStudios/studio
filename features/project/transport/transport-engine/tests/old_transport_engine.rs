//! Old Studio's transport engine tests, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/transport_engine/` (`engine.rs`
//! 6, `block.rs` 3, `bundle.rs` 1), against the transport processor run
//! block by block as the graph runs it.
//!
//! What changed in the meaning, said once: the old `TransportShared::
//! advance(frames)` moved a shared playhead; the new transport is a model
//! (`TransportState`) the processor evaluates on any frame of the engine's
//! clock, and an action takes effect on the next block's first frame. The
//! old `LocateSlot` armed a locate for a device instant; a seek is now a
//! command applied on the next block, once, in order.
//!
//! The transport's play rate (varispeed) is the model's
//! (`TransportState::play_rate`, `SetPlayRate`). Not built, ported
//! `#[ignore]`d with what's missing: a clock that keeps the playhead moving
//! when no device calls back (the old soft clock).

use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{LoopRange, Timeline, TimelineEvent, Transport as _, TransportAction::*, TransportState};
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

// ── engine.rs ───────────────────────────────────────────────────────────

/// Old `advance_when_stopped_is_noop`: a block while stopped moves nothing.
#[test]
fn advance_when_stopped_is_noop() {
    let (_controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.run(&mut processor, &Block::new(0, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 0, false)]);
    assert_eq!(processor.state().position_at(512), Samples(0));
}

/// Old `advance_when_playing_bumps_playhead`: two blocks of 512 while
/// playing move the playhead 1,024 samples.
#[test]
fn advance_when_playing_bumps_playhead() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(Play).unwrap();
    let mut block = Block::new(0, 512, RATE);
    rig.run(&mut processor, &block);
    block = block.next();
    rig.run(&mut processor, &block);
    assert_eq!(processor.state().position_at(block.end()), Samples(1_024));
    rig.run(&mut processor, &block.next());
    assert_eq!(timeline(&rig), [(0, 1_024, true)], "the next block starts there");
}

/// Old `varispeed_doubles_advance`: at a play rate of 2, a block of 512
/// moves the playhead 1,024; and a rate of 0 or less, or past 4, is refused.
#[test]
fn varispeed_doubles_advance() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(SetPlayRate { rate: 2.0 }).unwrap();
    controller.execute(Play).unwrap();
    let block = Block::new(0, 512, RATE);
    rig.run(&mut processor, &block);
    assert_eq!(processor.state().position_at(block.end()), Samples(1_024));
    rig.run(&mut processor, &block.next());
    assert_eq!(timeline(&rig), [(0, 1_024, true)], "the next block starts there");
    for rate in [0.0, -1.0, 4.5, f64::NAN] {
        assert!(controller.execute(SetPlayRate { rate }).is_err(), "{rate} refused");
    }
}

/// Old `static_map_varispeed` (`transport_engine/tempo_map.rs`, moved here
/// from `tempo-map`'s port: the play rate is the transport's): at twice the
/// speed a beat at 120 bpm passes in 12,000 frames of the clock.
#[test]
fn static_map_varispeed() {
    let state = START
        .apply(SetPlayRate { rate: 2.0 }, 0)
        .and_then(|state| state.apply(Play, 0))
        .unwrap();
    assert!((state.beats(state.position_at(12_000)).0 - 1.0).abs() < 1e-9);
}

/// Old `loop_wraps_at_end`: a loop of 0 to 1,000 samples, three blocks of
/// 400 from the start: the playhead is at 200, having jumped back on the
/// 1,000th frame.
#[test]
fn loop_wraps_at_end() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    for action in [
        SetLoopRange {
            start: 0.0,
            end: 1_000.0 / 48_000.0,
        },
        SetLooping { on: true },
        Play,
    ] {
        controller.execute(action).unwrap();
    }
    let mut block = Block::new(0, 400, RATE);
    for _ in 0..2 {
        rig.run(&mut processor, &block);
        block = block.next();
    }
    rig.run(&mut processor, &block);
    assert_eq!(timeline(&rig), [(0, 800, true), (200, 0, true)], "jumped back on the loop's end");
    assert_eq!(processor.state().position_at(block.end()), Samples(200));
}

/// Old `loop_wraps_when_block_overshoots_by_multiple_iterations`: a loop of
/// 100 to 200 samples, from 150, 1,050 frames on: round the loop ten and a
/// half times, at 100. (The contract refuses a loop under 10 ms, so the
/// old numbers go into the model the processor evaluates, directly; the
/// processor's many jumps in one block: `process.rs:
/// a_short_loop_jumps_back_as_often_as_it_must`.)
#[test]
fn loop_wraps_when_block_overshoots_by_multiple_iterations() {
    let state = TransportState {
        playing: true,
        anchor: Samples(150),
        anchor_clock: 0,
        looping: true,
        loop_range: Some(LoopRange {
            start: Samples(100),
            end: Samples(200),
        }),
        ..START
    };
    assert_eq!(state.position_at(1_050), Samples(100));
}

/// Old `snapshot_seconds_and_musical_track_playhead`: at 24,000 samples
/// (half a second), 120 bpm, the playhead is one beat in.
#[test]
fn snapshot_seconds_and_musical_track_playhead() {
    let (controller, mut processor) = transport(START);
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(Seek { seconds: 0.5 }).unwrap();
    rig.run(&mut processor, &Block::new(0, 512, RATE));
    let state = processor.state();
    let here = state.position_at(512);
    assert_eq!(here, Samples(24_000));
    assert!((RATE.seconds(here).0 - 0.5).abs() < 1e-9);
    assert!((state.beats(here).0 - 1.0).abs() < 1e-9);
}

// ── block.rs (the locate slot) ──────────────────────────────────────────

/// Old `armed_locate_is_seen_until_consumed`: a locate sent is what the
/// transport will do (`sent`) until the processor applies it, on the next
/// block, and then once: the block after moves on from it. Playing, it is
/// a locate under way: the old place plays on [`transport::DECLICK_FRAMES`]
/// (old Studio's 128, 256 since following asked for 5 to 10 ms) and the
/// playhead lands as far past the target (old Studio's declick).
#[test]
fn armed_locate_is_seen_until_consumed() {
    let fade = transport::DECLICK_FRAMES as i64;
    let (controller, mut processor) = transport(TransportState { playing: true, ..START });
    let mut rig = Rig::new(&processor, &Format { max_frames: 512, ..FORMAT });
    controller.execute(Seek { seconds: 1.0 }).unwrap();
    assert_eq!(
        controller.sent().locating.map(|locate| locate.to),
        Some(Samples(48_000 + fade)),
        "seen as sent"
    );
    assert_eq!(controller.state().locating, None, "not yet applied");
    let block = Block::new(0, 512, RATE);
    rig.run(&mut processor, &block);
    assert_eq!(
        timeline(&rig),
        [(0, 0, true), (fade as u32, 48_000 + fade, true)],
        "the old place, then the jump"
    );
    rig.run(&mut processor, &block.next());
    assert_eq!(timeline(&rig), [(0, 48_512, true)], "and consumed: not applied again");
}

/// Old `a_newer_arm_survives_consuming_the_older`: two locates sent before
/// a block: the newer is where it lands.
#[test]
fn a_newer_arm_survives_consuming_the_older() {
    let fade = transport::DECLICK_FRAMES as i64;
    let (controller, mut processor) = transport(TransportState { playing: true, ..START });
    let mut rig = Rig::new(&processor, &Format { max_frames: 512, ..FORMAT });
    controller.execute(Seek { seconds: 5.0 / 48.0 }).unwrap();
    controller.execute(Seek { seconds: 9.0 / 48.0 }).unwrap();
    rig.run(&mut processor, &Block::new(0, 512, RATE));
    assert_eq!(timeline(&rig), [(0, 0, true), (fade as u32, 9_000 + fade, true)]);
}

/// Old `cancel_disarms`: a locate armed, then cancelled, never happens:
/// sent before the block applies it, the seek is taken back and the block
/// plays on from where it was, with no jump and no declick notice.
#[test]
fn cancel_disarms() {
    let (controller, mut processor) = transport(TransportState { playing: true, ..START });
    let mut rig = Rig::new(&processor, &FORMAT);
    controller.execute(Seek { seconds: 1.0 }).unwrap();
    controller.execute(CancelSeek).unwrap();
    assert_eq!(controller.sent().locating, None, "taken back as sent");
    rig.run(&mut processor, &Block::new(0, 256, RATE));
    assert_eq!(timeline(&rig), [(0, 0, true)], "no jump");
    let declick = rig.output::<Timeline>(1).expect("the declick output");
    assert_eq!(declick.iter().count(), 0, "and nothing to fade");
    rig.run(&mut processor, &Block::new(256, 256, RATE));
    assert_eq!(timeline(&rig), [(0, 256, true)], "playing on");
}

// ── bundle.rs (the soft clock) ──────────────────────────────────────────

/// Old `soft_clock_recovery_unfreezes_playhead`: with no device calling
/// back (one that died), the playhead keeps moving by a clock of its own,
/// and hands back to the device when one runs again. (The old test slept
/// on the wall clock; a port runs it on a fake clock.)
#[test]
#[ignore = "not built: a clock that keeps the playhead moving when the sound card stops calling back (sound-card counts a stream error as an xrun and nothing else drives the graph)"]
fn soft_clock_recovery_unfreezes_playhead() {
    unimplemented!("a soft clock behind the device");
}
