//! `process` never allocates or frees, counted on the thread that runs it,
//! while one thread swaps in rigs (made before it starts) and another
//! sets the trims; and no parameter, set to any value, allocates on the
//! audio thread in the blocks after.

mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use amp_sim_engine::AmpSim;
use audio::Audio;
use parameters::Normalized;
use processor::{Format, Rig};
use support::{RATE, input, models};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

fn fill(rig: &mut Rig, n: usize) {
    rig.clear_inputs(FRAMES);
    if let Some(sound) = rig.input::<Audio>(0) {
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
    }
}

#[test]
fn processing_allocates_nothing_while_rigs_are_swapped_in_and_trims_set() {
    let (controller, mut amp) = AmpSim::new(SampleRate::constant(RATE), FRAMES);
    controller.play(models(0, true, FRAMES)).expect("room");
    let rigs: Vec<_> = (0..12).map(|k| models(k % 2, k % 3 != 0, FRAMES)).collect();
    let done = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let mut rigs = rigs.into_iter();
            let mut next = rigs.next();
            while !done.load(Ordering::Relaxed) {
                if let Some(rig) = next.take() {
                    match controller.play(rig) {
                        Ok(()) => next = rigs.next(),
                        // Busy: the rig went with the refusal; take the next.
                        Err(_) => next = rigs.next(),
                    }
                }
                controller.collect();
                thread::yield_now();
            }
            controller.collect();
        })
    };
    let turner = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                controller
                    .set_index(n % amp_sim::PARAMETER_COUNT as u32, value)
                    .expect("an amp-sim parameter");
                n += 1;
                thread::yield_now();
            }
            n
        })
    };
    let mut rig = Rig::new(&amp, &FORMAT);
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, SampleRate::constant(RATE));
        let mut peak = 0.0_f32;
        for n in 0..4_000 {
            fill(&mut rig, n);
            rig.run(&mut amp, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |p, s| p.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    swapper.join().expect("the swapper finished");
    let changes = turner.join().expect("the turner finished");
    assert!(changes > 0 && peak > 0.0, "it played while {changes} changes were made");
}

/// Every parameter, set to three values: the audio thread allocates
/// nothing in the blocks after.
#[test]
fn no_parameter_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for index in 0..amp_sim::PARAMETER_COUNT as u32 {
        for value in [0.0, 0.37, 1.0] {
            let (controller, mut amp) = AmpSim::new(SampleRate::constant(RATE), FRAMES);
            controller.play(models(0, true, FRAMES)).expect("room");
            let mut rig = Rig::new(&amp, &FORMAT);
            let mut block = Block::new(0, FRAMES, SampleRate::constant(RATE));
            fill(&mut rig, 0);
            rig.run(&mut amp, &block);
            block = block.next();
            controller.set_index(index, Normalized::new(value)).expect("an amp-sim parameter");
            let ((), calls) = architect::rt::allocator_calls(|| {
                for n in 1..4 {
                    fill(&mut rig, n);
                    rig.run(&mut amp, &block);
                    block = block.next();
                }
            });
            if calls > 0 {
                allocated.push(format!("{:?} = {value}: {calls}", amp_sim::parameters()[index as usize].id));
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
