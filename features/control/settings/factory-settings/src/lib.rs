//! What Studio ships as its settings, compiled in, and a person's own over
//! them: the factory's keymap first (`keymaps/studio/`, one file a
//! section, in Studio's own commands: `command.toggle_mixer`), its mouse
//! map beside it. A person's keymap files (every `.styx` section in their
//! Keymaps folder, `studio-config`'s `keymaps`) are read after the
//! factory's, so a key they bind is theirs; deleting them is the factory
//! reset.

pub mod keymaps;
pub mod reaper;
pub mod reaper_mouse;
