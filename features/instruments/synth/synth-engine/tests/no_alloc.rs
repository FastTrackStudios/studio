//! `process` never allocates or frees, counted on the thread that runs it,
//! while notes, the wheel and pitch bend arrive and another thread swaps in
//! new generators.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Rig};
use synth_dsp::NativeOscillator;
use synth_engine::Synth;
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
                        input.push(MidiEvent { offset: 90, bytes: [0xB0, 1, (n % 128) as u8] });
                        input.push(MidiEvent { offset: 91, bytes: [0xE0, 0, (n % 128) as u8] });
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
    assert!(peak > 0.0, "it played");
    assert!(controller.swaps() > 1, "generators were swapped in while it played: {}", controller.swaps());
}
