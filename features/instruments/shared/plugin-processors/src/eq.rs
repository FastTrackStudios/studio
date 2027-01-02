//! `eq.fts@2`: one stage of the FTS EQ (`eq_dsp::stage`, what `eq-engine`
//! plays), its targets the `eq` contract's parameters in the contract's
//! order: a target's id is the contract's id, its index the contract's
//! position, its value the contract's plain value. So an `eq` block's
//! parameter `freq_3` (number 97) is the FTS EQ plug-in's `freq_3`, on a
//! Signal chain, on an `fts:eq` slot and on the block's CLAP alike, and
//! the block hears it through the same mapping (`eq_dsp::stage::sync`).
//!
//! The engine before it, `eq.canonical@1`, had a table of its own (24
//! bands of seven, `band.3.freq`, then the gain scale and the output) and
//! its own units (a raw engine Q, a gain-scale factor). What was saved
//! with it reads through [`legacy`], which a test pins id by id and a
//! render pins bit for bit.
//!
//! The values are kept in `f64`, as the contract's are: a value a block
//! hands over as `f64` ([`BlockProcessor::set_param_exact`]) lands as it
//! is, so one converted from an old engine's plays its bits.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use dsp_core::num::narrow;
use eq_dsp::stage::{Stage, Values, sync};

use crate::{BlockProcessor, ParamSpec, Unit};

pub mod legacy;

/// The engine's id.
pub const ENGINE: &str = "eq.fts@2";

/// Bands in a stage.
pub const BANDS: usize = ::eq::BANDS;

/// The canonical shapes, by index: the `eq` contract's.
pub const SHAPES: &[&str] = ::eq::SHAPES;

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// One of the contract's parameters as a `ParamSpec` (its numbers in
/// `f32`, as every block's are).
fn spec(parameter: &parameters::Parameter) -> ParamSpec {
    let id = match &parameter.id {
        parameters::ParameterId::Name(name) => leak(name.clone()),
        parameters::ParameterId::Number(n) => leak(alloc::format!("{n}")),
    };
    let name = leak(parameter.name.clone());
    let unit = match &parameter.unit {
        parameters::Unit::Decibels => Unit::Db,
        parameters::Unit::Hertz => Unit::Hz,
        parameters::Unit::Milliseconds => Unit::Ms,
        parameters::Unit::Toggle => Unit::Toggle,
        parameters::Unit::Choice(names) => {
            let names: Vec<&'static str> = names.iter().map(|name| leak(name.clone())).collect();
            Unit::Choice(Box::leak(names.into_boxed_slice()))
        }
        parameters::Unit::Number { decimals } => Unit::Plain(*decimals),
        // The contract's percentages run 0 to 100 (the plug-in's), not 0 to 1.
        _ => Unit::Plain(1),
    };
    // The contract writes its own list's texts as literals.
    let about = match parameter.about {
        alloc::borrow::Cow::Borrowed(text) => text,
        alloc::borrow::Cow::Owned(_) => "",
    };
    let spec = ParamSpec::new(
        id,
        name,
        unit,
        narrow(parameter.min),
        narrow(parameter.max),
        narrow(parameter.default),
    )
    .about(about);
    match parameter.taper {
        parameters::Taper::Skewed { factor } => spec.skewed(narrow(factor)),
        parameters::Taper::SymmetricalSkewed { factor, center } => spec.symmetrical_skewed(narrow(factor), narrow(center)),
        // The EQ's table has no logarithmic taper (`eq`'s tests).
        parameters::Taper::Linear | parameters::Taper::Logarithmic => spec,
    }
}

/// The engine's targets: the contract's parameters, built once.
#[must_use]
pub fn targets() -> &'static [ParamSpec] {
    // layout:allow(static) a parameter table built once from the contract and never changed
    static TARGETS: std::sync::OnceLock<&'static [ParamSpec]> = std::sync::OnceLock::new();
    TARGETS.get_or_init(|| {
        let all: Vec<ParamSpec> = ::eq::parameters().iter().map(spec).collect();
        Box::leak(all.into_boxed_slice())
    })
}

/// One stage on the contract's values.
pub struct StageEngine {
    stage: Box<Stage>,
    values: Values,
    /// The values moved since the stage last took them.
    moved: bool,
    left: Vec<f64>,
    right: Vec<f64>,
}

impl StageEngine {
    /// A stage at `sample_rate` for blocks of up to `max_block`, at the
    /// contract's defaults.
    #[must_use]
    pub fn new(sample_rate: f32, max_block: usize) -> StageEngine {
        let stage = Stage::at(f64::from(sample_rate), u32::try_from(max_block).unwrap_or(1024));
        StageEngine {
            stage: Box::new(stage),
            values: Values::default(),
            moved: true,
            left: vec![0.0; max_block],
            right: vec![0.0; max_block],
        }
    }

    /// The values it plays.
    #[must_use]
    pub fn values(&self) -> &Values {
        &self.values
    }

    /// The stage takes the values, if they moved: before a piece, and
    /// before a reset (so a reset leaves no glide from the old ones).
    fn take(&mut self) {
        if self.moved {
            sync(&mut self.stage, &self.values);
            self.moved = false;
        }
    }
}

impl BlockProcessor for StageEngine {
    fn params(&self) -> &'static [ParamSpec] {
        targets()
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.set_param_exact(index, f64::from(value));
    }

    fn set_param_exact(&mut self, index: usize, value: f64) {
        if let Some(held) = self.values.0.get_mut(index)
            && held.to_bits() != value.to_bits()
        {
            *held = value;
            self.moved = true;
        }
    }

    fn takes_exact(&self) -> bool {
        true
    }

    fn keep_old_curves(&mut self, bands: u32) {
        self.stage.parametric.keep_old_curves(bands);
        self.moved = true;
    }

    fn reset(&mut self) {
        self.take();
        self.stage.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.take();
        let n = left.len().min(right.len()).min(self.left.len());
        let (Some(l), Some(r)) = (self.left.get_mut(..n), self.right.get_mut(..n)) else {
            return;
        };
        for ((d, s), (e, t)) in l.iter_mut().zip(left.iter()).zip(r.iter_mut().zip(right.iter())) {
            *d = f64::from(*s);
            *e = f64::from(*t);
        }
        self.stage.process(l, r);
        for ((d, s), (e, t)) in left.iter_mut().zip(l.iter()).zip(right.iter_mut().zip(r.iter())) {
            *d = narrow(*s);
            *e = narrow(*t);
        }
    }

    fn latency(&self) -> u32 {
        self.stage.latency()
    }
}
