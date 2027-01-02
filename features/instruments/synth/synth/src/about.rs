//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "amp_attack" => "How long a note takes to reach full level.",
        "amp_decay" => "How long it takes from there to the sustain.",
        "amp_sustain" => "Level while the note is held.",
        "amp_release" => "How long it goes on after it is let go.",
        "filter_attack" => "How long the filter's envelope takes to open.",
        "filter_decay" => "How long it takes from there to its sustain.",
        "filter_sustain" => "Where the filter's envelope stays while the note is held.",
        "filter_release" => "How long the filter's envelope takes to shut after the note.",
        "cutoff" => "The highest frequency let through. 20 kHz is open.",
        "resonance" => "How much the cutoff itself is stressed.",
        "env_amt" => "How far the filter's envelope moves the cutoff, and which way.",
        "bend_range" => "How far the pitch wheel bends, either way.",
        "vib_rate" => "Speed of the vibrato.",
        "vib_depth" => "Depth of the vibrato with the mod wheel all the way up.",
        "wave" => "The wave it plays.",
        _ => "",
    }
}
