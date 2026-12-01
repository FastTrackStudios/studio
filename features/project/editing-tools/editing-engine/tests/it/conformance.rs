//! The editing contract's promises, kept by the engine.

use crate::support;

use editing_engine::EditingEngine;

fn engine() -> EditingEngine {
    EditingEngine::new(support::Memory::with([]))
}

editing_conformance::suite!(engine);
