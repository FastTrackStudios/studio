//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread changes the chain's parameters and installs new
//! chains through its controller.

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
use signal_dsp::block::ParamChange;
use signal_dsp::engine::Command;
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::NoHost;
use signal_dsp::{BlockFactory, BuiltinFactory, Graph, rigs};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const SR: u32 = 48_000;
const FRAMES: u32 = 256;

fn chain() -> Graph {
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let options = BuildOptions {
        sample_rate: SR as f32,
        max_block: FRAMES as usize,
        port: None,
        factories: &factories,
        host: &NoHost,
    };
    graph::build(&rigs::dsp_chain(), &options).0
}

#[test]
fn processing_allocates_nothing_while_the_chain_is_changed() {
    let (mut controller, mut processor) = signal_engine::new(FRAMES);
    processor.install(chain());
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    // Built here, on the control side, before anything is counted.
    let chains: Vec<Graph> = (0..4).map(|_| chain()).collect();
    let done = Arc::new(AtomicBool::new(false));
    let changer = {
        let done = done.clone();
        thread::spawn(move || {
            let (mut sent, mut chains) = (0_u32, chains.into_iter());
            // A few thousand changes: each one redesigns a block on the
            // real-time side, so an unbounded stream only slows the test.
            while !done.load(Ordering::Relaxed) && sent < 2_000 {
                let value = (sent % 12) as f32 - 6.0;
                let change = Command::Param {
                    lane: 0,
                    block: 0,
                    param: 2,
                    change: ParamChange::Set(value),
                };
                if controller.send(change).is_ok() {
                    sent += 1;
                }
                if sent % 400 == 200
                    && let Some(graph) = chains.next()
                {
                    let _ = controller.install(graph);
                }
                controller.collect();
                thread::yield_now();
            }
            controller.collect();
            sent
        })
    };
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
        let mut peak = 0.0_f32;
        for n in 0..4_000_u32 {
            rig.clear_inputs(FRAMES);
            if let Some(audio) = rig.input::<Audio>(0) {
                for (i, s) in audio.channel_mut(0).iter_mut().enumerate() {
                    *s = 0.5 * ((n * FRAMES + i as u32) as f32 * 0.0576).sin();
                }
            }
            if n % 3 == 0
                && let Some(midi) = rig.input::<Midi>(1)
            {
                midi.push(MidiEvent {
                    offset: 40,
                    bytes: [0xB0, 1, (n % 128) as u8],
                });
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
    let sent = changer.join().expect("the changer finished");
    assert!(peak > 0.0 && sent > 0, "it played while {sent} changes were sent");
}
