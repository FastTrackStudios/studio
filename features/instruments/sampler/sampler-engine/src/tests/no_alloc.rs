//! `process` never allocates or frees, counted on the thread that runs it,
//! while notes start, sound and end, new banks are swapped in and its
//! parameters are set: every one of them across its range, the tuning sharp
//! and flat and the sampler's own envelope set, which used to leave a voice
//! holding heap it freed on the audio thread when it ended. The control
//! side's steps and the blocks take turns on the test's own thread, as many
//! between two blocks as a seed says (`SEED=<n>`, `ITERATIONS=<n>`), so a
//! run never depends on how another thread was scheduled.
//! (`tests/real_time.rs` storms it with chords and proves the sound is
//! unchanged.)

use super::support;

use crate::{Sampler, SamplerController, SamplerProcessor};
use audio::Audio;
use deterministic::Rng;
use midi::{Midi, MidiEvent};
use parameters::Normalized;
use processor::{Format, Rig};
use sampler_bank::SamplerBank;
use support::{Fixture, SR};
use time::{Block, SampleRate};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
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

/// A sampler playing the fixture, a rig for it, and the banks the control
/// side swaps in while it plays, all loaded before anything is counted.
fn playing() -> (SamplerController, SamplerProcessor, Rig, Vec<SamplerBank>) {
    let fixture = Fixture::new();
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
    (controller, processor, rig, banks)
}

/// The control side's turn before a block: maybe swap in the next bank,
/// then collect what the audio thread gave back. The seed says whether.
fn swap_turn(controller: &SamplerController, banks: &mut Vec<SamplerBank>, rng: &mut Rng) {
    if rng.chance(0.05)
        && let Some(bank) = banks.pop()
    {
        // Busy: the audio thread hasn't taken the last one yet; this bank
        // is dropped here, on the control side, and the next turn tries another.
        let _ = controller.play(bank);
    }
    if rng.chance(0.5) {
        controller.collect();
    }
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

deterministic::test! {
    iterations = 8;
    fn starting_sounding_ending_swapping_banks_and_setting_parameters_allocate_nothing(seed) {
        let (controller, mut processor, mut rig, mut banks) = playing();
        let mut rng = seed.rng();
        let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
        let (mut peak, mut changes) = (0.0_f32, 0_u32);
        for n in 0..BLOCKS {
            swap_turn(&controller, &mut banks, &mut rng);
            // Up to three parameters set before this block, across the
            // range: tune and fine tune flat below 0.5 and sharp above, the
            // envelope the library's or set in turn, attack and release
            // from none to their longest.
            for _ in 0..rng.index(4) {
                let index = changes % sampler::PARAMETER_COUNT as u32;
                let value = if index == sampler::number::ENVELOPE {
                    f64::from(changes / 7 % 2)
                } else {
                    f64::from(changes % 100) / 100.0
                };
                controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
                changes += 1;
            }
            let loudest = architect::rt::assert_no_alloc(|| run(&mut rig, &mut processor, &block, n));
            peak = peak.max(loudest);
            block = block.next();
        }
        controller.collect();
        assert!(changes > 0, "parameters were set while it played");
        assert!(peak > 0.0, "it played");
        assert!(controller.swaps() > 1, "banks were swapped in while it played: {}", controller.swaps());
    }
}

deterministic::test! {
    iterations = 8;
    /// The whole run counted at once, sharp and with the sampler's attack
    /// set from the first note. The swaps' turns come before the count, so
    /// the banks are taken up while it runs.
    fn processing_allocates_nothing_from_the_first_note_to_the_last(seed) {
        let (controller, mut processor, mut rig, mut banks) = playing();
        for (index, value) in [(sampler::number::TUNE, 0.6), (sampler::number::ENVELOPE, 1.0), (sampler::number::ATTACK, 0.05)] {
            controller.set_index(index, Normalized::new(value)).expect("a sampler parameter");
        }
        let mut rng = seed.rng();
        // A new bank waiting as the count starts: the run takes it up. The
        // seed says whether what came back so far is collected first.
        let _ = controller.play(banks.pop().expect("a bank")); // busy: the run plays the one before
        swap_turn(&controller, &mut Vec::new(), &mut rng);
        let peak = architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
            let mut peak = 0.0_f32;
            for n in 0..BLOCKS {
                peak = peak.max(run(&mut rig, &mut processor, &block, n));
                block = block.next();
            }
            peak
        });
        controller.collect();
        assert!(peak > 0.0 && controller.swaps() > 1, "it played ({peak}) and took a new bank ({} swaps)", controller.swaps());
    }
}
