//! `process` never allocates or frees, counted on the thread that runs it,
//! while one thread swaps in captures (made before it starts) and another
//! sets the trims; and no parameter, set to any value, allocates on the
//! audio thread in the blocks after.

use super::support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::NeuralAmp;
use audio::Audio;
use parameters::Normalized;
use processor::{Format, Rig};
use support::{RATE, capture, input};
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
fn processing_allocates_nothing_while_captures_are_swapped_in_and_trims_set() {
    let (controller, mut nam) = NeuralAmp::new(SampleRate::constant(RATE), FRAMES);
    controller.play(capture(0, FRAMES)).expect("room");
    let captures: Vec<_> = (0..12).map(|k| capture(k % 2, FRAMES)).collect();
    let done = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (done, controller) = (done.clone(), controller.clone());
        thread::spawn(move || {
            let mut captures = captures.into_iter();
            let mut next = captures.next();
            while !done.load(Ordering::Relaxed) {
                if let Some(capture) = next.take() {
                    match controller.play(capture) {
                        Ok(()) => next = captures.next(),
                        // Busy: the capture went with the refusal; take the next.
                        Err(_) => next = captures.next(),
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
                    .set_index(n % nam::PARAMETER_COUNT as u32, value)
                    .expect("a NAM parameter");
                n += 1;
                thread::yield_now();
            }
            n
        })
    };
    let mut rig = Rig::new(&nam, &FORMAT);
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, SampleRate::constant(RATE));
        let mut peak = 0.0_f32;
        for n in 0..4_000 {
            fill(&mut rig, n);
            rig.run(&mut nam, &block);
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
    for index in 0..nam::PARAMETER_COUNT as u32 {
        for value in [0.0, 0.37, 1.0] {
            let (controller, mut nam) = NeuralAmp::new(SampleRate::constant(RATE), FRAMES);
            controller.play(capture(0, FRAMES)).expect("room");
            let mut rig = Rig::new(&nam, &FORMAT);
            let mut block = Block::new(0, FRAMES, SampleRate::constant(RATE));
            fill(&mut rig, 0);
            rig.run(&mut nam, &block);
            block = block.next();
            controller.set_index(index, Normalized::new(value)).expect("a NAM parameter");
            let ((), calls) = architect::rt::allocator_calls(|| {
                for n in 1..4 {
                    fill(&mut rig, n);
                    rig.run(&mut nam, &block);
                    block = block.next();
                }
            });
            if calls > 0 {
                allocated.push(format!("{:?} = {value}: {calls}", nam::parameters()[index as usize].id));
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
