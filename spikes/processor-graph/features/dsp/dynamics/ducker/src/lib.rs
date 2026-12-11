//! A ducker: turns its input down while its sidechain is loud, the way a
//! kick ducks a bass. A toy compressor with no attack or release, so a test
//! can say on which frame it ducked. The sidechain is a port like any other,
//! so the graph compensates it like any other input.

use audio::Audio;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

pub struct Ducker {
    /// A sidechain sample louder than this ducks the same frame.
    pub threshold: f32,
    /// The factor a ducked frame is scaled by.
    pub depth: f32,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::input::<Audio>("sidechain"), Port::output::<Audio>("out")];

impl Processor for Ducker {
    fn name(&self) -> &'static str {
        "ducker"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(sidechain), Some(output)) = (inputs.get::<Audio>(0), inputs.get::<Audio>(1), outputs.get_mut::<Audio>(0)) else { return };
        for ((input, key), output) in input.iter_channels().zip(sidechain.iter_channels()).zip(output.channels_mut()) {
            for ((input, key), output) in input.iter().zip(key).zip(output.iter_mut()).take(block.frames as usize) {
                *output = if key.abs() > self.threshold { input * self.depth } else { *input };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use processor::{Format, Rig, conformance};
    use time::SampleRate;

    use super::*;

    const FORMAT: Format = Format { max_frames: 8, channels: 1, events: 0 };

    #[test]
    fn it_passes_the_conformance_checks() {
        assert_eq!(conformance(&mut Ducker { threshold: 0.5, depth: 0.25 }, &FORMAT), Ok(()));
    }

    #[test]
    fn a_loud_sidechain_ducks_exactly_the_frames_it_is_loud_on() {
        let mut ducker = Ducker { threshold: 0.5, depth: 0.25 };
        let mut rig = Rig::new(&ducker, &FORMAT);
        rig.input::<Audio>(0).unwrap().channel_mut(0)[..4].copy_from_slice(&[1.0; 4]);
        rig.input::<Audio>(1).unwrap().channel_mut(0)[..4].copy_from_slice(&[0.0, 0.9, -0.9, 0.4]);
        rig.run(&mut ducker, &Block::new(0, 4, SampleRate(48_000)));
        assert_eq!(&rig.output::<Audio>(0).unwrap().channel(0)[..4], [1.0, 0.25, 0.25, 1.0], "latency 0, as declared");
    }
}
