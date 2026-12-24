//! The sampler's parameters, by `process` called by hand: it plays exactly
//! what the bank plays called directly with the same playback, through
//! parameter changes; its declared latency is what a note measures; a
//! parameter it doesn't have is refused; a slot's list of values is the
//! whole truth; and no parameter allocates on the audio thread.

use super::support;

use crate::{Sampler, SamplerError, Values};
use audio::Audio;
use midi::{Midi, MidiEvent};
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use sampler::id;
use sampler_bank::SamplerBank;
use support::{Fixture, SR};
use time::{Block, SampleRate};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const FRAMES: u32 = 256;
const BLOCKS: usize = 60;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

fn messages(n: usize) -> Vec<MidiEvent> {
    match n {
        0 => vec![MidiEvent::note_on(100, 0, 60, 100)],
        25 => vec![MidiEvent::note_on(40, 0, 67, 90)],
        40 => vec![MidiEvent::note_off(30, 0, 60)],
        50 => vec![MidiEvent::note_off(0, 0, 67)],
        _ => Vec::new(),
    }
}

/// Every parameter changed, before its block.
const CHANGES: &[(usize, &str, f64)] = &[
    (5, id::GAIN, 0.7),
    (8, id::PAN, 0.8),
    (12, id::TUNE, 0.6),
    (15, id::FINE_TUNE, 0.3),
    (20, id::ENVELOPE, 1.0),
    (20, id::ATTACK, 0.4),
    (20, id::RELEASE, 0.3),
    (45, id::ENVELOPE, 0.0),
];

fn through_the_engine(fixture: &Fixture, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room for a bank");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..BLOCKS {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a sampler parameter");
        }
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Midi>(0).expect("a midi input");
        for event in messages(n) {
            input.push(event);
        }
        rig.run(&mut processor, &block);
        let played = rig.output::<Audio>(0).expect("an audio output");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The bank called directly: its playback set where the values change, each
/// block rendered up to its messages' frames.
fn by_hand(fixture: &Fixture) -> [Vec<f32>; 2] {
    let parameters = sampler::parameters();
    let mut bank: SamplerBank = fixture.bank();
    let mut values = Values::default();
    bank.set_playback(&crate::playback(&values));
    let mut out = [Vec::new(), Vec::new()];
    let mut scratch = vec![0.0_f32; FRAMES as usize * 2];
    let mut run = |bank: &mut SamplerBank, frames: usize, out: &mut [Vec<f32>; 2]| {
        let part = &mut scratch[..frames * 2];
        part.fill(0.0);
        bank.render(part);
        for frame in part.as_chunks::<2>().0 {
            out[0].push(frame[0]);
            out[1].push(frame[1]);
        }
    };
    for n in 0..BLOCKS {
        let before = values;
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            let at = sampler::position(name).expect("a sampler parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values != before {
            bank.set_playback(&crate::playback(&values));
        }
        let mut at = 0;
        for event in messages(n) {
            let offset = event.offset as usize;
            if offset > at {
                run(&mut bank, offset - at, &mut out);
                at = offset;
            }
            let [status, data1, data2] = event.bytes;
            bank.midi_message(status & 0x0f, status & 0xf0, data1, data2);
        }
        run(&mut bank, FRAMES as usize - at, &mut out);
    }
    out
}

#[test]
fn it_plays_what_the_bank_plays_called_directly_through_parameter_changes() {
    let fixture = Fixture::new();
    let engine = through_the_engine(&fixture, CHANGES);
    let direct = by_hand(&fixture);
    assert!(engine[0].iter().any(|s| s.abs() > 1e-3), "it played");
    for channel in 0..2 {
        if let Some(k) = engine[channel]
            .iter()
            .zip(&direct[channel])
            .position(|(a, b)| a.to_bits() != b.to_bits())
        {
            panic!(
                "channel {channel}: first difference at frame {k}: {} against {}",
                engine[channel][k], direct[channel][k]
            );
        }
    }
}

