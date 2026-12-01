// Lint debt, moved with the code: old daw-ui allowed `dead_code` and
// `unused` crate-wide (ArrangePreview computes colours and a row lookup it
// no longer draws). Burn down separately.
#![allow(unused)]

//! The arrangement: the ruler, the marker and region lanes, a lane for
//! every track with its items and its envelope lanes, and the track panel
//! beside them, drawn in REAPER's shape; read from the view model's rows
//! (`timeline-view-model`, built from the project and the timeline) and
//! every click, drag and zoom handed, as a contract action, to the one
//! `execute` it's given.
//!
//! Moved from old Studio's `daw-ui` (`6985ad98f`, `kit/daw-ui/src/components`):
//! the arrangement (`arrangement_view`), the track panel (`tcp`), and the
//! toolbars (`toolbars`). The track panel's strip controls are the mixer's
//! (`mixer-view`), as they were daw-ui's one set. What changed is only
//! where the data comes from and where the edits go.
//!
//! **Not moved yet**: old `daw-view-kit` and `kit/timeline`, the painted
//! (Blitz widget) arrangement's canvas, and `views/arrangement`; see the
//! port's report.

// The kit and the mixer's controls, under the paths this code was written
// against (`crate::art`, `crate::theme`, `crate::theming`, `crate::controls`).
use audio_controls::theming;
use mixer_view::controls;
use strip_art::{art, theme};

pub mod arrangement_view;
pub mod tcp;
pub mod toolbars;

mod prelude {
    pub(crate) use dioxus::prelude::*;
}

pub use arrangement_view::{ArrangePreview, ArrangementView, Renders, Waves};
pub use tcp::{EnvcpRow, TrackPanel, TrackRow};
