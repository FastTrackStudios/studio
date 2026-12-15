//! Declared latency, measured, and delay compensation for every media kind.

use crate::tests::graph::common::FORMAT;
use crate::tests::graph::common::{Camera, FIRST, Impulses, Notes, Recording};
use crate::tests::graph::toys::click_voice::ClickVoice;
use crate::tests::graph::toys::cue_player::{Cue, Trigger, cue_player};
use crate::tests::graph::toys::ducker::Ducker;
use crate::tests::graph::toys::fixed_delay::FixedDelay;
use crate::tests::graph::toys::frame_pass::FramePass;
use crate::tests::graph::toys::gain::gain;
use crate::tests::graph::toys::legato_voice::{ATTACK, LegatoVoice, PREFIRE};
use audio::Audio;
use dmx::Dmx;
use graph::NodeId;
use graph_engine::{GraphProcessor, graph};
use midi::{Midi, MidiEvent};
use processor::Processor;
use time::Block;
use video::{FrameHandle, Video};

fn run(processor: &mut GraphProcessor, blocks: u32, outlets: [Option<NodeId>; 4]) -> Recording {
    let [audio, dmx, midi, video] = outlets;
    let (mut out, mut block) = (Recording::default(), FIRST);
    for _ in 0..blocks {
        processor.process(&block).unwrap();
        out.take(processor, &block, audio, dmx, midi, video);
        block = block.next();
    }
    out
}

#[test]
fn an_impulse_through_two_paths_of_different_latency_arrives_once_to_the_sample() {
    let (mut graph, mut processor) = graph(FORMAT, 8);
    let source = graph.add(Impulses { at: vec![777], level: 1.0 }).unwrap();
    let slow = graph.add(FixedDelay::new(37, &FORMAT)).unwrap();
    let fast = graph.add(gain(1.0).1).unwrap();
    let out = graph.add_outlet::<Audio>().unwrap();
    for (from, to) in [(source, slow), (source, fast), (slow, out), (fast, out)] {
        graph.connect(from, "out", to, "in").unwrap();
    }
    graph.commit().unwrap();
    let recorded = run(&mut processor, 20, [Some(out), None, None, None]);
    assert_eq!(recorded.audio, [(814, 2.0, 2.0)], "both copies on frame 777 + 37, summed");
    assert_eq!(processor.latency(), 37);
}

#[test]
fn midi_dmx_and_video_are_held_back_with_the_audio() {
    // 250 frames of audio latency: more than three blocks.
    let (mut graph, mut processor) = graph(FORMAT, 16);
    let sound = graph
        .add(Impulses {
            at: vec![1_000],
            level: 1.0,
        })
        .unwrap();
    let look_ahead = graph.add(FixedDelay::new(250, &FORMAT)).unwrap();
    let notes = graph
        .add(Notes(vec![
            (1_000, MidiEvent::note_on(0, 0, 60, 100)),
            (1_063, MidiEvent::note_off(0, 0, 60)),
        ]))
        .unwrap();
    let (cues, cue) = cue_player();
    cues.follow(&[Cue {
        trigger: Trigger::At(1_000),
        universe: 1,
        channel: 4,
        level: 200,
    }]);
    let cue = graph.add(cue).unwrap();
    let camera = graph.add(Camera { every: 1_000 }).unwrap();
    let outs = [
        graph.add_outlet::<Audio>().unwrap(),
        graph.add_outlet::<Dmx>().unwrap(),
        graph.add_outlet::<Midi>().unwrap(),
        graph.add_outlet::<Video>().unwrap(),
    ];
    for (from, output, to) in [
        (sound, "out", look_ahead),
        (look_ahead, "out", outs[0]),
        (cue, "dmx", outs[1]),
        (notes, "out", outs[2]),
        (camera, "out", outs[3]),
    ] {
        graph.connect(from, output, to, "in").unwrap();
    }
    graph.commit().unwrap();

    let recorded = run(&mut processor, 40, outs.map(Some));
    assert_eq!(recorded.audio, [(1_250, 1.0, 1.0)]);
    assert_eq!(
        recorded
            .dmx
            .iter()
            .map(|(at, event)| (*at, event.channel, event.level))
            .collect::<Vec<_>>(),
        [(1_250, 4, 200)]
    );
    assert_eq!(
        recorded.midi.iter().map(|(at, event)| (*at, event.bytes[0])).collect::<Vec<_>>(),
        [(1_250, 0x90), (1_313, 0x80)],
        "each message the same 250 later"
    );
    assert_eq!(
        recorded.video,
        [(250, FrameHandle(0)), (1_250, FrameHandle(1)), (2_250, FrameHandle(2))]
    );
}

