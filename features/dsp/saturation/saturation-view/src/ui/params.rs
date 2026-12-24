//! The saturator's parameter tree and shared state: `plugin_core::fx::saturate`
//! (the plugin runs it with no editor), re-exported for the editor.

pub(crate) use plugin_core::fx::saturate::*;
pub(crate) use plugin_editor::editor_form::EditorFormParams;

// `impl EditorFormParams for SatParams` is plugin-editor's.
