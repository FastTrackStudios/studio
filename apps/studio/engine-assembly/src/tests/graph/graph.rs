//! One graph, every media kind, one clock: fan-out, fan-in, a send, a
//! sidechain, delay compensation, and sample-accurate events.

use crate::tests::graph::common::{FIRST, FRAMES, Recording, demo, run};
use crate::tests::graph::toys::gain::gain;
use dmx::DmxEvent;
use video::FrameHandle;

fn dmx(channel: u16, level: u8, offset: u32) -> DmxEvent {
    DmxEvent {
        offset,
        universe: 1,
        channel,
        level,
    }
}

#[test]
fn every_media_kind_runs_in_one_graph_on_one_clock() {
    let mut demo = demo();
    assert_eq!(demo.graph.latency(), 100, "the snare's look-ahead");
    let mut out = Recording::default();
    run(&mut demo, FIRST, 60, &mut out);

    // Frame 1,100: the kick (1.0) and its send through the bus (0.5) arrive
    // together, and the snare, 100 frames late through its look-ahead, meets
    // the kick on the ducker's sidechain and is ducked to 0.25.
    // Frames 1,600 and 3,100: a click for each note, 100 frames after it.
    assert_eq!(out.audio, [(1_100, 1.75, 1.75), (1_600, 1.0, 1.0), (3_100, 1.0, 1.0)]);

    // Each cue on its frame plus the same 100: the one written at 1,000, the
    // one the kick's sound fires on the kick's frame, and one for each note,
    // on the frame its click sounds.
    assert_eq!(
        out.dmx,
        [
            (1_100, dmx(0, 255, 1_100 % 64)),
            (1_100, dmx(3, 255, 1_100 % 64)),
            (1_600, dmx(1, 255, 1_600 % 64)),
            (3_100, dmx(2, 128, 3_100 % 64))
        ]
    );

    // A picture every 800 frames, shown 100 frames later.
    assert_eq!(
        out.video,
        [100, 900, 1_700, 2_500, 3_300].map(|at: u64| (at, FrameHandle((at / 800) as u32)))
    );
}

#[test]
fn a_cue_lands_on_the_exact_frame_inside_its_block() {
    let mut demo = demo();
    let mut out = Recording::default();
    run(&mut demo, FIRST, 20, &mut out);
    // Written at 1,000 (block 15, offset 40), out at 1,100: block 17, offset 12.
    assert_eq!(out.dmx.first(), Some(&(1_100, dmx(0, 255, 12))));
    assert_eq!(1_100 / u64::from(FRAMES), 17);
}

#[test]
fn a_fader_s_level_reaches_its_processor_as_a_value() {
    let mut demo = demo();
    demo.kick_fader.set_level(0.5); // from the control side, any time
    let mut out = Recording::default();
    run(&mut demo, FIRST, 20, &mut out);
    assert_eq!(
        out.audio.first(),
        Some(&(1_100, 1.25, 1.25)),
        "the kick at half, its send and the ducked snare unchanged"
    );
}

#[test]
fn editing_the_graph_while_sound_is_in_flight_keeps_it() {
    let mut demo = demo();
    let mut out = Recording::default();
    // Run to frame 1,088: the kick has left its source and is inside the
    // delays that hold it back 100 frames.
    let block = run(&mut demo, FIRST, 17, &mut out);
    let extra = demo.graph.add(gain(1.0).1).unwrap();
    demo.graph.commit().unwrap();
    run(&mut demo, block, 10, &mut out);
    assert_eq!(
        out.audio.first(),
        Some(&(1_100, 1.75, 1.75)),
        "unchanged connections keep what's in their delays"
    );
    assert!(
        demo.processor.output::<audio::Audio>(extra, 0).is_some(),
        "and the new processor runs"
    );
}

#[test]
fn rerouting_a_send_takes_effect_at_the_next_block() {
    let mut demo = demo();
    // Take the send off the bus and put it straight into the master.
    demo.graph.disconnect(demo.send, "out", demo.bus, "in").unwrap();
    demo.graph.connect(demo.send, "out", demo.master, "in").unwrap();
    demo.graph.commit().unwrap();
    let mut out = Recording::default();
    run(&mut demo, FIRST, 20, &mut out);
    assert_eq!(
        out.audio.first(),
        Some(&(1_100, 1.75, 1.75)),
        "the same sum by another route, still aligned"
    );

    // Then take it away, and play the same bars again.
    demo.graph.disconnect(demo.send, "out", demo.master, "in").unwrap();
    demo.graph.commit().unwrap();
    let mut out = Recording::default();
    run(&mut demo, FIRST, 20, &mut out);
    assert_eq!(
        out.audio.first(),
        Some(&(1_100, 1.25, 1.25)),
        "the kick and the ducked snare, no send"
    );
}
