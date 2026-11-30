//! The comp's parameter tree and shared state: `plugin_core::fx::comp`
//! (the plugin runs it with no editor), re-exported for the editor.

pub(crate) use plugin_editor::editor_form::EditorFormParams;
pub(crate) use plugin_core::fx::comp::*;

// `impl EditorFormParams for CompParams` is plugin-editor's (`fx-comp`).
