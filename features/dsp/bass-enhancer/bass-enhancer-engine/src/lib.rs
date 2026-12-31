//! A stereo insert with sample-offset MIDI focus and block automation.
use audio::Audio;
use bass_enhancer_dsp::{Enhancer, Settings};
use dsp_core::playable;
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub Settings);
impl Default for Values {
    fn default() -> Self {
        Self(bass_enhancer::DEFAULTS)
    }
}
/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BassEnhancerError {
    #[error("the bass enhancer has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The bass enhancer.
#[architect::processor(name = "bass-enhancer")]
pub struct BassEnhancer {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    #[control]
    spectra: std::sync::Arc<reverb_dsp::Spectra>,
    tap: reverb_dsp::spectra::SpectraTap,
    dsp: Enhancer,
    automated: Automated,
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<midi::Midi>("midi"),
    Port::output::<Audio>("out"),
];

impl BassEnhancer {
    #[must_use]
    #[expect(clippy::new_ret_no_self, reason = "architect returns a controller and processor")]
    pub fn new(rate: SampleRate) -> (BassEnhancerController, BassEnhancerProcessor) {
        let (spectra, tap) = reverb_dsp::spectra::spectra(f64::from(rate.hz()));
        BassEnhancer::pair(
            (Values::default(), bass_enhancer::parameters()),
            spectra,
            tap,
            Enhancer::new(f64::from(rate.hz())),
            Automated::new(bass_enhancer::parameters()),
        )
    }
}

const OVERSAMPLING: usize = 7;

impl BassEnhancerController {
    #[must_use]
    pub fn latency(&self) -> u32 {
        if self.values().0[OVERSAMPLING] >= 0.5 { 3 } else { 0 }
    }
    #[must_use]
    pub const fn most_latency(&self) -> u32 {
        3
    }

    /// Analyse on the panel thread. Frame crops the full 20 Hz–20 kHz log stream to the visible axis.
    pub fn reader(&self) -> impl Fn() -> Vec<(String, Vec<f64>)> + Send + Sync + 'static {
        let spectra = std::sync::Arc::clone(&self.spectra.lock());
        move || {
            let frame = spectra.read(1. / 30.);
            let levels = |bins: &[f32]| bins.iter().copied().map(f64::from).collect();
            vec![
                ("spectrum_input".into(), levels(&frame.input)),
                ("spectrum_wet".into(), levels(&frame.wet)),
            ]
        }
    }

    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`BassEnhancerError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), BassEnhancerError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| BassEnhancerError::NoSuchParameter { id: id.clone() })?;
        let mut values = held.0;
        values.0[at] = held.1[at].plain(value);
        held.0 = values;
        drop(held);
        self.set_values(values);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), BassEnhancerError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(BassEnhancerError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut all = Values::default();
        let mut held = self.held.lock();
        for (index, value) in values {
            if let Some(parameter) = held.1.get(index as usize) {
                all.0[index as usize] = parameter.plain(value);
            }
        }
        held.0 = all;
        drop(held);
        self.set_values(all);
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }
}

impl Processor for BassEnhancerProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.dsp.restart_dynamics();
    }

    fn name(&self) -> &'static str {
        "bass-enhancer"
    }

    fn latency(&self) -> u32 {
        self.dsp.latency()
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }

    fn release_automation(&mut self) {
        self.automated.release();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() | self.automated.moved() {
            let mut values = *self.values.read();
            // The graph compensates the three extra samples when the
            // controller switches oversampling. A ride cannot retime it.
            let twice = values.0[OVERSAMPLING] >= 0.5;
            self.automated.over(&mut values.0, |next| (next[OVERSAMPLING] >= 0.5) == twice);
            self.dsp.set(values.0);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let mut events = inputs.get::<midi::Midi>(1).map_or(&[][..], |m| m.as_slice()).iter().peekable();
        let frames = (block.frames as usize).min(out.frames()).min(input.frames());
        let last = input.channels().saturating_sub(1);
        self.dsp.begin_block(frames);
        let watched = self.tap.begin(frames);
        for k in 0..frames {
            while let Some(event) = events.next_if(|e| e.offset as usize <= k) {
                if let Some((key, _)) = event.started_note() {
                    self.dsp.note_on(key);
                }
            }
            let dry = [0, 1.min(last)].map(|c| playable(input.channel(c)[k]));
            let ([left, right], wet) = self.dsp.tick(dry);
            if watched {
                let pair = |[l, r]: [f32; 2]| (f64::from(l), f64::from(r));
                self.tap.push(pair(dry), pair(wet), pair([left, right]));
            }
            out.channel_mut(0)[k] = left;
            if out.channels() > 1 {
                out.channel_mut(1)[k] = right;
            }
        }
    }
}

#[cfg(test)]
mod tests;
