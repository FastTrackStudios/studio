//! Made-up blocks for the rig to run, as an assembly's registry would make
//! them: `gain` (its `gain` value, linear), `mute` (silence) and `meter`
//! (takes no sound). Anything else isn't made.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

use audio::Audio;
use processor::{Inputs, Outputs, Port, Processor};
use signal_engine::patches::{MadeBlock, MakeBlock, Making};
use time::{Block, SampleRate};

struct Gain {
    gain: Arc<AtomicU32>,
}

const SOUND: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const NO_SOUND: &[Port] = &[];

impl Processor for Gain {
    fn name(&self) -> &'static str {
        "gain"
    }
    fn ports(&self) -> &[Port] {
        if self.gain.load(Relaxed) == u32::MAX { NO_SOUND } else { SOUND }
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let gain = f32::from_bits(self.gain.load(Relaxed));
        let frames = block.frames as usize;
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for n in 0..output.channels() {
            let from = input.channel(n.min(input.channels() - 1));
            for (to, from) in output.channel_mut(n)[..frames].iter_mut().zip(&from[..frames]) {
                *to = from * gain;
            }
        }
    }
}

/// The made-up registry.
pub fn make() -> MakeBlock {
    Arc::new(|block: &signal::Block, _making: Making| {
        let start = match block.kind.processor().to_string().trim_start_matches("fts:") {
            "gain" => 1.0f32.to_bits(),
            "mute" => 0.0f32.to_bits(),
            "meter" => u32::MAX,
            other => return Err(format!("no block {other}")),
        };
        let gain = Arc::new(AtomicU32::new(start));
        let set = gain.clone();
        Ok(MadeBlock {
            processor: Box::new(Gain { gain }),
            parameters: Box::new(move |values| {
                if let Some(value) = values.get("gain") {
                    set.store((*value as f32).to_bits(), Relaxed);
                }
            }),
            collect: Box::new(|| {}),
        })
    })
}

pub fn making() -> Making {
    Making {
        rate: SampleRate::constant(48_000),
        max_frames: 128,
    }
}

/// A patch of these blocks, in order: `(id, kind)`.
pub fn chain(blocks: &[(&str, &str)]) -> signal::Chain {
    signal::Chain::serial("patch", blocks.iter().map(|(id, kind)| signal::Block::signal(*id, *kind)).collect())
}
