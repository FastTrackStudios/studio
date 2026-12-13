/// A Pro Tools plug-in's state as a REAPER FX block: what `daw-reaper`'s
/// `plugin_bridge::convert` returns.
#[derive(Debug, Clone)]
pub struct ConvertedFx {
    /// The complete raw `<VST …> … >` block (header line + base64 chunk lines).
    pub raw_block: String,
    /// Preset name for the `PRESETNAME` line.
    pub preset_name: String,
}
