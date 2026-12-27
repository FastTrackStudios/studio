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
use dsp_core::audio::loudness::LoudnessMeter;
use mixer::{HOLD_DECAY, Levels, Loudness};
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

/// Asks a meter to measure from nothing.
#[derive(Clone, Copy, Debug)]
struct Afresh;

/// A strip's meter.
#[architect::processor(name = "strip meter")]
pub struct StripMeter {
    /// Asks to measure loudness afresh, taken at a block's start.
    #[command(capacity = 4)]
    afresh: Afresh,
    /// What's heard isn't the mix (a reference in its place): measured on
    /// a loudness meter of its own, the mix's left where it was.
    #[value]
    aside: bool,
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
    /// The last block's correlation of its sides (and nothing).
    #[measure]
    correlation: Pair,
    /// Momentary and short-term loudness, LUFS.
    #[measure]
    loud: Pair,
    /// Integrated loudness, LUFS, and the true peak, dBTP.
    #[measure]
    gated: Pair,
    /// 1 when it measures loudness.
    #[measure]
    metered: u64,
    /// The hold as the processor keeps it, and its count.
    holding: Pair,
    clipped: u64,
    /// Its loudness meters, when it has them: the mix's, and what's heard
    /// in its place's. Made with it, off the audio thread; fed each block
    /// without allocating (`LoudnessMeter::live`).
    loudness: Option<Box<[LoudnessMeter; 2]>>,
    /// Whether the last block was measured aside.
    was_aside: bool,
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
        StripMeter::pair(false, Pair::default(), 0, None, false)
    }

    /// A meter at rest that measures loudness too (LUFS and true peak) at
    /// `rate` Hz: what the master's meter is, and a track's where asked.
    /// The loudness meter is made here, not on the audio thread.
    #[must_use]
    pub fn with_loudness(rate: f64) -> (StripMeterController, StripMeterProcessor) {
        // Zeroed allocations can still share kernel zero pages. Write
        // the three-second history of both the mix and reference here,
        // before the first block or a switch to the reference touches it.
        let meters = std::array::from_fn(|_| {
            let mut meter = LoudnessMeter::live(rate);
            meter.reset();
            meter
        });
        StripMeter::pair(false, Pair::default(), 0, Some(Box::new(meters)), false)
    }
}

impl StripMeterController {
    /// Measure the loudness, the true peak and the clips afresh from the
    /// next block on. Never waits.
    pub fn measure_afresh(&self) {
        // A full queue already holds one that hasn't been taken: it does.
        let _ = self.send_afresh(Afresh);
    }

    /// What's heard from the next block on is something else in the mix's
    /// place (`true`, its loudness measured from nothing), or the mix again,
    /// its loudness going on from where it was. Never waits.
    pub fn measure_aside(&self, aside: bool) {
        self.set_aside(aside);
    }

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
            correlation: self.correlation().0,
            loudness: (self.metered() == 1).then(|| {
                let (loud, gated) = (self.loud(), self.gated());
                Loudness {
                    momentary: loud.0,
                    short_term: loud.1,
                    integrated: gated.0,
                    true_peak: gated.1,
                }
            }),
        }
    }
}

/// How alike the two sides of `frames` of `input` are: the normalised
/// cross-correlation at no lag, 1 the same, −1 one the other turned over,
/// 0 unrelated or silent. A mono input is 1 when it sounds.
#[must_use]
pub fn correlation(input: &audio::AudioBuffer, frames: usize) -> f32 {
    if input.channels() == 0 {
        return 0.0;
    }
    let left = &input.channel(0)[..frames.min(input.frames())];
    let right = &input.channel(1.min(input.channels() - 1))[..frames.min(input.frames())];
    let (mut lr, mut ll, mut rr) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (l, r) in left.iter().zip(right) {
        let (l, r) = (f64::from(*l), f64::from(*r));
        lr += l * r;
        ll += l * l;
        rr += r * r;
    }
    let power = (ll * rr).sqrt();
    if power < 1e-20 { 0.0 } else { (lr / power).clamp(-1.0, 1.0) as f32 }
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
        let input = inputs.get::<Audio>(0);
        let frames = block.frames as usize;
        let (peak, rms) = input.map_or((Pair::default(), Pair::default()), |input| measure(input, frames));
        let mut asked = false;
        while self.afresh.pop().is_some() {
            asked = true;
        }
        if asked {
            self.clipped = 0;
            if let Some(meters) = self.loudness.as_mut() {
                meters.iter_mut().for_each(LoudnessMeter::reset);
            }
        }
        let aside = *self.aside.read();
        if aside
            && !self.was_aside
            && let Some(meters) = self.loudness.as_mut()
        {
            meters[1].reset();
        }
        self.was_aside = aside;
        self.correlation
            .set(Pair(input.map_or(0.0, |input| correlation(input, frames)), 0.0));
        if let (Some(meter), Some(input)) = (self.loudness.as_mut().map(|meters| &mut meters[usize::from(aside)]), input)
            && input.channels() > 0
        {
            let frames = frames.min(input.frames());
            let left = &input.channel(0)[..frames];
            let right = &input.channel(1.min(input.channels() - 1))[..frames];
            meter.process_strip_f32(left, right);
            let true_peak = meter.true_peak_left().max(meter.true_peak_right());
            let dbtp = if true_peak > 0.0 { 20.0 * true_peak.log10() } else { -200.0 };
            self.loud.set(Pair(meter.momentary() as f32, meter.short_term() as f32));
            self.gated.set(Pair(meter.integrated() as f32, dbtp as f32));
            self.metered.set(1);
        }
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

#[cfg(test)]
mod tests;
