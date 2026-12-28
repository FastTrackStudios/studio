//! Three independently detected bands for the dual-direction style.
//! Each band uses the same gain computer, envelope and detector as wideband
//! processing. Colour is applied once after the bands are summed.
use super::{
    AdaptiveEnvelope, ChannelModel, CharacterStage, Compressor, DynamicsCurve, PeakRmsDetector, ProCControls, StereoLinkMode, Transparent,
    configure_envelope, db_gain, style_spec,
};
use crate::comp::biquad::Biquad;
use dsp_core::audio::biquad::FilterType;

#[derive(Clone)]
struct Crossover {
    low: [Biquad; 2],
    phase: Biquad,
}

impl Crossover {
    fn new(sr: f64, hz: f64) -> Self {
        let mut low = Biquad::new();
        low.set(FilterType::Lowpass, hz.min(sr * 0.45), core::f64::consts::FRAC_1_SQRT_2, sr);
        // The sum of fourth-order Linkwitz-Riley branches is a second-order
        // all-pass. Subtraction gives the high branch with exactly that sum.
        let mut phase = low.clone();
        phase.b0 = low.a2;
        phase.b1 = low.a1;
        phase.b2 = 1.0;
        Self {
            low: [low.clone(), low],
            phase,
        }
    }

    fn split(&mut self, x: f64, ch: usize) -> (f64, f64) {
        let first = self.low[0].tick(x, ch);
        let low = self.low[1].tick(first, ch);
        (low, self.phase.tick(x, ch) - low)
    }
}

#[derive(Clone)]
struct Splitter {
    bass: Crossover,
    treble: Crossover,
    bass_phase: Biquad,
}

impl Splitter {
    fn new(sr: f64) -> Self {
        let treble = Crossover::new(sr, 2500.0);
        Self {
            bass: Crossover::new(sr, 88.2),
            bass_phase: treble.phase.clone(),
            treble,
        }
    }

    fn split(&mut self, input: [f64; 2]) -> [[f64; 2]; 3] {
        let mut bands = [[0.0; 2]; 3];
        for (ch, x) in input.into_iter().enumerate() {
            let (bass, rest) = self.bass.split(x, ch);
            bands[0][ch] = self.bass_phase.tick(bass, ch);
            (bands[1][ch], bands[2][ch]) = self.treble.split(rest, ch);
        }
        bands
    }
}

#[derive(Clone)]
struct BandCurve {
    curve: DynamicsCurve,
    index: usize,
}

impl crate::comp::GainComputer for BandCurve {
    fn reduction_db(&self, level_db: f64) -> f64 {
        self.curve.band_reduction_db(level_db, self.index)
    }

    fn quiet_db(&self) -> Option<f64> {
        self.curve.quiet_db()
    }
}

/// How long the drive takes to change places.
const SWITCH_SECONDS: f64 = 0.01;

/// The drive where it was before it changed places, fading out.
struct Leaving {
    /// 0 (gone) to 1.
    much: f64,
    colour: [CharacterStage; 2],
    /// The signal through the crossovers, driven if the drive came first.
    audio: Splitter,
}

impl Leaving {
    fn split(&mut self, audio: [f64; 2], driven_first: bool, passes: impl Fn(usize) -> bool) -> [[f64; 2]; 3] {
        use crate::comp::components::Coloration as _;
        self.audio.split(core::array::from_fn(|ch| {
            if driven_first && !passes(ch) {
                self.colour[ch].process(audio[ch])
            } else {
                audio[ch]
            }
        }))
    }
}

type Band = Compressor<PeakRmsDetector, BandCurve, AdaptiveEnvelope, Transparent>;

pub(super) struct ThreeBands {
    sr: f64,
    audio: Splitter,
    key: Splitter,
    /// The undriven signal through the same crossovers, while the drive
    /// comes first: what the mix blends against.
    clean: Splitter,
    /// Whether the drive comes first; unknown until something plays.
    colour_first: Option<bool>,
    leaving: Leaving,
    channels: [[Band; 2]; 3],
    feedback: [[f64; 2]; 3],
}

impl ThreeBands {
    pub(super) fn new(sr: f64, c: &ProCControls) -> Self {
        let audio = Splitter::new(sr);
        let band = Band::new(
            PeakRmsDetector::new(sr, 10.0, 0.0, 0.0),
            BandCurve {
                curve: c.effective_curve(),
                index: 0,
            },
            AdaptiveEnvelope::new(sr, 0.0, 0.0),
            Transparent,
        );
        let mut result = Self {
            sr,
            key: audio.clone(),
            clean: audio.clone(),
            colour_first: None,
            leaving: Leaving {
                much: 0.0,
                colour: core::array::from_fn(|_| CharacterStage::new(sr)),
                audio: audio.clone(),
            },
            audio,
            channels: core::array::from_fn(|index| {
                let mut channel = band.clone();
                channel.gain_computer.index = index;
                [channel.clone(), channel]
            }),
            feedback: [[0.0; 2]; 3],
        };
        result.configure(sr, c);
        result
    }

    pub(super) fn land(&mut self) {
        for cell in self.channels.iter_mut().flatten() {
            cell.land();
        }
    }

    pub(super) fn reset(&mut self) {
        self.audio = Splitter::new(self.sr);
        self.key = self.audio.clone();
        self.clean = self.audio.clone();
        self.colour_first = None;
        self.leaving.much = 0.0;
        self.feedback = [[0.0; 2]; 3];
        for cell in self.channels.iter_mut().flatten() {
            cell.reset();
        }
    }

