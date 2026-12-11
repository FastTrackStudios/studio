//! The delay's parameter tree and shared state: `plugin_core::fx::delay`
//! (the plugin runs it with no editor), re-exported for the editor.

pub(crate) use plugin_editor::editor_form::EditorFormParams;
pub(crate) use plugin_core::fx::delay::*;

// `impl EditorFormParams for DelayParams` is plugin-editor's.
