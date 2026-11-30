//! The edit planner: where every played event of an edit group should go,
//! with why and how sure, the events that are no event of their own, the
//! ones that ride another, and the few a person should look at (the
//! `daw.edit` wire's `PLAN`). Ported from old Studio's built-in drum
//! planner (`rhythm-editing/src/plan.rs`, `engine-edit/src/drum_plan.rs`
//! at `6985ad98f`); what it knew of drums is [`preset::PlanPreset`]'s data.
//!
//! - [`plan::plan`]: the planner, a pure function of the request and preset.
//! - [`request`]: building a request from what the host reads, and the
//!   compact answer.
//! - [`note_map`]: the written part's note numbers learned onto classes.

pub mod note_map;
pub mod plan;
pub mod preset;
pub mod request;
