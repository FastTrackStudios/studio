#![allow(
    // Ported as they were: clippy -D warnings flags style here that the old code carried as warnings.
    clippy::if_same_then_else,
    clippy::too_many_arguments,
    clippy::vec_init_then_push,
)]
// Lint debt: workspace flipped dead_code/unused to warn (task cleanup);
// this crate predates that — burn down separately.
#![allow(dead_code, unused)]

//! Engraver: chart layout, rendering and export for Keyflow.
//!
//! Layout and SVG export are the `svg` tier; `paint` draws into any
//! `anyrender::PaintScene`; `wgpu` is the live GPU renderer; `pdf` the PDF
//! export. Score import/export (MusicXML, Finale, multi-page parts) and
//! reading engraved music out of vector PDFs are in `finale-import`.

// region:    --- Keyflow Implementation Aliases

pub(crate) mod ast {
    // Facade glob re-export; consumed transitively as `crate::ast::*`.
    // `allow` keeps `cargo fix` from pruning it (rustc can't see the
    // glob's downstream uses).
    #[allow(unused_imports)]
    pub(crate) use chord_chart::syntax::ast::*;
}
pub(crate) mod chart {
    pub(crate) use chord_chart::chart::*;
}
pub(crate) mod chord {
    pub(crate) use chord_chart::chord::*;
}
pub(crate) mod core {
    pub(crate) use chord_chart::core::*;
}
pub(crate) mod key {
    pub(crate) use chord_chart::key::*;
}
pub(crate) mod metadata {
    #[allow(unused_imports)]
    pub(crate) use chord_chart::metadata::*;
}
pub(crate) mod parsing {
    #[allow(unused_imports)]
    pub(crate) use chord_chart::syntax::parsing::*;
}
pub(crate) mod primitives {
    pub(crate) use chord_chart::primitives::*;
}
pub(crate) mod sections {
    pub(crate) use chord_chart::sections::*;
}
pub(crate) mod time {
    pub(crate) use chord_chart::time::*;
}

pub(crate) use chord_chart::*;

// endregion: --- Keyflow Implementation Aliases

// region:    --- Modules

#[cfg(feature = "svg")]
pub mod engraver;

#[cfg(feature = "svg")]
pub mod api;

// endregion: --- Modules

// region:    --- Re-exports

// The engine's modules at the root: `engraver::layout`, `engraver::export`, …
#[cfg(feature = "svg")]
pub use engraver::*;

#[cfg(feature = "svg")]
pub use api::prelude as api_prelude;

#[cfg(feature = "svg")]
pub use engraver::error::{Error, Result};
#[cfg(feature = "svg")]
pub use engraver::style::{MStyle, Sid, StyleValue};
#[cfg(feature = "svg")]
pub use engraver::{export, fonts, interaction, layout, model, notation, quantize, scene, style};
// The GPU renderer (wgpu/vello) is only available with the `wgpu` feature;
// the `svg` feature provides layout + SVG export without it. `paint` is the
// middle tier: the scene/cursor painters and `ChartView`, on any
// `anyrender::PaintScene` — no wgpu pipeline.
#[cfg(feature = "paint")]
pub use engraver::renderer;

// endregion: --- Re-exports

#[cfg(test)]
mod tests;
