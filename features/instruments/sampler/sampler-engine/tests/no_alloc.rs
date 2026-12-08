//! `process` never allocates or frees, counted on the thread that runs it,
//! while notes start, sound and end, another thread swaps in new banks and
//! a third sets its parameters: every one of them across its range, the
//! tuning sharp and flat and the sampler's own envelope set, which used to
//! leave a voice holding heap it freed on the audio thread when it ended.
//! (`tests/real_time.rs` storms it with chords and proves the sound is
//! unchanged.)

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
fn starting_sounding_ending_swapping_banks_and_setting_parameters_allocate_nothing() {
    let (controller, mut processor, mut rig, done, swapper) = playing();
    let turner = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let index = n % sampler::PARAMETER_COUNT as u32;
                // Across the range: tune and fine tune flat below 0.5 and
                // sharp above, the envelope the library's or set in turn,
                // attack and release from none to their longest.
                let value = if index == sampler::number::ENVELOPE {
                    f64::from(n / 7 % 2)
                } else {
                    f64::from(n % 100) / 100.0
                };
                controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
                controller.collect();
                n += 1;
                thread::yield_now();
            }
            n
        })
    };
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    let mut peak = 0.0_f32;
    for n in 0..BLOCKS {
        let loudest = architect::rt::assert_no_alloc(|| run(&mut rig, &mut processor, &block, n));
        peak = peak.max(loudest);
        block = block.next();
    }
    done.store(true, Ordering::Relaxed);
    swapper.join().expect("the swapper finished");
    let changes = turner.join().expect("the turner finished");
    assert!(changes > 0, "parameters were set while it played");
    assert!(peak > 0.0, "it played");
    assert!(
        controller.swaps() > 1,
        "banks were swapped in while it played: {}",
        controller.swaps()
    );
}

/// The whole run counted at once, sharp and with the sampler's attack set
/// from the first note.
#[test]
fn processing_allocates_nothing_from_the_first_note_to_the_last() {
    let (controller, mut processor, mut rig, done, swapper) = playing();
    for (index, value) in [
        (sampler::number::TUNE, 0.6),
        (sampler::number::ENVELOPE, 1.0),
        (sampler::number::ATTACK, 0.05),
    ] {
        controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
    }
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
