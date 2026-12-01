//! The old engine, `eq.canonical@1`, as it was (`engines.rs`'s `mod eq`
//! before `eq.fts@2` replaced it), kept for tests only: what an old state
//! is played by, beside the new engine playing its contract values.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use dsp_core::num::narrow;
use eq_dsp::host::{CanonicalBandConfig, CanonicalBandDynamics, CanonicalEq};

use super::{BANDS, FIELDS};
use crate::{BlockProcessor, ParamSpec};

pub struct CanonicalEqEngine {
    eq: Box<CanonicalEq>,
    bands: [CanonicalBandConfig; BANDS],
    output: f64,
    l: Vec<f64>,
    r: Vec<f64>,
}

impl CanonicalEqEngine {
    #[must_use]
    pub fn new(sample_rate: f32, max_block: usize) -> Self {
        let sr = f64::from(sample_rate);
        let mut eq = Box::new(CanonicalEq::new(sr));
        eq.prepare(sr, u32::try_from(max_block).unwrap_or(1024));
        Self {
            eq,
            bands: [CanonicalBandConfig::default(); BANDS],
            output: 1.0,
            l: vec![0.0; max_block],
            r: vec![0.0; max_block],
        }
    }
}

impl BlockProcessor for CanonicalEqEngine {
    fn params(&self) -> &'static [ParamSpec] {
        super::targets()
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let globals = BANDS * FIELDS;
        if index >= globals {
            match index - globals {
                0 => self.eq.set_gain_scale(f64::from(value)),
                1 => self.output = f64::from(crate::db_to_gain(value)),
                _ => {}
            }
            return;
        }
        let (band, field) = (index / FIELDS, index % FIELDS);
        let Some(cfg) = self.bands.get_mut(band) else {
            return;
        };
        let before = *cfg;
        let v = f64::from(value);
        match field {
            0 => cfg.used = value >= 0.5,
            1 => cfg.enabled = value >= 0.5,
            2 => cfg.shape = u32::try_from(dsp_core::num::f32_to_index(value)).unwrap_or(0),
            3 => cfg.freq_hz = v,
            4 => cfg.gain_db = v,
            5 => cfg.q = v,
            _ => cfg.slope = v,
        }
        if *cfg != before {
            let cfg = *cfg;
            self.eq.set_canonical_band(band, cfg, CanonicalBandDynamics::default());
        }
    }

    fn reset(&mut self) {
        self.eq.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len()).min(self.l.len());
        let (Some(l), Some(r)) = (self.l.get_mut(..n), self.r.get_mut(..n)) else {
            return;
        };
        for ((d, s), (e, t)) in l.iter_mut().zip(left.iter()).zip(r.iter_mut().zip(right.iter())) {
            *d = f64::from(*s);
            *e = f64::from(*t);
        }
        self.eq.process(l, r);
        let g = self.output;
        for ((d, s), (e, t)) in left.iter_mut().zip(l.iter()).zip(right.iter_mut().zip(r.iter())) {
            *d = narrow(*s * g);
            *e = narrow(*t * g);
        }
    }

    fn latency(&self) -> u32 {
        self.eq.latency()
    }
}
