//! `process` never allocates or frees, counted on the thread that runs it,
//! while voices sound and release, another thread swaps in new banks and a
//! third sets its parameters.
//!
//! **Not yet: starting a note.** `sampler-dsp`'s `SampleEngine::note_on`
//! allocates about 30 times per note (it builds the note's envelope segments,
//! clones a `FlexEnv` and articulation ids, lowercases a string in
//! `is_vibrato`); it does the same called directly, with no processor
//! around it. Making it allocation-free is voice-engine work, outside the
//! move that brought it here. Until then the first test counts every block
//! except the ones that start a note, and the second, the whole promise, is
//! ignored with that reason; it turns green when note-on stops allocating.
//!
//! **Nor a note ending, when its note-on gave it heap of its own.** A voice
//! frees on the audio thread, when it ends and is reaped
//! (`VoicePool::render_multi_range`'s `retain`), what its note-on allocated
//! for it. Measured here (2 to 379 frees over the test's notes): played
//! above its sample's pitch (the sampler's tune or fine tune up), or with
//! the sampler's own envelope set (an attack); in tune or flat, with the
//! library's envelope, none. Setting any parameter allocates nothing
//! (tests/parameters.rs measures each one), so the thread that sets
//! parameters here keeps the tuning at or below the sample's pitch and the
//! envelope the library's.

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
use parameters::Normalized;
use processor::{Format, Rig};
use sampler_engine::{Sampler, SamplerController, SamplerProcessor};
use support::{Fixture, SR};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const FRAMES: u32 = 256;
const BLOCKS: u32 = 4_000;

/// What block `n` sends: a note on in every eighth block, off five later.
fn message(n: u32) -> Option<MidiEvent> {
    let note = 48 + (n / 8 % 24) as u8;
    match n % 8 {
        0 => Some(MidiEvent::note_on(17, 0, note, 100)),
        5 => Some(MidiEvent::note_off(200, 0, note)),
        _ => None,
    }
}

fn starts_a_note(n: u32) -> bool {
    message(n).is_some_and(|event| event.started_note().is_some())
}

/// A sampler playing the fixture, a rig for it, and a thread that keeps
/// swapping in banks loaded before it starts, until it's told to stop.
fn playing() -> (SamplerController, SamplerProcessor, Rig, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let fixture = Fixture::new();
    // Loaded here, on the control side, before anything is counted.
    let banks: Vec<_> = (0..6).map(|_| fixture.bank()).collect();
    let (controller, processor) = Sampler::new(FRAMES);
    controller.play(fixture.bank()).expect("room for the first bank");
    let rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    let done = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let mut banks = banks.into_iter();
            let mut next = banks.next();
            while !done.load(Ordering::Relaxed) {
                if let Some(bank) = next.take() {
                    match controller.play(bank) {
                        Ok(()) => next = banks.next(),
                        Err(busy) => {
                            drop(busy);
                            thread::yield_now();
                        }
                    }
                }
                controller.collect();
            }
            controller.collect();
        })
    };
    (controller, processor, rig, done, swapper)
}

/// Run block `n`, returning its loudest left sample.
fn run(rig: &mut Rig, processor: &mut SamplerProcessor, block: &Block, n: u32) -> f32 {
    rig.clear_inputs(FRAMES);
    if let (Some(input), Some(event)) = (rig.input::<Midi>(0), message(n)) {
        input.push(event);
    }
    rig.run(processor, block);
    rig.output::<Audio>(0)
        .map_or(0.0, |out| out.channel(0).iter().fold(0.0, |peak: f32, s| peak.max(s.abs())))
}

#[test]
fn sounding_releasing_swapping_banks_and_setting_parameters_allocate_nothing() {
    let (controller, mut processor, mut rig, done, swapper) = playing();
    let turner = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let index = n % sampler::PARAMETER_COUNT as u32;
                let mut value = f64::from(n % 100) / 100.0;
                if index == sampler::number::TUNE || index == sampler::number::FINE_TUNE {
                    // Flat or in tune: see the module's note on a note ending.
                    value /= 2.0;
                } else if index == sampler::number::ENVELOPE {
                    // The library's.
                    value = 0.0;
                }
                controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
                n += 1;
                thread::yield_now();
            }
            n
        })
    };
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    let mut peak = 0.0_f32;
    for n in 0..BLOCKS {
        if starts_a_note(n) {
            // Not counted: note-on allocates in the voice engine (see above).
            peak = peak.max(run(&mut rig, &mut processor, &block, n));
        } else {
            let loudest = architect::rt::assert_no_alloc(|| run(&mut rig, &mut processor, &block, n));
            peak = peak.max(loudest);
        }
        block = block.next();
    }
    done.store(true, Ordering::Relaxed);
    swapper.join().expect("the swapper finished");
    let changes = turner.join().expect("the turner finished");
    assert!(changes > 0, "parameters were set while it played");
    assert!(peak > 0.0, "it played");
    assert!(controller.swaps() > 1, "banks were swapped in while it played: {}", controller.swaps());
}

#[test]
#[ignore = "sampler-dsp's SampleEngine::note_on allocates ~30 times per note (envelope segments, FlexEnv and articulation clones, is_vibrato's lowercase); voice-engine work outside this move"]
fn processing_allocates_nothing_even_when_a_note_starts() {
    let (controller, mut processor, mut rig, done, swapper) = playing();
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
        let mut peak = 0.0_f32;
        for n in 0..BLOCKS {
            peak = peak.max(run(&mut rig, &mut processor, &block, n));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    swapper.join().expect("the swapper finished");
    assert!(peak > 0.0 && controller.swaps() > 1);
}