#[test]
fn each_change_is_heard_from_its_block() {
    let fixture = Fixture::new();
    let plain = through_the_engine(&fixture, &[]);
    let frame = |block: usize| block * FRAMES as usize;
    for (block, name, value) in CHANGES.iter().take(4) {
        let changed = through_the_engine(&fixture, &[(*block, name, *value)]);
        assert_eq!(
            plain[0][..frame(*block)],
            changed[0][..frame(*block)],
            "{name}: nothing changes before its block"
        );
        assert_ne!(
            plain[0][frame(*block)..],
            changed[0][frame(*block)..],
            "{name}: heard from its block"
        );
    }
    // The envelope set: the C let go on block 40 fades over the release set,
    // not the library's.
    let set = through_the_engine(&fixture, &[(20, id::ENVELOPE, 1.0), (20, id::RELEASE, 0.3)]);
    let off = frame(40) + 30;
    assert_eq!(plain[0][..off], set[0][..off], "the same until the C is let go");
    assert_ne!(plain[0][off..], set[0][off..], "its release is the one set");
    // Gain 0.7 of -60..12 dB is -9.6 dB: a third as loud, on both sides.
    let quieter = through_the_engine(&fixture, &[(0, id::GAIN, 0.7)]);
    let ratio = quieter[1][10_000] / plain[1][10_000];
    assert!((ratio - 10_f32.powf(-9.6 / 20.0)).abs() < 1e-4, "{ratio}");
}

#[test]
fn its_declared_latency_is_what_a_note_measures() {
    let fixture = Fixture::new();
    let (controller, mut processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..3 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            rig.input::<Midi>(0)
                .expect("a midi input")
                .push(MidiEvent::note_on(100, 0, 60, 127));
        }
        rig.run(&mut processor, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(0));
        block = block.next();
    }
    // The bank's own onset for a note on its first frame.
    let mut bank = fixture.bank();
    bank.midi_message(0, 0x90, 60, 127);
    let mut own = vec![0.0; FRAMES as usize * 2];
    bank.render(&mut own);
    let own = own
        .as_chunks::<2>()
        .0
        .iter()
        .position(|frame| frame[0] != 0.0)
        .expect("the bank sounded");
    let onset = heard.iter().position(|s| *s != 0.0).expect("the note sounded");
    let late = onset - (FRAMES as usize + 100) - own;
    assert_eq!(late as u32, processor.latency());
    assert_eq!(late, 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Sampler::new(FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("library"), Normalized::new(0.5)),
        Err(SamplerError::NoSuchParameter { .. })
    ));
    assert!(matches!(
        controller.set_index(sampler::PARAMETER_COUNT as u32, Normalized::new(0.5)),
        Err(SamplerError::NoSuchParameter { .. })
    ));
    controller
        .set_index(sampler::number::PAN, Normalized::new(0.25))
        .expect("a sampler parameter");
    assert_eq!(controller.values().get(id::PAN), -0.5);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Sampler::new(FRAMES);
    let (gain, tune) = (sampler::number::GAIN, sampler::number::TUNE);
    controller.set_all([
        (gain, Normalized::new(0.0)),
        (tune, Normalized::new(1.0)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::GAIN), controller.values().get(id::TUNE)),
        (-60.0, 24.0)
    );
    controller.set_all([(tune, Normalized::new(1.0))]);
    assert_eq!(controller.values().get(id::GAIN), 0.0, "the contract's default gain");
}

/// Every parameter, set to three values with a note held: the audio thread
/// allocates nothing in the blocks after (nor when notes start and end:
/// tests/no_alloc.rs, tests/real_time.rs).
#[test]
fn no_parameter_allocates_on_the_audio_thread() {
    let fixture = Fixture::new();
    let mut allocated = Vec::new();
    for index in 0..sampler::PARAMETER_COUNT as u32 {
        for value in [0.0, 0.37, 1.0] {
            let (controller, mut processor) = Sampler::new(FRAMES);
            controller.play(fixture.bank()).expect("room");
            let mut rig = Rig::new(&processor, &FORMAT);
            let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
            rig.clear_inputs(FRAMES);
            rig.input::<Midi>(0).expect("a midi input").push(MidiEvent::note_on(0, 0, 60, 100));
            rig.run(&mut processor, &block);
            block = block.next();
            // The envelope set, so attack and release are in force.
            controller
                .set_index(sampler::number::ENVELOPE, Normalized::new(1.0))
                .expect("a sampler parameter");
            controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
            let ((), calls) = architect::rt::allocator_calls(|| {
                for _ in 0..3 {
                    rig.clear_inputs(FRAMES);
                    rig.run(&mut processor, &block);
                    block = block.next();
                }
            });
            if calls > 0 {
                allocated.push(format!("{:?} = {value}: {calls}", sampler::parameters()[index as usize].id));
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
