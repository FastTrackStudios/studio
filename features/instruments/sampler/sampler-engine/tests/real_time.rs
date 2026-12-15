//! The audio thread neither allocates nor frees through a storm of notes
//! (many voices, played sharp and flat, with the sampler's own attack and a
//! short release, stolen and ended), while another thread sets every
//! parameter; and what it plays is, to the bit, what it played before the
//! voice engine stopped allocating.

mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use audio::Audio;
use midi::{Midi, MidiEvent};
use parameters::{Normalized, ParameterId};
use processor::{Format, Rig};
use sampler::id;
use sampler_engine::{Sampler, SamplerController, SamplerProcessor};
use support::{Fixture, SR};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

/// Block `n`'s messages: a chord of three struck every third block, each
/// note let go four blocks later, so a dozen voices overlap and more end
/// every block than start.
fn storm(n: u32, events: &mut Vec<MidiEvent>) {
    events.clear();
    let root = |n: u32| 36 + (n * 7 % 48) as u8;
    if n.is_multiple_of(3) {
        for (k, step) in [0, 4, 7].into_iter().enumerate() {
            events.push(MidiEvent::note_on(10 + 40 * k as u32, 0, root(n) + step, 40 + (n * 13 % 87) as u8));
        }
    }
    if n >= 12 && (n - 12).is_multiple_of(3) {
        for (k, step) in [0, 4, 7].into_iter().enumerate() {
            events.push(MidiEvent::note_off(5 + 50 * k as u32, 0, root(n - 12) + step));
        }
    }
}

/// The settings the fixed render walks through, one every `PHASE` blocks:
/// as the library ships, sharp, flat, the sampler's own envelope with a
/// short release, and both at once.
const PHASE: u32 = 40;
const SETTINGS: &[&[(&str, f64)]] = &[
    &[],
    &[(id::TUNE, 0.65), (id::FINE_TUNE, 0.8)],
    &[(id::TUNE, 0.3), (id::FINE_TUNE, 0.1)],
    &[(id::ENVELOPE, 1.0), (id::ATTACK, 0.02), (id::RELEASE, 0.01)],
    &[
        (id::TUNE, 0.58),
        (id::ENVELOPE, 1.0),
        (id::ATTACK, 0.1),
        (id::RELEASE, 0.002),
        (id::PAN, 0.2),
    ],
    &[
        (id::TUNE, 0.45),
        (id::ENVELOPE, 1.0),
        (id::ATTACK, 0.0),
        (id::RELEASE, 0.0),
        (id::GAIN, 0.6),
    ],
];

/// FNV-1a over every sample's bits.
fn fnv(hash: &mut u64, samples: &[f32]) {
    for sample in samples {
        for byte in sample.to_bits().to_le_bytes() {
            *hash ^= u64::from(byte);
            *hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
}

/// The fixed note sequence through the engine, every setting in turn: the
/// hash of both channels, and the loudest sample.
fn fixed_render() -> (u64, f32) {
    let fixture = Fixture::new();
    let (controller, mut processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room for a bank");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    let (mut hash, mut peak) = (0xcbf2_9ce4_8422_2325_u64, 0.0_f32);
    let mut events = Vec::new();
    for n in 0..PHASE * SETTINGS.len() as u32 + 20 {
        if n % PHASE == 0
            && let Some(setting) = SETTINGS.get((n / PHASE) as usize)
        {
            controller.set_all(setting.iter().map(|(name, value)| {
                (
                    sampler::position(name).expect("a sampler parameter") as u32,
                    Normalized::new(*value),
                )
            }));
        }
        storm(n, &mut events);
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Midi>(0).expect("a midi input");
        for event in &events {
            input.push(*event);
        }
        rig.run(&mut processor, &block);
        controller.collect();
        let out = rig.output::<Audio>(0).expect("an audio output");
        for channel in 0..2 {
            fnv(&mut hash, out.channel(channel));
            peak = out.channel(channel).iter().fold(peak, |peak, s| peak.max(s.abs()));
        }
        block = block.next();
    }
    (hash, peak)
}

/// What the fixed render was, before the voice engine stopped allocating
/// on the audio thread (commit d5479c0e5).
const RECORDED: u64 = 0x3c98_7de2_b02b_3cba;

#[test]
fn the_fixed_render_is_what_it_was_to_the_bit() {
    let (hash, peak) = fixed_render();
    assert!(peak > 0.01, "it played: {peak}");
    assert_eq!(hash, RECORDED, "the sound changed: {hash:#x}");
}

/// A sampler playing the fixture, a rig for it, and a thread that sets
/// every parameter, sharp and flat and the envelope set included, and frees
/// what the audio thread gives back, until it's told to stop.
fn storming() -> (
    SamplerController,
    SamplerProcessor,
    Rig,
    Arc<AtomicBool>,
    thread::JoinHandle<(u32, usize)>,
) {
    let fixture = Fixture::new();
    let (controller, processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room for the bank");
    let rig = Rig::new(&processor, &FORMAT);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let (mut n, mut freed) = (0_u32, 0);
            while !done.load(Ordering::Relaxed) {
                let index = n % sampler::PARAMETER_COUNT as u32;
                // Every parameter across its range: the tunings sharp and
                // flat, the envelope set half the time, attack and release
                // short and long.
                let value = f64::from(n.wrapping_mul(37) % 101) / 100.0;
                let value = if index == sampler::number::ENVELOPE {
                    f64::from(n / 7 % 2)
                } else {
                    value
                };
                controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
                freed += controller.collect();
                n += 1;
                thread::yield_now();
            }
            (n, freed + controller.collect())
        })
    };
    (controller, processor, rig, done, turner)
}

#[test]
fn a_storm_of_notes_neither_allocates_nor_frees_on_the_audio_thread() {
    let (controller, mut processor, mut rig, done, turner) = storming();
    // Sharp, with the sampler's attack and a short release, from the first
    // block, before the turner has moved anything.
    for (name, value) in [(id::TUNE, 0.7), (id::ENVELOPE, 1.0), (id::ATTACK, 0.05), (id::RELEASE, 0.005)] {
        controller
            .set(&ParameterId::name(name), Normalized::new(value))
            .expect("a sampler parameter");
    }
    let mut events = Vec::with_capacity(16);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    let blocks = 3_000;
    let peak = architect::rt::assert_no_alloc(|| {
        let mut peak = 0.0_f32;
        for n in 0..blocks {
            storm(n, &mut events);
            rig.clear_inputs(FRAMES);
            if let Some(input) = rig.input::<Midi>(0) {
                for event in &events {
                    input.push(*event);
                }
            }
            rig.run(&mut processor, &block);
            if let Some(out) = rig.output::<Audio>(0) {
                peak = out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs()));
            }
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let (changes, freed) = turner.join().expect("the turner finished");
    assert!(changes > 0, "parameters were set while it played");
    assert!(peak > 0.0, "it played");
    // Every chord's three voices ended and came back to be freed here (the
    // last few chords' may still sound).
    assert!(freed > 2_900, "the voices that ended were freed on the control side: {freed}");
}

/// The check itself: a free counts, not only an allocation.
#[test]
#[should_panic(expected = "allocated or freed 1 time")]
fn freeing_on_the_audio_thread_is_caught_by_the_allocation_guard() {
    let boxed = std::hint::black_box(Box::new(7_u64));
    architect::rt::assert_no_alloc(move || drop(boxed));
}
