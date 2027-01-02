//! Where the mastering section comes back to the mix while it's played: the
//! mix as it is and the mastered mix, delay aligned by the graph, one heard
//! or the other at one loudness. Only ever turned down: what comes out is
//! never the mastered mix at more than its own level, nor louder than the
//! mix for longer than an instant.

use super::{Arc, AtomicU32, Audio, Block, FADE_SECONDS, Inputs, Ordering, Outputs, Port, Processor, SampleRate};
use dsp_core::audio::loudness::KWeightingFilter;
use std::sync::atomic::AtomicBool;

/// What the level is matched over, seconds: a section of a song, so the
/// mastering's own movement stays in it.
const SLOW: f64 = 3.0;
/// And over what it may not stand out, seconds.
const FAST: f64 = 0.4;
/// And what plays now, seconds: switched on, it's matched to this too, and
/// from then on to what comes after it. A chorus just gone by, which the mastering hardly
/// turned up, would let the verse after it in far louder than the mix.
const NOW: f64 = 0.01;
/// How far above the mix it may be over [`FAST`], as a gain: 1 dB.
const ABOVE: f64 = 1.122;
/// How much sound has gone through both before the mastered one is heard:
/// its level isn't known before.
const SETTLED: f64 = 0.5;
/// How fast the trim goes down, and up again, seconds.
const DOWN: f64 = 0.02;
const UP: f64 = 3.0;
/// A K-weighted power nothing is heard at (-90 LUFS).
const SILENT: f64 = 1e-9;

#[derive(Default)]
struct Shared {
    wanted: AtomicBool,
    /// What went out last was the mastered mix, all of it.
    heard: AtomicBool,
    /// How much louder the mastered mix is, dB, as `f32` bits; NaN until known.
    louder: AtomicU32,
}

/// Which is heard, and how much louder the mastering is.
pub struct Controller(Arc<Shared>);

impl Controller {
    /// Hear the mastered mix (`true`) or the mix, from the next block.
    pub fn hear(&self, mastering: bool) {
        self.0.wanted.store(mastering, Ordering::Release);
    }

    /// The mastered mix is what goes out now: not before its level is known,
    /// whatever was asked.
    #[must_use]
    pub fn is_heard(&self) -> bool {
        self.0.heard.load(Ordering::Acquire)
    }

    /// How much louder the mastered mix is than the mix, dB; none until half
    /// a second of sound has gone through.
    #[must_use]
    pub fn louder_db(&self) -> Option<f64> {
        let db = f32::from_bits(self.0.louder.load(Ordering::Acquire));
        db.is_finite().then_some(f64::from(db))
    }
}

/// One side's power, K-weighted.
struct Power {
    filters: [KWeightingFilter; 2],
    slow: f64,
    fast: f64,
    now: f64,
    /// Over [`SLOW`] and never started afresh: the figure shown.
    shown: f64,
}

/// The means' weights, a frame.
#[derive(Clone, Copy)]
struct Weights {
    slow: f64,
    fast: f64,
    now: f64,
}

impl Power {
    fn new(rate: f64) -> Self {
        let mut filters = [KWeightingFilter::new(), KWeightingFilter::new()];
        for filter in &mut filters {
            filter.update(rate);
        }
        Self {
            filters,
            slow: 0.0,
            fast: 0.0,
            now: 0.0,
            shown: 0.0,
        }
    }

    fn push(&mut self, frame: [f64; 2], weights: Weights) -> f64 {
        let energy: f64 = self.filters.iter_mut().zip(frame).map(|(filter, x)| filter.tick(x).powi(2)).sum();
        self.slow += weights.slow * (energy - self.slow);
        self.fast += weights.fast * (energy - self.fast);
        self.now += weights.now * (energy - self.now);
        self.shown += weights.slow * (energy - self.shown);
        energy
    }

    /// Judged by what plays now and what comes.
    fn afresh(&mut self) {
        (self.slow, self.fast) = (self.now, self.now);
    }
}

/// The processor: `in` the mastered mix, `dry` the mix.
pub struct MasteringMatch {
    shared: Arc<Shared>,
    mix: Power,
    mastered: Power,
    weights: Weights,
    down: f64,
    up: f64,
    fade: f32,
    /// How much of what's heard is the mastered mix, 0 to 1.
    share: f32,
    trim: f64,
    /// Frames of sound left before its level is known.
    unsettled: u32,
}

