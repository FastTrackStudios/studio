//! A track's volume, pan, mute and solo, applied: the smallest honest mixer
//! for step 2. One per track, between the track's players and the master
//! outlet. The control side works out the track's [`Mix`] with
//! [`mixer::Mixer::mix`] (the contract's one rule, which also knows about
//! solo on other tracks) and publishes it; the processor multiplies each
//! side by it. The real mixer (sends, buses, folder summing, metering,
//! smoothing) is `mixer`, step 4; until then a change of level is a step,
//! not a ramp.

use audio::Audio;
use mixer::Mix;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// One track's fader.
#[architect::processor(name = "track fader")]
pub struct TrackFader {
    /// Each side's gain, from the track's volume, pan, mute and solo.
    #[value]
    mix: Mix,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for TrackFaderProcessor {
    fn name(&self) -> &'static str {
        "track fader"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let mix = *self.mix.read();
        let frames = block.frames as usize;
        for (n, (out, input)) in out.channels_mut().zip(input.iter_channels()).enumerate() {
            let gain = if n == 1 { mix.right } else { mix.left };
            for (out, input) in out.iter_mut().zip(input).take(frames) {
                *out = input * gain;
            }
        }
    }
}

impl TrackFaderController {
    /// Use `mix` from the next block on. Never waits.
    pub fn follow(&self, mix: Mix) {
        self.set_mix(mix);
    }
}

#[cfg(test)]
mod tests;