    pub(super) fn configure(&mut self, sr: f64, c: &ProCControls) {
        if self.sr != sr {
            self.sr = sr;
            self.reset();
        }
        let spec = style_spec(c.style);
        for cell in self.channels.iter_mut().flatten() {
            cell.detector.configure(sr, spec.rms_window_ms, spec.peak_decay_ms, c.rms_mix);
            cell.detector.set_peak_response(spec.peak_response, c.attack_ms, c.release_ms);
            cell.detector.suppress_silent_boost = true;
            configure_envelope(&mut cell.envelope, c, spec, sr);
        }
    }

    pub(super) fn process(
        &mut self,
        audio: [f64; 2],
        key: [f64; 2],
        cores: &mut [ChannelModel; 2],
        settings: BandMix,
    ) -> ([f64; 2], [f64; 2]) {
        use crate::comp::components::Coloration as _;
        let passes = |ch: usize| matches!((settings.mode, ch), (StereoLinkMode::MidOnly, 1) | (StereoLinkMode::SideOnly, 0));
        if self
            .colour_first
            .replace(settings.colour_first)
            .is_some_and(|was| was != settings.colour_first)
        {
            self.change_places(settings.colour_first, cores);
        }
        let bands = if settings.colour_first {
            let driven = core::array::from_fn(|ch| match &mut cores[ch] {
                ChannelModel::ProC(core) if !passes(ch) => core.coloration.process(audio[ch]),
                _ => audio[ch],
            });
            self.audio.split(driven)
        } else {
            self.audio.split(audio)
        };
        let left = (self.leaving.much > 0.0).then(|| self.leaving.split(audio, !settings.colour_first, passes));
        let mut left_wet = [0.0; 2];
        let keys = self.key.split(key);
        let mut wet = [0.0; 2];
        let mut dry = [0.0; 2];
        let mut gr = [0.0; 2];
        let mut strongest = [0.0; 2];
        for (i, pair) in self.channels.iter_mut().enumerate() {
            let detector: [f64; 2] = core::array::from_fn(|ch| {
                let input = keys[i][ch].abs();
                settings.feedback.mul_add(self.feedback[i][ch].abs() - input, input)
            });
            let linked = detector[0].max(detector[1]);
            for (ch, cell) in pair.iter_mut().enumerate() {
                let ChannelModel::ProC(core) = &cores[ch] else { continue };
                cell.gain_computer.curve = core.gain_computer;
                cell.detector.rms_mix = core.detector.rms_mix;
                let level = settings.link.mul_add(linked - detector[ch], detector[ch]);
                let x = bands[i][ch];
                let y = cell.process_with_sidechain(x, level);
                self.feedback[i][ch] = y;
                dry[ch] += x;
                wet[ch] += y;
                if let Some(left) = &left {
                    left_wet[ch] += left[i][ch] * db_gain(-cell.gain_reduction_db());
                }
                if x.abs() > strongest[ch] {
                    strongest[ch] = x.abs();
                    gr[ch] = cell.gain_reduction_db();
                }
            }
        }
        if settings.colour_first {
            let [low, middle, high] = self.clean.split(audio);
            dry = core::array::from_fn(|ch| low[ch] + middle[ch] + high[ch]);
        }
        for (ch, channel) in cores.iter_mut().enumerate() {
            let ChannelModel::ProC(core) = channel else { continue };
            if passes(ch) {
                gr[ch] = 0.0;
                dry[ch] = audio[ch];
                wet[ch] = audio[ch] * settings.trim;
            } else if settings.colour_first {
                wet[ch] *= db_gain(core.makeup_db);
            } else {
                wet[ch] = core.coloration.process(wet[ch] * db_gain(core.makeup_db));
            }
            if left.is_some() && !passes(ch) {
                let mut gone = left_wet[ch] * db_gain(core.makeup_db);
                if settings.colour_first {
                    gone = self.leaving.colour[ch].process(gone);
                }
                wet[ch] = self.leaving.much.mul_add(gone - wet[ch], wet[ch]);
            }
            // Mix against the sum of the uncompressed bands so parallel
            // compression cannot cancel at either crossover.
            wet[ch] = settings.mix.mul_add(wet[ch] - dry[ch], dry[ch]);
        }
        if left.is_some() {
            self.leaving.much = (self.leaving.much - 1.0 / (SWITCH_SECONDS * self.sr)).max(0.0);
        }
        (wet, gr)
    }

    /// The drive comes `first` from this frame on, or no longer does: what
    /// played goes on beside it, fading out. Back before it was gone, the
    /// two swap.
    fn change_places(&mut self, first: bool, cores: &mut [ChannelModel; 2]) {
        let back = self.leaving.much > 0.0;
        for (channel, colour) in cores.iter_mut().zip(&mut self.leaving.colour) {
            let ChannelModel::ProC(core) = channel else { continue };
            if back {
                core::mem::swap(&mut core.coloration, colour);
            } else {
                *colour = core.coloration.clone();
            }
        }
        if back {
            core::mem::swap(&mut self.audio, &mut self.leaving.audio);
        } else {
            self.leaving.audio = self.audio.clone();
            if !first {
                self.audio = self.clean.clone();
            }
        }
        if first {
            // What left is the undriven signal's.
            self.clean = self.leaving.audio.clone();
        }
        self.leaving.much = 1.0 - self.leaving.much;
    }
}

pub(super) struct BandMix {
    pub mode: StereoLinkMode,
    pub link: f64,
    pub feedback: f64,
    pub trim: f64,
    pub colour_first: bool,
    pub mix: f64,
}
