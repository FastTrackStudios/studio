//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "focus" => "The low note it works on, while key is Frequency.",
        "harmonics" => "How many overtones of that note are added, so it is heard on small speakers.",
        "boost" => "How much of the low note itself is added.",
        "mono" => "How far the low end is made mono: 100 % is all of it.",
        "range" => "How many octaves above the focus it works on.",
        "slope" => "How steep the edge of that range is, per octave.",
        "pre_delay" => "Delays what is added, so the original attack stays clear.",
        "oversampling" => "Runs at a higher rate for less aliasing, at more processor load.",
        "solo" => "Plays only what is added. For setting up only.",
        "key" => "Where the focus comes from: focus, note, or the lowest MIDI note played.",
        "note" => "The note it works on, while key is Note.",
        "input" => "Level into it. -96 is silent.",
        "output" => "Level out of it. -96 is silent.",
        "power" => "Off passes the sound through untouched.",
        "bypass" => "The host's own bypass: on passes the sound through untouched.",
        _ => "",
    }
}
