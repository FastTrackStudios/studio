//! Where a recorded performance plays once its events are moved: the
//! placement (pieces of the recording, cut only where a shift changes, gaps
//! filled by natural audio before any stretch), the per-seam choice between
//! slip and stretch for a hand's moves (`hybrid`), and the offline render of
//! a plan for checking (`render`).
//!
//! Ported as it was from old Studio's `rhythm-editing` crate
//! (`crates/studio-engine/analysis/rhythm-editing` at `6985ad98f`; its
//! `plan` module went to `edit-plan-dsp`). The wire types are the `editing`
//! contract's (`editing::placement`), the old `daw-edit` 0.3.2 ones.
//! Nothing here knows what the material is: an event is a time, a shift and
//! (in `hybrid`) a class label that is only compared.

pub mod hybrid;
pub mod placement;
pub mod render;

pub use hybrid::{
    AudioSegment, EditStrategy, HitEditMode, HitMove, HybridPlan, HybridPolicy, PlanAudit, RecordedHit, SegmentKind, plan_hybrid,
    quantize_to_grid,
};
pub use placement::{place, place_within};

#[cfg(test)]
mod plain;
