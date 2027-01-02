//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "attack" => "How much louder or softer the start of each hit is made.",
        "sustain" => "How much louder or softer what rings after each hit is made.",
        "attack_time" => "How much of a hit counts as its start.",
        "sustain_time" => "How much of what follows counts as its ring.",
        "key_window" => "When the hits come from a key: how long after each it goes on shaping.",
        "output" => "Level after the shaping.",
        _ => "",
    }
}
