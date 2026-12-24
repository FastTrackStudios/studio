//! A sandboxed plug-in's sound keeps the processor contract's promises,
//! served by a child thread that passes its sound through.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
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
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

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

/// The child's plug-in: its sound in, out.
struct Through;

impl Processor for Through {
    fn name(&self) -> &'static str {
        "through"
    }

    fn ports(&self) -> &[Port] {
        ports()
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames as usize;
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for (channel, buffer) in out.channels_mut().enumerate() {
            buffer[..frames].copy_from_slice(&input.channel(channel)[..frames]);
        }
    }
}

/// A sandboxed processor and a child thread serving it for the rest of
/// the test process.
fn sandboxed() -> SandboxedProcessor {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("plugin-sandbox-conformance-{}-{made}", std::process::id()));
    let shape = Shape {
        channels: processor_conformance::FORMAT.channels,
        max_frames: processor_conformance::FORMAT.max_frames,
    };
    let region = Region::create(&path, shape).unwrap();
    let opened = Region::open(&path).unwrap();
    std::thread::spawn(move || {
        let mut served = Served::new(Box::new(Through), &opened);
        serve(&opened, &mut served, &AtomicBool::new(false));
    });
    SandboxedProcessor::new(
        region,
        ports(),
        Latencies { now: 0, most: 0 },
        Duration::from_secs(1),
        Arc::new(Watch::default()),
    )
}

processor_conformance::suite!(sandboxed);
