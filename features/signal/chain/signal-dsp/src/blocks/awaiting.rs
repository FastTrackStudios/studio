//! A block that plays from a file (a capture, a cabinet) before one is
//! chosen: its sound goes through it as it came, and its parameters wait
//! for the file.

use crate::block::BlockProcessor;
use crate::param::ParamSpec;
use crate::state::BlockSpec;

pub struct Awaiting(pub &'static [ParamSpec]);

/// Whether `spec` names no file at all. One whose file is gone, or named
/// where its block doesn't look, isn't waiting for one: it can't play.
#[must_use]
pub fn no_file_yet(spec: &BlockSpec) -> bool {
    let empty = |path: Option<&str>| path.is_none_or(str::is_empty);
    empty(spec.asset.as_ref().map(|asset| asset.path.as_str())) && empty(spec.state.as_deref()) && spec.fallback.is_none()
}

impl BlockProcessor for Awaiting {
    fn params(&self) -> &'static [ParamSpec] {
        self.0
    }

    fn set_param(&mut self, _: usize, _: f32) {}

    fn reset(&mut self) {}

    fn process(&mut self, _: &mut [f32], _: &mut [f32]) {}
}
