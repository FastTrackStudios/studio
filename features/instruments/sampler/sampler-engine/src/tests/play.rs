//! `process`, called by hand: the sampler plays each MIDI message on its own
//! frame, and what it plays is the bank's, and so the voice engine's.

use super::support;

use crate::Sampler;
use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Processor, Rig};
use support::{Fixture, SR};
use time::{Block, SampleRate};

const FRAMES: u32 = 256;
const BLOCKS: u32 = 60;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

/// The messages of block `n`: middle C on at frame 100 of the first block,
/// off at frame 30 of the 41st.
fn messages(n: u32) -> Vec<MidiEvent> {
    match n {
        0 => vec![MidiEvent::note_on(100, 0, 60, 100)],
        40 => vec![MidiEvent::note_off(30, 0, 60)],
        _ => Vec::new(),
    }
}

/// Play every block through `render(from, to, interleaved)` and `message`,
/// splitting each block at its messages' frames: (left, right).
fn by_hand(mut render: impl FnMut(&mut [f32]), mut message: impl FnMut(MidiEvent)) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut scratch = vec![0.0_f32; FRAMES as usize * 2];
    for n in 0..BLOCKS {
        let mut at = 0;
        let mut run = |from: usize, to: usize, left: &mut Vec<f32>, right: &mut Vec<f32>| {
            let part = &mut scratch[..(to - from) * 2];
            part.fill(0.0);
            render(part);
            for frame in part.as_chunks::<2>().0 {
                left.push(frame[0]);
                right.push(frame[1]);
            }
        };
        for event in messages(n) {
            let offset = event.offset as usize;
            if offset > at {
                run(at, offset, &mut left, &mut right);
                at = offset;
            }
            message(event);
        }
        run(at, FRAMES as usize, &mut left, &mut right);
    }
    (left, right)
}

