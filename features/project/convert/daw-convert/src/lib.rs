//! Another DAW's project converted to a REAPER project, chosen by the file's
//! extension: [`file::convert`] for file in, file out, [`convert_to_rpp`] for
//! the `.rpp` text.
//!
//! One crate per source DAW does the mapping; this crate only picks which:
//!
//! | Input | Crate |
//! |---|---|
//! | `.als` (Ableton Live) | `daw-convert-ableton` |
//! | `.ptx`, `.ptf`, `.pts` (Pro Tools) | `daw-convert-protools` |
//! | `.logicx` (Logic Pro) | `daw-convert-logic` |
//! | `.aaf`, `.dawproject` | `daw-convert-interchange` |
//!
//! What they share (colours, GUIDs, takes on fixed lanes) is in
//! `daw-convert-rpp`. Each input format is a feature, all on by default.
//!
//! This is what `project-conversion` was, split by source DAW, with the same
//! entry points.

pub mod file;

/// A plug-in's state as a REAPER FX block, as the caller's [`ConvertFx`] returns it.
pub type ConvertedFx = daw_convert_rpp::ConvertedFx;

/// Converts one Pro Tools plug-in's state, or `None` when it can't.
#[cfg(feature = "protools")]
pub type ConvertFx<'a> = daw_convert_protools::ConvertFx<'a>;
/// Converts one Pro Tools plug-in's state (no Pro Tools support compiled in).
#[cfg(not(feature = "protools"))]
pub type ConvertFx<'a> = &'a dyn Fn(&()) -> Option<ConvertedFx>;

/// Convert any supported project file to REAPER RPP text, dispatching on the
/// file extension. Supported inputs: Pro Tools (`.ptx`/`.ptf`/`.pts`),
/// Ableton (`.als`), Logic Pro (`.logicx`), AAF (`.aaf`), and dawproject (`.dawproject`).
///
/// This is the shared entry point behind both the REAPER import hook and the
/// public [`file::convert`] file API.
pub fn convert_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    #[cfg(feature = "protools")]
    return convert_to_rpp_with_fx(path, &daw_convert_protools::plugin_state::convert);
    #[cfg(not(feature = "protools"))]
    convert_to_rpp_with_fx(path, &|_| None)
}

/// [`convert_to_rpp`], with Pro Tools plug-in state converted by `convert_fx`
/// and placed on the track that owned the plug-in.
pub fn convert_to_rpp_with_fx(path: &str, convert_fx: ConvertFx<'_>) -> Result<String, Box<dyn std::error::Error>> {
    #[cfg(not(feature = "protools"))]
    let _ = convert_fx;
    let lower = path.to_lowercase();
    // Each arm dispatches to its importer when that format's feature is
    // compiled in, and otherwise returns a clear "not compiled in" error
    // (REAPER won't offer the extension at all — see `supported_extensions` —
    // but the public conversion API can still be called with any path).
    if lower.ends_with(".als") {
        #[cfg(feature = "ableton")]
        return daw_convert_ableton::ableton_to_rpp(path);
        #[cfg(not(feature = "ableton"))]
        return Err(format!("Ableton (.als) support not compiled in (enable the `ableton` feature): {path}").into());
    }
    if lower.ends_with(".ptx") || lower.ends_with(".ptf") || lower.ends_with(".pts") {
        #[cfg(feature = "protools")]
        return daw_convert_protools::protools_to_rpp_with_fx(path, None, convert_fx);
        #[cfg(not(feature = "protools"))]
        return Err(format!("Pro Tools (.ptx/.ptf/.pts) support not compiled in (enable the `protools` feature): {path}").into());
    }
    // A `.logicx` is a folder, so a path may come with its trailing slash.
    if lower.trim_end_matches('/').ends_with(".logicx") {
        #[cfg(feature = "logic")]
        return daw_convert_logic::logic_to_rpp(path.trim_end_matches('/'));
        #[cfg(not(feature = "logic"))]
        return Err(format!("Logic Pro (.logicx) support not compiled in (enable the `logic` feature): {path}").into());
    }
    if lower.ends_with(".aaf") {
        #[cfg(feature = "aaf")]
        return daw_convert_interchange::aaf_to_rpp(path);
        #[cfg(not(feature = "aaf"))]
        return Err(format!("AAF (.aaf) support not compiled in (enable the `aaf` feature): {path}").into());
    }
    if lower.ends_with(".dawproject") {
        #[cfg(feature = "dawproject")]
        return daw_convert_interchange::dawproject_to_rpp(path);
        #[cfg(not(feature = "dawproject"))]
        return Err(format!("DAWproject (.dawproject) support not compiled in (enable the `dawproject` feature): {path}").into());
    }
    Err(format!("Unsupported input format: {path}").into())
}

/// What converting `path` only follows and doesn't carry as it is, a line
/// for each; none when all of it comes over, or its format doesn't say.
///
/// # Errors
///
/// The project can't be read.
pub fn conversion_notes(path: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    #[cfg(feature = "ableton")]
    if path.to_lowercase().ends_with(".als") {
        return daw_convert_ableton::ableton_notes(path);
    }
    let _ = path;
    Ok(Vec::new())
}

/// Convert a Pro Tools session at `path` to a REAPER `.rpp` string.
///
/// Public so that command-line tools and tests can run the conversion without
/// going through the REAPER plugin entry point.
#[cfg(feature = "protools")]
pub fn protools_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    daw_convert_protools::protools_to_rpp(path)
}

/// Like [`protools_to_rpp`], but emit audio-file paths relative to
/// `audio_base` instead of the `.ptx`'s own directory: pass the session
/// folder as it exists on the machine that will open the `.rpp`.
#[cfg(feature = "protools")]
pub fn protools_to_rpp_with_audio_base(path: &str, audio_base: &str) -> Result<String, Box<dyn std::error::Error>> {
    daw_convert_protools::protools_to_rpp_with_audio_base(path, audio_base)
}

/// Convert a Logic Pro project (a `.logicx` bundle) at `path` to a REAPER `.rpp` string.
#[cfg(feature = "logic")]
pub fn logic_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    daw_convert_logic::logic_to_rpp(path)
}

/// Like [`logic_to_rpp`], but name every audio file under `audio_base`: pass the
/// project folder as it exists on the machine that will open the `.rpp`.
#[cfg(feature = "logic")]
pub fn logic_to_rpp_with_audio_base(path: &str, audio_base: &str) -> Result<String, Box<dyn std::error::Error>> {
    daw_convert_logic::logic_to_rpp_with_audio_base(path, audio_base)
}

#[cfg(test)]
mod tests;
