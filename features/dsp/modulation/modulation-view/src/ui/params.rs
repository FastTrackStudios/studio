//! The modulation's parameter tree and shared state: `plugin_core::fx::modulation`
//! (the plugin runs it with no editor), re-exported for the editor.

pub(crate) use plugin_core::fx::modulation::*;
pub(crate) use plugin_editor::editor_form::EditorFormParams;

// `impl EditorFormParams for ModParams` is plugin-editor's.