impl MasteringMatch {
    /// The mix is heard until the controller says otherwise.
    #[must_use]
    pub fn new(rate: SampleRate) -> (Controller, Self) {
        let rate = f64::from(rate.hz());
        let weight = |seconds: f64| 1.0 - libm::exp(-1.0 / (rate * seconds));
        let shared = Arc::new(Shared::default());
        shared.louder.store(f32::NAN.to_bits(), Ordering::Release);
        let controller = Controller(Arc::clone(&shared));
        let processor = Self {
            shared,
            mix: Power::new(rate),
            mastered: Power::new(rate),
            weights: Weights {
                slow: weight(SLOW),
                fast: weight(FAST),
                now: weight(NOW),
            },
            down: weight(DOWN),
            up: weight(UP),
            fade: 1.0 / (rate * FADE_SECONDS).max(1.0) as f32,
            share: 0.0,
            trim: 1.0,
            unsettled: (rate * SETTLED) as u32,
        };
        (controller, processor)
    }

    /// Matched to what plays now, as it's about to be heard. In silence
    /// there's nothing to match: it stays at what it was.
    fn start(&mut self) {
        if self.mix.now < SILENT || self.mastered.now < SILENT {
            return;
        }
        // The lowest of them: a drum's peak, which the mastering hardly turns
        // up, says too little of what follows it.
        let ratio = |mix: f64, mastered: f64| libm::sqrt(mix / mastered);
        self.trim = ratio(self.mix.now, self.mastered.now)
            .min(ratio(self.mix.fast, self.mastered.fast))
            .min(ratio(self.mix.slow, self.mastered.slow))
            .min(1.0);
        self.mix.afresh();
        self.mastered.afresh();
    }

    /// The trim one frame on, never above 1.
    fn follow(&mut self, mix: [f64; 2], mastered: [f64; 2]) {
        let heard = self.mix.push(mix, self.weights);
        self.mastered.push(mastered, self.weights);
        // In silence nothing is louder than anything: the trim stays.
        if self.mix.fast < SILENT || self.mastered.fast < SILENT {
            return;
        }
        let ratio = |mix: f64, mastered: f64| libm::sqrt(mix / mastered);
        let target = ratio(self.mix.slow, self.mastered.slow)
            .min(ratio(self.mix.fast, self.mastered.fast) * ABOVE)
            .min(1.0);
        if self.unsettled > 0 {
            // Heard from its right level on, not brought down to it.
            self.trim = target;
            self.unsettled -= u32::from(heard >= SILENT);
            return;
        }
        let weight = if target < self.trim { self.down } else { self.up };
        self.trim += weight * (target - self.trim);
    }
}

impl Processor for MasteringMatch {
    fn name(&self) -> &'static str {
        "mastering at the mix's loudness"
    }

    fn ports(&self) -> &[Port] {
        const PORTS: [Port; 3] = [
            Port::input::<Audio>("in"),
            Port::input::<Audio>("dry"),
            Port::output::<Audio>("out"),
        ];
        &PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(output) = outputs.get_mut::<Audio>(0) else { return };
        let (mastered, mix) = (inputs.get::<Audio>(0), inputs.get::<Audio>(1));
        let at = |audio: Option<&audio::AudioBuffer>, channel: usize, k: usize| {
            let sample = audio
                .filter(|audio| channel < audio.channels())
                .map_or(0.0, |audio| audio.channel(channel)[k]);
            if sample.is_finite() { sample } else { 0.0 }
        };
        // None: a bad sample, which would stay in the means for good.
        let pair = |audio: Option<&audio::AudioBuffer>, k: usize| {
            let is_bad = audio.is_some_and(|audio| (0..audio.channels().min(2)).any(|channel| !audio.channel(channel)[k].is_finite()));
            (!is_bad).then(|| [0, 1].map(|channel| f64::from(at(audio, channel, k))))
        };
        let wanted = self.shared.wanted.load(Ordering::Acquire);
        for k in 0..block.frames as usize {
            if let (Some(mix), Some(mastered)) = (pair(mix, k), pair(mastered, k)) {
                self.follow(mix, mastered);
            }
            let target = if wanted && self.unsettled == 0 { 1.0 } else { 0.0 };
            if self.share == 0.0 && target > 0.0 {
                self.start();
            }
            self.share += (target - self.share).clamp(-self.fade, self.fade);
            let trim = self.trim as f32;
            for channel in 0..output.channels() {
                let before = at(mix, channel, k);
                output.channel_mut(channel)[k] = if self.share == 0.0 {
                    before
                } else {
                    before + (at(mastered, channel, k) * trim - before) * self.share
                };
            }
        }
        self.shared.heard.store(self.share >= 1.0, Ordering::Release);
        if self.unsettled == 0 && self.mix.shown >= SILENT && self.mastered.shown >= SILENT {
            let louder = 10.0 * libm::log10(self.mastered.shown / self.mix.shown);
            self.shared.louder.store((louder as f32).to_bits(), Ordering::Release);
        }
    }
}
