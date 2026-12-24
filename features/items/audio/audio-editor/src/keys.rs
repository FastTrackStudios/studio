//! What a key does in the editor, by the name a keymap calls it.

/// One thing a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioKey {
    ZoomIn,
    ZoomOut,
    LanesTaller,
    LanesShorter,
    WavesTaller,
    WavesShorter,
    FitAll,
    FitSelection,
    /// The edit on show, or the recording under it.
    SwitchSides,
}

impl AudioKey {
    pub const ALL: [AudioKey; 9] = [
        AudioKey::ZoomIn,
        AudioKey::ZoomOut,
        AudioKey::LanesTaller,
        AudioKey::LanesShorter,
        AudioKey::WavesTaller,
        AudioKey::WavesShorter,
        AudioKey::FitAll,
        AudioKey::FitSelection,
        AudioKey::SwitchSides,
    ];

    /// As a keymap calls it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            AudioKey::ZoomIn => "audio_editor.zoom_in",
            AudioKey::ZoomOut => "audio_editor.zoom_out",
            AudioKey::LanesTaller => "audio_editor.lanes_taller",
            AudioKey::LanesShorter => "audio_editor.lanes_shorter",
            AudioKey::WavesTaller => "audio_editor.waves_taller",
            AudioKey::WavesShorter => "audio_editor.waves_shorter",
            AudioKey::FitAll => "audio_editor.fit_all",
            AudioKey::FitSelection => "audio_editor.fit_selection",
            AudioKey::SwitchSides => "audio_editor.switch_sides",
        }
    }

    /// The key a keymap's call names, if it's one of these.
    #[must_use]
    pub fn named(name: &str) -> Option<AudioKey> {
        AudioKey::ALL.into_iter().find(|key| key.name() == name)
    }
}
