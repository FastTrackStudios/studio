//! The listening service's promises, kept by the engine.

use crate::support;

use render_engine::RenderEngine;
use track::TrackId;

fn engine(tracks: Vec<TrackId>) -> RenderEngine {
    RenderEngine::new(support::Tones::silent(&tracks))
}

render_conformance::suite!(engine);
