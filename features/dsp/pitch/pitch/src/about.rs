//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "semitones" => "How far the sound is moved, in whole semitones.",
        "cents" => "Fine tuning on top: 100 cents is a semitone.",
        "algo" => "How it is moved: Spectral suits chords, PSOLA one voice, the last three make octaves only, without delay.",
        "mix" => "How much moved sound against the untouched one.",
        "output" => "Level after it.",
        _ => "",
    }
}
