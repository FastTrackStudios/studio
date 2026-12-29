//! `process` never allocates or frees, counted on the thread that runs it,
//! while notes, the wheel and pitch bend arrive and other threads swap in
//! new generators and set its parameters; and no parameter, set to any
//! value, allocates on the audio thread in the blocks after.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::Synth;
use audio::Audio;
use midi::{Midi, MidiEvent};
use parameters::Normalized;
use processor::{Format, Rig};
use synth_dsp::NativeOscillator;
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const SR: u32 = 48_000;
const FRAMES: u32 = 256;

#[test]
fn processing_allocates_nothing_while_generators_are_swapped_in() {
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room");
    let mut rig = Rig::new(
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
            let mut sent = 0;
            while !done.load(Ordering::Relaxed) && sent < 50 {
                if controller.play(Box::new(NativeOscillator::new(SR))).is_ok() {
                    sent += 1;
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
                    .set_index(n % synth::PARAMETER_COUNT as u32, value)
                    .expect("a synth parameter");
                n += 1;
                thread::yield_now();
            }
            n
        })
    };
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
        let mut peak = 0.0_f32;
        for n in 0..4_000_u32 {
            rig.clear_inputs(FRAMES);
            if let Some(input) = rig.input::<Midi>(0) {
                let note = 48 + (n / 8 % 24) as u8;
                match n % 8 {
                    0 => {
                        input.push(MidiEvent::note_on(17, 0, note, 100));
                    }
                    3 => {
                        input.push(MidiEvent {
                            offset: 90,
                            bytes: [0xB0, 1, (n % 128) as u8],
                            turn: None,
                        });
                        input.push(MidiEvent {
                            offset: 91,
                            bytes: [0xE0, 0, (n % 128) as u8],
                            turn: None,
                        });
                    }
                    5 => {
                        input.push(MidiEvent::note_off(200, 0, note));
                    }
                    _ => {}
                }
            }
            rig.run(&mut processor, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    swapper.join().expect("the swapper finished");
    let changes = turner.join().expect("the turner finished");
    assert!(changes > 0, "parameters were set while it played");
    assert!(peak > 0.0, "it played");
    assert!(
        controller.swaps() > 1,
        "generators were swapped in while it played: {}",
        controller.swaps()
    );
}

/// Every parameter, set to three values with notes held: the audio thread
/// allocates nothing in the blocks after.
#[test]
fn no_parameter_allocates_on_the_audio_thread() {
    let format = Format {
        max_frames: FRAMES,
        channels: 2,
        events: 16,
    };
    let mut allocated = Vec::new();
    for index in 0..synth::PARAMETER_COUNT as u32 {
        for value in [0.0, 0.37, 1.0] {
            let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
            controller.play(Box::new(NativeOscillator::new(SR))).expect("room");
            let mut rig = Rig::new(&processor, &format);
            let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
            rig.clear_inputs(FRAMES);
            if let Some(input) = rig.input::<Midi>(0) {
                input.push(MidiEvent::note_on(0, 0, 60, 100));
                input.push(MidiEvent::note_on(5, 0, 64, 100));
            }
            rig.run(&mut processor, &block);
            block = block.next();
            controller.set_index(index, Normalized::new(value)).expect("a synth parameter");
            let ((), calls) = architect::rt::allocator_calls(|| {
                for _ in 0..3 {
                    rig.clear_inputs(FRAMES);
                    rig.run(&mut processor, &block);
                    block = block.next();
                }
            });
            if calls > 0 {
                allocated.push(format!("{:?} = {value}: {calls}", synth::parameters()[index as usize].id));
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
