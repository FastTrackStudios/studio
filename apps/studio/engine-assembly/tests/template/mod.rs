//! The golden template over a test's engine, as Session's assembly gives
//! it (`studio_assembly::song_template`): preparing, the guide and colours
//! by name aren't the engine's any more (`song-template`). The methods keep
//! the names the engine's had, so the tests read as they did.

#![allow(dead_code)]

use std::path::Path;

use golden_prepare::GoldenTemplate;
use song_template::{PrepareOptions, PrepareReport, SongTemplate as _, TemplateError};
use studio_engine::Engine;

/// Prepared with the chart beside `opened`, if there's one.
pub fn beside(opened: &Path) -> PrepareOptions {
    PrepareOptions::beside(opened.display().to_string())
}

/// What the engine did itself before: prepare, its guide, its colours.
pub trait Prepares {
    fn template(&self) -> GoldenTemplate;
    fn prepare(&self) -> Result<PrepareReport, TemplateError>;
    fn prepare_with(&self, options: PrepareOptions) -> Result<PrepareReport, TemplateError>;
    fn regenerate_guide(&self) -> Result<usize, TemplateError>;
    fn mute_guide(&self, muted: bool) -> Result<usize, TemplateError>;
}

impl Prepares for Engine {
    fn template(&self) -> GoldenTemplate {
        GoldenTemplate::new(self.project.clone(), self.media.clone())
    }

    fn prepare(&self) -> Result<PrepareReport, TemplateError> {
        self.prepare_with(PrepareOptions::default())
    }

    /// Titled as the engine titled it: its session folder's name.
    fn prepare_with(&self, options: PrepareOptions) -> Result<PrepareReport, TemplateError> {
        self.template().prepare(options.titled(self.song_title()))
    }

    fn regenerate_guide(&self) -> Result<usize, TemplateError> {
        self.template().regenerate_guide()
    }

    fn mute_guide(&self, muted: bool) -> Result<usize, TemplateError> {
        self.template().mute_guide(muted)
    }
}
