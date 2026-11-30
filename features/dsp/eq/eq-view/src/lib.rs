//! The EQ's face (old Studio's `plugin-ui` `eq::ui` and `eq::analyzer::ui`,
//! moved as is): the spectrum analyser's painters, and behind its features
//! the graph, the panels and the plug-in editor.

pub mod analyzer;
#[cfg(feature = "eq-ui")]
pub mod ui;