/// A processor's measured latency through a graph: send a note or an
/// impulse in at frame 100 and see where it comes out.
fn measured(processor: impl Processor + 'static, input: &str, output: &str) -> Option<u64> {
    let (mut graph, mut runner) = graph(FORMAT, 8);
    let declared = processor.latency();
    let under_test = graph.add(processor).unwrap();
    let ports = [
        (
            graph.add(Impulses { at: vec![100], level: 1.0 }).unwrap(),
            graph.add_outlet::<Audio>().unwrap(),
        ),
        (
            graph.add(Notes(vec![(100, MidiEvent::note_on(0, 0, 60, 127))])).unwrap(),
            graph.add_outlet::<Dmx>().unwrap(),
        ),
        (graph.add(Camera { every: 100_000 }).unwrap(), graph.add_outlet::<Video>().unwrap()),
    ];
    // Whichever source fits the input, and whichever outlet fits the output.
    let source = ports
        .iter()
        .map(|(source, _)| *source)
        .find(|source| graph.connect(*source, "out", under_test, input).is_ok())?;
    let outlet = ports
        .iter()
        .map(|(_, outlet)| *outlet)
        .find(|outlet| graph.connect(under_test, output, *outlet, "in").is_ok())?;
    graph.commit().unwrap();
    let recorded = run(&mut runner, 20, [Some(outlet), Some(outlet), None, Some(outlet)]);
    let first = recorded
        .audio
        .first()
        .map(|(at, ..)| *at)
        .or(recorded.dmx.first().map(|(at, _)| *at))
        .or(recorded.video.first().map(|(at, _)| *at))?;
    let start = if source == ports[2].0 { 0 } else { 100 };
    assert_eq!(graph.latency(), declared, "the graph's latency is the processor's");
    Some(first - start)
}

#[test]
fn every_toy_processor_s_measured_latency_is_its_declared_latency() {
    let (cues, cue) = cue_player();
    cues.follow(&[Cue {
        trigger: Trigger::Note(60),
        universe: 1,
        channel: 0,
        level: 255,
    }]);
    let cases = [
        ("gain", measured(gain(1.0).1, "in", "out"), 0),
        ("fixed delay", measured(FixedDelay::new(300, &FORMAT), "in", "out"), 300),
        (
            "ducker",
            measured(
                Ducker {
                    threshold: 2.0,
                    depth: 0.0,
                },
                "in",
                "out",
            ),
            0,
        ),
        ("click voice", measured(ClickVoice, "notes", "out"), 0),
        ("frame pass", measured(FramePass::new(90, &FORMAT), "in", "out"), 90),
    ];
    for (name, measured, declared) in cases {
        assert_eq!(measured, Some(declared), "{name}");
    }
    assert_eq!(measured(cue, "notes", "dmx"), Some(0), "cue player");
}

#[test]
fn a_block_is_any_length_up_to_the_longest() {
    let (mut graph, mut processor) = graph(FORMAT, 4);
    let source = graph
        .add(Impulses {
            at: vec![1_000],
            level: 1.0,
        })
        .unwrap();
    let look_ahead = graph.add(FixedDelay::new(100, &FORMAT)).unwrap();
    let out = graph.add_outlet::<Audio>().unwrap();
    graph.connect(source, "out", look_ahead, "in").unwrap();
    graph.connect(look_ahead, "out", out, "in").unwrap();
    graph.commit().unwrap();
    let mut recorded = Recording::default();
    let mut start = 0;
    for frames in [512, 1, 300, 7, 512, 64].into_iter().cycle().take(12) {
        let block = Block::new(start, frames, crate::tests::graph::common::RATE);
        processor.process(&block).unwrap();
        recorded.take(&processor, &block, Some(out), None, None, None);
        start = block.end();
    }
    assert_eq!(recorded.audio, [(1_100, 1.0, 1.0)]);
}

#[test]
fn a_voice_that_looks_ahead_starts_10_ms_early_and_lands_on_time() {
    // One note at frame 2,000 into two voices: a click, and a legato voice
    // that needs 10 ms (480 frames) before a note to prefire into it.
    let (mut graph, mut processor) = graph(FORMAT, 8);
    let notes = graph.add(Notes(vec![(2_000, MidiEvent::note_on(0, 0, 60, 127))])).unwrap();
    let legato = graph.add(LegatoVoice::new(480)).unwrap();
    let click = graph.add(ClickVoice).unwrap();
    let out = graph.add_outlet::<Audio>().unwrap();
    for voice in [legato, click] {
        graph.connect(notes, "out", voice, "notes").unwrap();
        graph.connect(voice, "out", out, "in").unwrap();
    }
    graph.commit().unwrap();
    let recorded = run(&mut processor, 50, [Some(out), None, None, None]);
    // The click and the legato attack together on 2,480; the prefire 480
    // frames before them, which is before the note reached any voice.
    assert_eq!(recorded.audio, [(2_000, PREFIRE, PREFIRE), (2_480, ATTACK + 1.0, ATTACK + 1.0)]);
    assert_eq!(processor.latency(), 480, "the lookahead is the graph's latency");
}
