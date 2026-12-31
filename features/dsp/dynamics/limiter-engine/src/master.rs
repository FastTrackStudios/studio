//! A separate insert so live rigs and saved brickwall settings keep their
//! zero-latency processing.
use audio::Audio;
use dynamics_dsp::limiter::master::Master;
use parameters::{Automated, Normalized, Parameter};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

use crate::live::{self, Reader, Watch};

const DEFAULTS: [f64; 6] = [0.0, -1.0, 100.0, 0.0, 1.0, 0.0];

#[architect::processor(name = "master-limiter")]
pub struct MasterLimiter {
    #[value]
    #[init(DEFAULTS)]
    values: [f64; 6],
    #[control]
    parameters: Vec<Parameter>,
    engine: Box<Master>,
    automated: Automated,
    left: Vec<f64>,
    right: Vec<f64>,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    watch: Watch,
}

impl MasterLimiter {
    #[must_use]
    #[allow(clippy::new_ret_no_self)]
    pub fn new(rate: SampleRate, max_frames: u32) -> (MasterLimiterController, MasterLimiterProcessor) {
        let (watch, shown) = live::watch(f64::from(rate.hz()));
        Self::pair(
            limiter::master_parameters(),
            Box::new(Master::new(f64::from(rate.hz()))),
            Automated::new(limiter::master_parameters()),
            vec![0.0; max_frames as usize],
            vec![0.0; max_frames as usize],
            shown,
            watch,
        )
    }
}

impl MasterLimiterController {
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut next = DEFAULTS;
        let parameters = self.parameters.lock();
        for (index, value) in values {
            if let Some(parameter) = parameters.get(index as usize) {
                next[index as usize] = parameter.plain(value);
            }
        }
        self.set_values(next);
    }

    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }
}

impl MasterLimiterProcessor {
    pub fn reduction_db(&self) -> f32 {
        self.engine.reduction_db()
    }
}
impl Processor for MasterLimiterProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.engine.reset();
    }

    fn name(&self) -> &'static str {
        "master-limiter"
    }
    fn ports(&self) -> &'static [Port] {
        super::PORTS
    }
    fn latency(&self) -> u32 {
        self.engine.latency()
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
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let _ = self.values.updated();
        let mut values = *self.values.read();
        self.automated.over(&mut values, |_| true);
        let n = (block.frames as usize).min(self.left.len()).min(input.frames()).min(out.frames());
        let left = &mut self.left[..n];
        let right = &mut self.right[..n];
        for (channel, buf) in [&mut *left, &mut *right].into_iter().enumerate() {
            for (to, from) in buf.iter_mut().zip(input.channel(channel.min(input.channels() - 1))) {
                *to = f64::from(*from);
            }
        }
        let driven = self.watch.before([&*left, &*right], values[0]);
        self.engine.process(left, right, values);
        if let Some(driven) = driven {
            self.watch.after(driven, [&*left, &*right], self.engine.reduction_db());
        }
        for (channel, buf) in [left, right].into_iter().enumerate().take(out.channels()) {
            for (to, from) in out.channel_mut(channel).iter_mut().zip(buf) {
                *to = *from as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    processor_conformance::suite!(|| crate::MasterLimiter::new(time::SampleRate::constant(48_000), 512).1);
}
