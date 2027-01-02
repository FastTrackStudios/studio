//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "gain" => "Level of the instrument.",
        "pan" => "Where it sits: -1 left, 1 right.",
        "tune" => "Moves every note, in semitones.",
        "fine_tune" => "Fine tuning on top: 1 is a semitone.",
        "envelope" => "Uses the library's own attack and release, or the two set here.",
        "attack" => "How slowly a note comes in from the one before it, while envelope is Set.",
        "release" => "How long a note goes on after it is let go, while envelope is Set.",
        _ => "",
    }
}
