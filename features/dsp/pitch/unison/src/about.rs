//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "voices" => "How many detuned copies are added.",
        "detune" => "How far the outermost copies are out of tune, in cents.",
        "spread" => "How far apart the copies sit: 0 in the middle, 100 % at the sides.",
        "delay" => "How late the copies come, each a little later than the one before.",
        "dry" => "Level of the original.",
        "wet" => "Level of the copies.",
        "algo" => "How the copies are moved in pitch.",
        "output" => "Level after it.",
        _ => "",
    }
}
