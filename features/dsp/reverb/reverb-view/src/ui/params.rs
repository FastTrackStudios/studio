//! The reverb's parameter tree and shared state: `plugin_core::fx::reverb`
//! (the plugin runs it with no editor), re-exported for the editor.

pub(crate) use plugin_core::fx::reverb::*;
pub(crate) use plugin_editor::editor_form::EditorFormParams;

// `impl EditorFormParams for ReverbParams` is plugin-editor's.
