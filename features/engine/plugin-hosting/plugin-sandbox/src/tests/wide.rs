//! A sandboxed plug-in whose main runs wider than a pair (a quad on a
//! 4-channel track, as REAPER runs one): its channels past the first pair
//! cross the region on their main pairs (`main2`), each way, and so does
//! what passes dry while the child is late.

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
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate};

use crate::{
    Latencies, SandboxedProcessor, Watch,
    region::{Region, Shape},
    serve::{Served, serve},
};

const FRAMES: u32 = 64;

/// A plug-in with a main of four in and four out.
fn quad() -> Ports {
    let port = |channels| AudioPort {
        name: "main".into(),
        channels,
        main: true,
    };
    Ports {
        audio_in: vec![port(4)],
        audio_out: vec![port(4)],
        ..Ports::default()
    }
}

fn quad_ports() -> Vec<Port> {
    plugin_audio::with_main_pairs(plugin_audio::ports_for(&quad()), &quad())
}

/// Each channel of its main out is its channel in, times its number (1 to 4).
struct Quad(Vec<Port>);

impl Processor for Quad {
    fn name(&self) -> &'static str {
        "quad"
    }

    fn ports(&self) -> &[Port] {
        &self.0
    }

    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        // Its main: `in` and `main2` in (inputs 0 and 2, the timeline
        // between), `out` and `main2` out (outputs 0 and 1).
        for (pair, (from, to)) in [(0, 0), (2, 1)].into_iter().enumerate() {
            let input = inputs.get::<Audio>(from).expect("its main pair in");
            let samples: Vec<Vec<f32>> = (0..2).map(|side| input.channel(side).to_vec()).collect();
            let out = outputs.get_mut::<Audio>(to).expect("its main pair out");
            for (side, from) in samples.iter().enumerate() {
                let factor = (2 * pair + side + 1) as f32;
                for (sample, from) in out.channel_mut(side).iter_mut().zip(from) {
                    *sample = from * factor;
                }
            }
        }
    }
}

#[test]
fn a_main_wider_than_a_pair_crosses_the_region_on_its_main_pairs() {
    let ports = quad_ports();
    let names: Vec<&str> = ports.iter().map(|port| port.name).collect();
    assert_eq!(names, ["in", "timeline", "out", "main2", "main2"]);
    let path = std::env::temp_dir().join(format!("plugin-sandbox-wide-{}", std::process::id()));
    let region = Region::create(
        &path,
        Shape {
            channels: 4,
            max_frames: FRAMES,
        },
    )
    .unwrap();
    let opened = Region::open(region.path()).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let child = {
        let (stop, ports) = (Arc::clone(&stop), ports.clone());
        thread::spawn(move || {
            let mut served = Served::new(Box::new(Quad(ports)), &opened);
            serve(&opened, &mut served, &stop);
        })
    };
    let watch = Arc::new(Watch::default());
    let mut processor = SandboxedProcessor::new(
        region,
        ports,
        Latencies { now: 0, most: 0 },
        Duration::from_secs(5),
        Arc::clone(&watch),
    );
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    // Channels 1 to 4 in at 0.1, 0.2, 0.3 and 0.4: the four channels out.
    let mut run = |n: u64| {
        rig.clear_inputs(FRAMES);
        for (port, first) in [(0, 0.1), (2, 0.3)] {
            let input = rig.input::<Audio>(port).unwrap();
            input.channel_mut(0).fill(first);
            input.channel_mut(1).fill(first + 0.1);
        }
        rig.run(
            &mut processor,
            &Block::new(n * u64::from(FRAMES), FRAMES, SampleRate::constant(48_000)),
        );
        let side = |port: usize, side: usize| rig.output::<Audio>(port).unwrap().channel(side)[FRAMES as usize - 1];
        [side(0, 0), side(0, 1), side(1, 0), side(1, 1)]
    };
    let heard = run(0);
    let want = [0.1, 0.4, 0.9, 1.6];
    for (channel, (heard, want)) in heard.iter().zip(want).enumerate() {
        assert!((heard - want).abs() < 1e-6, "channel {}: {heard}, not {want}", channel + 1);
    }
    // The child gone: all four pass dry, channels 3 and 4 too.
    stop.store(true, Ordering::Release);
    child.join().unwrap();
    watch.die();
    let dry = run(1);
    for (channel, (heard, want)) in dry.iter().zip([0.1, 0.2, 0.3, 0.4]).enumerate() {
        assert!((heard - want).abs() < 1e-6, "dry, channel {}: {heard}, not {want}", channel + 1);
    }
}
