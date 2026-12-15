//! A sandboxed plug-in's sidechain: the graph's `key` crosses the region
//! to the child's processor apart from its sound.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use audio::Audio;
use plugin_host::{AudioPort, Ports};
use plugin_sandbox::{
    Latencies, SandboxedProcessor, Watch,
    region::{Region, Shape},
    serve::{Served, serve},
};
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate};

const FRAMES: u32 = 64;

fn keyed_ports() -> &'static [Port] {
    let port = |main| AudioPort {
        name: "port".into(),
        channels: 2,
        main,
    };
    plugin_audio::ports_for(&Ports {
        audio_in: vec![port(true), port(false)],
        audio_out: vec![port(true)],
        ..Ports::default()
    })
}

/// Its sound plus 10 times its key.
struct Keyed;

impl Processor for Keyed {
    fn name(&self) -> &'static str {
        "keyed"
    }

    fn ports(&self) -> &[Port] {
        keyed_ports()
    }

    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (sound, key) = (inputs.get::<Audio>(0).expect("sound in"), inputs.get::<Audio>(1).expect("key in"));
        let out = outputs.get_mut::<Audio>(0).expect("sound out");
        for (channel, buffer) in out.channels_mut().enumerate() {
            for ((sample, from), key) in buffer.iter_mut().zip(sound.channel(channel)).zip(key.channel(channel)) {
                *sample = from + 10.0 * key;
            }
        }
    }
}

#[test]
fn the_key_crosses_to_the_child_apart_from_the_sound() {
    let path = std::env::temp_dir().join(format!("plugin-sandbox-key-{}", std::process::id()));
    let region = Region::create(
        &path,
        Shape {
            channels: 2,
            max_frames: FRAMES,
        },
    )
    .unwrap();
    let opened = Region::open(region.path()).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let child = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut served = Served::new(Box::new(Keyed), &opened);
            serve(&opened, &mut served, &stop);
        })
    };
    let watch = Arc::new(Watch::default());
    let mut processor = SandboxedProcessor::new(region, keyed_ports(), Latencies { now: 0, most: 0 }, Duration::from_secs(5), watch);
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    let mut left = |n: u64, key: f32| {
        rig.clear_inputs(FRAMES);
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(0.5);
        rig.input::<Audio>(1).unwrap().channel_mut(0).fill(key);
        rig.run(
            &mut processor,
            &Block::new(n * u64::from(FRAMES), FRAMES, SampleRate::constant(48_000)),
        );
        rig.output::<Audio>(0).unwrap().channel(0)[0]
    };
    assert_eq!(left(0, 0.25), 3.0, "0.5 of sound, and 10 times 0.25 of key");
    assert_eq!(left(1, 0.0), 0.5);
    stop.store(true, Ordering::Release);
    child.join().unwrap();
}
