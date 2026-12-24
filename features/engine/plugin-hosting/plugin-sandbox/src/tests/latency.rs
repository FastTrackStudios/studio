//! The latency the engine's graph compensates a sandboxed plug-in for:
//! told to the child's processor before its next block, and the delay of
//! every block passed dry (late or dead), so a dry block lines up with the
//! paths compensated around the slot.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use crate::{
    Latencies, SandboxedProcessor, Watch,
    region::{Region, Shape},
    serve::{Served, serve},
};
use audio::Audio;
use plugin_host::{AudioPort, Ports};
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate};

const FRAMES: u32 = 64;

fn ports() -> &'static [Port] {
    let main = AudioPort {
        name: "main".into(),
        channels: 2,
        main: true,
    };
    plugin_audio::ports_for(&Ports {
        audio_in: vec![main.clone()],
        audio_out: vec![main],
        ..Ports::default()
    })
}

/// Remembers what it was granted; passes its sound through.
struct Granted(Arc<AtomicU32>);

impl Processor for Granted {
    fn name(&self) -> &'static str {
        "granted"
    }

    fn ports(&self) -> &[Port] {
        ports()
    }

    fn compensate(&mut self, frames: u32) {
        self.0.store(frames, Ordering::Release);
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for (channel, buffer) in out.channels_mut().enumerate() {
            buffer[..block.frames as usize].copy_from_slice(&input.channel(channel)[..block.frames as usize]);
        }
    }
}

fn region(name: &str) -> Region {
    let path = std::env::temp_dir().join(format!("plugin-sandbox-latency-{}-{name}", std::process::id()));
    Region::create(
        &path,
        Shape {
            channels: 2,
            max_frames: FRAMES,
        },
    )
    .unwrap()
}

fn rig(sound: &SandboxedProcessor) -> Rig {
    Rig::new(
        sound,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    )
}

/// A block whose input counts up from `first`; its left channel out.
fn block(rig: &mut Rig, sound: &mut SandboxedProcessor, n: u64, first: f32) -> Vec<f32> {
    rig.clear_inputs(FRAMES);
    let input = rig.input::<Audio>(0).unwrap();
    for (frame, sample) in input.channel_mut(0).iter_mut().enumerate() {
        *sample = first + frame as f32;
    }
    rig.run(sound, &Block::new(n * u64::from(FRAMES), FRAMES, SampleRate::constant(48_000)));
    rig.output::<Audio>(0).unwrap().channel(0).to_vec()
}

#[test]
fn what_the_graph_grants_reaches_the_childs_processor_before_its_next_block() {
    let region = region("granted");
    let opened = Region::open(region.path()).unwrap();
    let (granted, stop) = (Arc::new(AtomicU32::new(u32::MAX)), Arc::new(AtomicBool::new(false)));
    let child = {
        let (granted, stop) = (Arc::clone(&granted), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut served = Served::new(Box::new(Granted(granted)), &opened);
            serve(&opened, &mut served, &stop);
        })
    };
    let latencies = Latencies { now: 0, most: 256 };
    let mut sound = SandboxedProcessor::new(region, ports(), latencies, Duration::from_secs(2), Arc::new(Watch::default()));
    let mut rig = rig(&sound);
    block(&mut rig, &mut sound, 0, 0.0);
    assert_eq!(granted.load(Ordering::Acquire), u32::MAX, "nothing granted yet");
    sound.compensate(48);
    block(&mut rig, &mut sound, 1, 0.0);
    assert_eq!(granted.load(Ordering::Acquire), 48, "told before the block ran");
    stop.store(true, Ordering::Release);
    child.join().unwrap();
}

#[test]
fn a_dry_block_is_as_late_as_the_graph_compensates_the_slot() {
    let watch = Arc::new(Watch::default());
    watch.die();
    let latencies = Latencies { now: 10, most: 256 };
    let mut sound = SandboxedProcessor::new(region("dry"), ports(), latencies, Duration::from_secs(60), Arc::clone(&watch));
    let mut rig = rig(&sound);
    // Its own latency until the graph says: 10 frames late.
    let first = block(&mut rig, &mut sound, 0, 1.0);
    assert!(first[..10].iter().all(|sample| *sample == 0.0), "{:?}", &first[..12]);
    assert_eq!(first[10], 1.0);
    let second = block(&mut rig, &mut sound, 1, 65.0);
    assert_eq!(second[0], 55.0, "the last block's frames carry on into this one");
    // The graph grants 30: dry is 30 late from the next block.
    sound.compensate(30);
    let third = block(&mut rig, &mut sound, 2, 129.0);
    assert_eq!(third[0], 129.0 - 30.0);
    assert_eq!(third[63], 192.0 - 30.0);
}
