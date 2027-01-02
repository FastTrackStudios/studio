//! A NAM capture: the amp. `neural-amp-modeler`, pure Rust (valverig).
//!
//! Captures are mono in and out and run on `f64`; the lane is stereo, so
//! the input is folded to mono and the output fed to both sides (stereo
//! width comes after the cab). Moved from `sampler::nam::NamProcessor`,
//! without its file loading (the host loads the bytes) or its DI
//! calibration cache (the rig's, desktop-only).

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use dsp_core::audio::sides::{self, Reader, Tap};
use dsp_core::rate_match::RateMatch;
use neural_amp_modeler::NamModel;

use crate::block::{BlockProcessor, Feeds, Unavailable};
use crate::param::{ParamSpec, Unit};

/// The `nam` contract's trims, in its order (`nam::number`): ids and range
/// its. Saved as `input` and `output` before (`crate::legacy` reads those).
#[allow(clippy::cast_possible_truncation)]
pub(super) const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        nam::id::INPUT,
        "Input Gain",
        Unit::Db,
        nam::MIN_TRIM_DB as f32,
        nam::MAX_TRIM_DB as f32,
        0.0,
    )
    .about("Level into the capture: more drives it harder."),
    ParamSpec::new(
        nam::id::OUTPUT,
        "Output Gain",
        Unit::Db,
        nam::MIN_TRIM_DB as f32,
        nam::MAX_TRIM_DB as f32,
        0.0,
    )
    .about("Level after it."),
];

pub struct Nam {
    model: NamModel,
    /// The way to the rate the capture was made at and back, when it isn't
    /// the chain's: at another rate it's another amp.
    matched: Option<RateMatch>,
    in_mono: Vec<f64>,
    out_mono: Vec<f64>,
    input: f64,
    output: f64,
    /// The sound before and after it, kept while its panel looks.
    tap: Tap,
    shown: Reader,
}

impl Nam {
    /// A model from a `.nam` file's bytes, prepared for `sample_rate`.
    ///
    /// # Errors
    ///
    /// When the bytes aren't a model this engine runs.
    pub fn from_bytes(bytes: &[u8], sample_rate: f32, max_block: usize) -> Result<Self, Unavailable> {
        let mut model = NamModel::from_bytes(bytes).map_err(|why| Unavailable::Failed { why })?;
        let sr = f64::from(sample_rate);
        // A file that doesn't say was trained at 48 kHz: the NAM format's rule.
        let own = model.expected_sample_rate().filter(|rate| *rate > 0.0).unwrap_or(48_000.0);
        let matched = RateMatch::new(sr, own, max_block);
        match &matched {
            Some(matched) => model.reset(own, matched.inner_block()),
            None => model.reset(sr, max_block),
        }
        let (tap, shown) = sides::sides(sr);
        Ok(Self {
            model,
            matched,
            in_mono: vec![0.0; max_block],
            out_mono: vec![0.0; max_block],
            input: 1.0,
            output: 1.0,
            tap,
            shown,
        })
    }
}

impl BlockProcessor for Nam {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let g = f64::from(crate::util::db_to_gain(value));
        match u32::try_from(index) {
            Ok(nam::number::INPUT) => self.input = g,
            Ok(nam::number::OUTPUT) => self.output = g,
            _ => {}
        }
    }

    fn latency(&self) -> u32 {
        self.matched
            .as_ref()
            .map_or(0, |matched| u32::try_from(matched.latency()).unwrap_or(0))
    }

    fn feeds(&self) -> Option<Feeds> {
        let shown = self.shown.clone();
        Some(Arc::new(move || shown.feeds()))
    }

    fn reset(&mut self) {
        self.in_mono.iter_mut().for_each(|s| *s = 0.0);
        if let Some(matched) = &mut self.matched {
            matched.reset();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len()).min(self.in_mono.len());
        let (Some(inp), Some(out)) = (self.in_mono.get_mut(..n), self.out_mono.get_mut(..n)) else {
            return;
        };
        let watched = self.tap.is_watched();
        if watched {
            self.tap.before(left.iter().copied().take(n));
        }
        for ((m, l), r) in inp.iter_mut().zip(left.iter()).zip(right.iter()) {
            *m = (f64::from(*l) + f64::from(*r)) * 0.5 * self.input;
        }
        match &mut self.matched {
            Some(matched) => matched.process(inp, out, |inp, out| self.model.process(inp, out)),
            None => self.model.process(inp, out),
        }
        for ((y, l), r) in out.iter().zip(left.iter_mut()).zip(right.iter_mut()) {
            let v = dsp_core::num::narrow(*y * self.output);
            *l = v;
            *r = v;
        }
        if watched {
            self.tap.after(left.iter().copied().take(n), n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PARAMS;

    /// The block's parameters are the contract's: ids, order and range.
    #[test]
    fn the_trims_are_the_contracts() {
        let contract = nam::parameters();
        assert_eq!(PARAMS.len(), contract.len());
        for (at, (spec, parameter)) in PARAMS.iter().zip(&contract).enumerate() {
            assert_eq!(nam::position(spec.id), Some(at), "{}", spec.id);
            assert_eq!(
                (f64::from(spec.min), f64::from(spec.max), f64::from(spec.default)),
                (parameter.min, parameter.max, parameter.default)
            );
        }
    }
}
