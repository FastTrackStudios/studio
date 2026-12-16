//! The listening service's promises, kept by the engine.

use super::support;

use crate::RenderEngine;
use track::TrackId;

fn engine(tracks: Vec<TrackId>) -> RenderEngine {
    RenderEngine::new(support::Tones::silent(&tracks))
}

render_conformance::suite!(engine);
