//! A strip's meter in the graph: a node with one input, fed what a track's
//! fader (or the master's) puts out, as old Studio metered (`render/node.rs`
//! meters the post-fader signal). Each block it measures each side's peak
//! and RMS, keeps the decaying hold (`mixer::HOLD_DECAY` a block, as the
//! old `TrackMeter::write`), and counts the blocks that went over full
//! scale. They cross to readers as [`#[measure]`](architect)s: the latest,
//! read at the reader's pace, never a queue that can fill.
//! [`StripMeterController::levels`] gives them as the `mixer` contract's
//! [`Levels`]. Real-time safe: no allocation, no lock, no wait.

use architect::rt::Measurable;
use audio::Audio;
use mixer::{HOLD_DECAY, Levels};
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// Two `f32`s, left and right, in one measurement (so a side's pair is
/// never torn).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pair(pub f32, pub f32);

impl Measurable for Pair {
    fn to_bits(self) -> u64 {
        u64::from(self.0.to_bits()) | (u64::from(self.1.to_bits()) << 32)
    }
    fn from_bits(bits: u64) -> Pair {
        Pair(f32::from_bits(bits as u32), f32::from_bits((bits >> 32) as u32))
    }
}

/// A strip's meter.
#[architect::processor(name = "strip meter")]
pub struct StripMeter {
    /// The last block's peak, each side.
    #[measure]
    peak: Pair,
    /// The decaying hold, each side.
    #[measure]
    hold: Pair,
    /// The last block's RMS, each side.
    #[measure]
    rms: Pair,
    /// Blocks that went over full scale on either side, so far.
    #[measure]
    clips: u64,
    /// The hold as the processor keeps it, and its count.
    holding: Pair,
    clipped: u64,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in")];

impl StripMeter {
    /// A meter at rest.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new() -> (StripMeterController, StripMeterProcessor) {
        StripMeter::pair(Pair::default(), 0)
    }
}

impl StripMeterController {
    /// The strip's levels now, as the `mixer` contract has them. Never waits.
    #[must_use]
    pub fn levels(&self) -> Levels {
        let (peak, hold, rms) = (self.peak(), self.hold(), self.rms());
        Levels {
            peak_left: peak.0,
            peak_right: peak.1,
            hold_left: hold.0,
            hold_right: hold.1,
            rms_left: rms.0,
            rms_right: rms.1,
            clips: self.clips(),
        }
    }
}

/// Each side's peak and RMS over `frames` of `input` (a mono input is both
/// sides).
#[must_use]
pub fn measure(input: &audio::AudioBuffer, frames: usize) -> (Pair, Pair) {
    let side = |channel: usize| {
        let samples = &input.channel(channel.min(input.channels().saturating_sub(1)))[..frames.min(input.frames())];
        let peak = samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        let squares: f64 = samples.iter().map(|sample| f64::from(*sample) * f64::from(*sample)).sum();
        let rms = if samples.is_empty() {
            0.0
        } else {
            (squares / samples.len() as f64).sqrt() as f32
        };
        (peak, rms)
    };
    if input.channels() == 0 {
        return (Pair::default(), Pair::default());
    }
    let ((peak_left, rms_left), (peak_right, rms_right)) = (side(0), side(1));
    (Pair(peak_left, peak_right), Pair(rms_left, rms_right))
}

impl Processor for StripMeterProcessor {
    fn name(&self) -> &'static str {
        "strip meter"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _outputs: &mut Outputs<'_>) {
        let (peak, rms) = inputs
            .get::<Audio>(0)
            .map_or((Pair::default(), Pair::default()), |input| measure(input, block.frames as usize));
        self.holding = Pair((self.holding.0 * HOLD_DECAY).max(peak.0), (self.holding.1 * HOLD_DECAY).max(peak.1));
        if peak.0 > 1.0 || peak.1 > 1.0 {
            self.clipped += 1;
        }
        self.peak.set(peak);
        self.hold.set(self.holding);
        self.rms.set(rms);
        self.clips.set(self.clipped);
    }
}
