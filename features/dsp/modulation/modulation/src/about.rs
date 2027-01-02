//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "profile" => "The circuit it models: chorus, flanger, phaser, vibrato, tremolo or wah. Read while circuit_added is 0.",
        "rate" => "How fast it moves, while rate_sync is off. Stored as a place from 0 to 1 between 0.05 and 20 Hz.",
        "depth" => "How far it moves.",
        "mix" => "How much moved sound against the untouched one.",
        "output" => "Level after it.",
        "knoba" => "The chosen circuit's own first knob: 50 % as designed.",
        "knobb" => "The chosen circuit's own second knob: 50 % as designed.",
        "knobc" => "The chosen circuit's own third knob: 50 % as designed.",
        "knobd" => "The chosen circuit's own fourth knob: 50 % as designed.",
        "rate_sync" => "The rate follows the tempo (rate_div).",
        "rate_div" => "Length of one turn as a note value, while rate_sync is on.",
        "circuit_added" => "Which of the circuits added later plays instead of profile's, counted from 1. 0 uses profile.",
        _ => "",
    }
}
