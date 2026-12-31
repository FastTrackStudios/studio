//! A Pro Tools session (`.ptx`, `.ptf`, `.pts`) converted to a REAPER project:
//! tracks with their mixer state, colours and folders, regions with their
//! source offsets and fades, every alternate playlist on a fixed lane (the
//! way REAPER keeps takes), markers, the tempo map, and plug-in state through
//! the caller's [`ConvertFx`] ([`plugin_state::convert`] knows the plug-ins
//! that write the same patch in every format). Moved unchanged from `project-conversion`.

mod colour;
mod convert;
mod demo;
mod playlists;
pub mod plugin_state;

#[cfg(test)]
mod folder_tests;

use daw_convert_rpp::ConvertedFx;

use crate::convert::import_protools;

pub use colour::{PT_TRACK_PALETTE, pt_color_to_rgb};
pub use demo::build_demo_playlist_project;

/// Converts one Pro Tools plug-in's state, or `None` when it can't.
pub type ConvertFx<'a> = &'a dyn Fn(&pro_tools::PluginInstanceState) -> Option<ConvertedFx>;

/// Convert a Pro Tools session at `path` to a REAPER `.rpp` string.
///
/// Public so that command-line tools and tests can run the conversion without
/// going through the REAPER plugin entry point.
pub fn protools_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    import_protools(path, None, &|_| None)
}

/// Like [`protools_to_rpp`], but emit audio-file paths relative to
/// `audio_base` instead of the `.ptx`'s own directory. Use this when the
/// `.ptx` is read from one location but the resulting `.rpp` will be opened
/// somewhere else (e.g. converting locally for a session that lives on another
/// machine): pass the session folder as it exists on the target machine.
pub fn protools_to_rpp_with_audio_base(path: &str, audio_base: &str) -> Result<String, Box<dyn std::error::Error>> {
    import_protools(path, Some(audio_base), &|_| None)
}
/// [`protools_to_rpp`], with each plug-in's state converted by `convert_fx` and
/// placed on the track that owned the plug-in; `audio_base` is as in
/// [`protools_to_rpp_with_audio_base`].
pub fn protools_to_rpp_with_fx(
    path: &str,
    audio_base: Option<&str>,
    convert_fx: ConvertFx<'_>,
) -> Result<String, Box<dyn std::error::Error>> {
    import_protools(path, audio_base, convert_fx)
}

#[cfg(test)]
mod tests;
