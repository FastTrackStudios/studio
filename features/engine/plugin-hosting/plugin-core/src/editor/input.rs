//! The plug-in's own bindings, provided to its editor: its keymap and mouse
//! map (`plugin_input`), with the changes kept in its settings folder, as a
//! context every control and screen below reads (`fts_audio_ui::gesture`
//! does).

use dioxus::prelude::*;
use plugin_input::{Offered, PluginInput, SharedInput, saved};

/// The plug-in's bindings for everything below: those already provided
/// above, else `offered()` with the changes kept for it. Called once at an
/// editor's root; a root that ships its own actions (the EQ's) calls it
/// before the shared chrome, which then finds them.
pub fn use_plugin_input(offered: impl FnOnce() -> Offered) -> SharedInput {
    let above = try_use_context::<SharedInput>();
    use_hook(move || match above {
        Some(input) => input,
        None => provide_context(load(offered())),
    })
}

/// `offered` with the changes kept for it. A file that can't be read is
/// the factory's bindings, and says so once.
fn load(offered: Offered) -> SharedInput {
    let (changes, unread) = saved::load(&offered.plugin);
    if let Some(error) = unread {
        tracing::warn!(plugin = %offered.plugin, %error, "plug-in bindings unread: using the factory's");
    }
    SharedInput::new(PluginInput::new(offered, changes))
}