/// The processor, played through a `Rig`: (left, right).
fn through_the_processor(fixture: &Fixture) -> (Vec<f32>, Vec<f32>, u64) {
    let (controller, mut processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room for a bank");
    let mut rig = Rig::new(&processor, &FORMAT);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..BLOCKS {
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Midi>(0).expect("a midi input");
        for event in messages(n) {
            input.push(event);
        }
        rig.run(&mut processor, &block);
        let out = rig.output::<Audio>(0).expect("an audio output");
        left.extend_from_slice(out.channel(0));
        right.extend_from_slice(out.channel(1));
        block = block.next();
    }
    (left, right, controller.swaps())
}

#[test]
fn it_plays_what_the_bank_plays_frame_for_frame() {
    let fixture = Fixture::new();
    let (left, right, swaps) = through_the_processor(&fixture);
    let mut bank = fixture.bank();
    let (bank_left, bank_right) = {
        let bank = std::cell::RefCell::new(&mut bank);
        by_hand(
            |part| bank.borrow_mut().render(part),
            |event| {
                let [status, data1, data2] = event.bytes;
                bank.borrow_mut().midi_message(status & 0x0f, status & 0xf0, data1, data2);
            },
        )
    };
    assert_eq!(swaps, 1, "the bank was swapped in once");
    assert!(left.iter().any(|s| *s != 0.0), "it made sound");
    assert_eq!(left, bank_left, "left channel");
    assert_eq!(right, bank_right, "right channel");
}

#[test]
fn it_plays_sampler_dsp_voices_from_the_frame_the_note_was_sent() {
    let fixture = Fixture::new();
    let (left, right, _) = through_the_processor(&fixture);
    let mut engine = fixture.engine();
    let (engine_left, engine_right) = {
        let engine = std::cell::RefCell::new(&mut engine);
        by_hand(
            |part| engine.borrow_mut().render(part),
            |event| match event.started_note() {
                Some((note, velocity)) => engine.borrow_mut().note_on(note, velocity),
                None => engine.borrow_mut().note_off(event.bytes[1]),
            },
        )
    };
    assert!(
        left[..100].iter().chain(&right[..100]).all(|s| *s == 0.0),
        "silent before frame 100"
    );
    let first = |samples: &[f32]| samples.iter().position(|s| *s != 0.0);
    assert_eq!(first(&left), first(&engine_left), "it starts on the voice engine's first frame");
    // The bank adds one gain per channel (its block gain and pan law), and
    // nothing else: every frame is the voice engine's, times that.
    for (side, (ours, theirs)) in [(&left, &engine_left), (&right, &engine_right)].into_iter().enumerate() {
        let loudest = (0..theirs.len())
            .max_by(|a, b| theirs[*a].abs().total_cmp(&theirs[*b].abs()))
            .expect("frames");
        let gain = ours[loudest] / theirs[loudest];
        assert!(gain.is_finite() && gain > 0.0, "channel {side}: gain {gain}");
        for (n, (a, b)) in ours.iter().zip(theirs.iter()).enumerate() {
            assert!((a - b * gain).abs() <= 1e-6, "channel {side}, frame {n}: {a} against {b} × {gain}");
        }
    }
}

#[test]
fn before_it_has_a_bank_it_is_silent_and_says_so() {
    let (controller, mut processor) = Sampler::new(FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.input::<Midi>(0).expect("a midi input").push(MidiEvent::note_on(0, 0, 60, 100));
    rig.run(&mut processor, &Block::new(0, FRAMES, SampleRate::constant(SR)));
    let out = rig.output::<Audio>(0).expect("an audio output");
    assert!(out.channel(0).iter().chain(out.channel(1)).all(|s| *s == 0.0));
    assert_eq!(controller.swaps(), 0);
    assert_eq!(processor.latency(), 0, "it declares no latency");
    assert_eq!(processor.ports().len(), 17);
}

#[test]
fn a_replaced_bank_comes_back_to_be_freed_and_the_queue_never_overfills() {
    let fixture = Fixture::new();
    let (controller, mut processor) = Sampler::new(FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    let block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for _ in 0..4 {
        controller.play(fixture.bank()).expect("room");
    }
    assert!(controller.play(fixture.bank()).is_err(), "a fifth waits for the real-time side");
    rig.run(&mut processor, &block);
    assert_eq!(controller.swaps(), 4);
    assert_eq!(controller.collect(), 3, "the empty start and two replaced banks came back");
    for _ in 0..crate::FADE.div_ceil(FRAMES as usize) {
        rig.run(&mut processor, &block);
    }
    assert_eq!(controller.collect(), 1, "the last one replaced has faded out");
    controller.play(fixture.bank()).expect("room again");
}

/// A bank replaced while a key rings fades out: no frame jumps further than
/// the note itself does, and a little later only the new one is left.
#[test]
fn a_bank_replaced_while_it_rings_fades_instead_of_stopping() {
    let fixture = Fixture::new();
    let (controller, mut processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    let mut left: Vec<f32> = Vec::new();
    for n in 0..60 {
        rig.clear_inputs(FRAMES);
        if n == 0 {
            rig.input::<Midi>(0).expect("a midi input").push(MidiEvent::note_on(0, 0, 60, 100));
        }
        if n == 20 {
            controller.play(fixture.bank()).expect("room");
        }
        rig.run(&mut processor, &block);
        left.extend_from_slice(rig.output::<Audio>(0).expect("an audio output").channel(0));
        block = block.next();
    }
    let steepest = |part: &[f32]| part.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    let swapped = 20 * FRAMES as usize;
    let before = steepest(&left[swapped - 4096..swapped]);
    assert!(before > 0.0, "it rang");
    assert!(steepest(&left[swapped - 1..]) <= before * 1.05, "it clicked");
    assert!(left[swapped..swapped + 512].iter().any(|s| s.abs() > 0.01), "it was cut off");
    assert!(left[swapped + crate::FADE..].iter().all(|s| *s == 0.0), "it rings on");
}

/// The pedal pressed before the pack is in: a key let go of rings on.
#[test]
fn a_pedal_pressed_before_the_bank_came_is_down() {
    let fixture = Fixture::new();
    let mut last = [0.0f32; 2];
    for (down, last) in last.iter_mut().enumerate() {
        let (controller, mut processor) = Sampler::new(FRAMES);
        let mut rig = Rig::new(&processor, &FORMAT);
        let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
        for n in 0..BLOCKS * 2 {
            if n == 2 {
                controller.play(fixture.bank()).expect("room for a bank");
            }
            rig.clear_inputs(FRAMES);
            let input = rig.input::<Midi>(0).expect("a midi input");
            let _ = match n {
                0 => input.push(MidiEvent {
                    offset: 0,
                    bytes: [0xb0, 64, if down == 1 { 127 } else { 0 }],
                    turn: None,
                }),
                3 => input.push(MidiEvent::note_on(0, 0, 60, 100)),
                8 => input.push(MidiEvent::note_off(0, 0, 60)),
                _ => true,
            };
            rig.run(&mut processor, &block);
            let out = rig.output::<Audio>(0).expect("an audio output");
            *last = out.channel(0).iter().fold(0.0, |most, s| most.max(s.abs()));
            block = block.next();
        }
    }
    assert!(last[1] > 1e-3 && last[0] < last[1] / 10.0, "without the pedal, with it: {last:?}");
}

#[test]
fn a_kit_tunes_the_piece_on_both_returns_without_doubling_on_master_and_allocates_nothing() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    let wave = root.join("sine.wav");
    sample_stream::cache::create_signal_pack(&root.join("sound.signalpack"), &fixture.spec, root, std::iter::once(wave.as_path()))
        .expect("pack synthetic sine");
    std::fs::write(root.join("piece.signalengine"), "name Piece\nblock { pack sound.signalpack }\n").unwrap();
    let path = root.join("kit.signalpreset");
    std::fs::write(
        &path,
        r#"name Kit
engines (
    { id drum, engine piece.signalengine, overrides ( { param tune_cents, value 1200.0 } ) }
)
note_routing (
    { note 60, targets (drum), articulation Sus }
)
routing (
    { from drum, to main16 }
    { from drum, to main2, gain_db -6.0206 }
)
"#,
    )
    .unwrap();
    let mut bank = sampler_bank::SamplerBank::new(SR);
    bank.load_instrument("kit", &path, Some(root), "", "").expect("kit");
    let caches = bank.sample_caches("kit");
    assert_eq!(caches.len(), 1);
    caches[0].set_live(false);
    let stats = bank.preload_instrument("kit").unwrap();
    assert_eq!(stats.failed, 0);
    let (controller, mut processor) = Sampler::new(FRAMES);
    controller.play(bank).expect("bank");
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.input::<Midi>(0).unwrap().push(MidiEvent::note_on(51, 0, 60, 100));
    architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(0, FRAMES, SampleRate::constant(SR))));
    let samples = |pair| rig.output::<Audio>(pair).unwrap().channel(0);
    assert!(samples(0).iter().all(|s| *s == 0.0));
    assert!(samples(15)[..51].iter().all(|s| *s == 0.0));
    assert!(samples(15)[51..].iter().any(|s| s.abs() > 0.01));
    // A 220 Hz recording up one octave crosses zero every 54.55 frames.
    let crossings = samples(15)[52..]
        .windows(2)
        .filter(|pair| pair[0].is_sign_negative() != pair[1].is_sign_negative())
        .count();
    assert_eq!(crossings, 3);
    for (a, b) in samples(1).iter().zip(samples(15)) {
        assert!((a * 2.0 - b).abs() < 1e-5);
    }
}

#[test]
fn an_offline_bank_plays_a_cold_attack_and_returns_the_worker_to_live_mode() {
    let fixture = Fixture::new();
    let bank = fixture.bank();
    let cache = bank.cache_handle_for(support::ID).expect("loaded instrument");
    assert!(cache.evict_until_under_budget(0).bytes_before > 0);
    let (controller, mut processor) = Sampler::new(FRAMES);
    processor.set_offline(true);
    controller.play(bank).expect("room for a bank");
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.clear_inputs(FRAMES);
    rig.input::<Midi>(0).unwrap().push(messages(0)[0]);
    rig.run(&mut processor, &Block::new(0, FRAMES, SampleRate::constant(SR)));
    assert!(!sample_stream::stream::is_offline());
    let (warm, _, _) = through_the_processor(&fixture);
    assert!(warm[..FRAMES as usize].iter().any(|&x| x != 0.0));
    assert_eq!(rig.output::<Audio>(0).unwrap().channel(0), &warm[..FRAMES as usize]);
}
