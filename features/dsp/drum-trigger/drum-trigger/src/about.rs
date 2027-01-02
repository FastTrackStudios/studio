//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "threshold" => "Level a hit must reach to count.",
        "sensitivity" => "How long a hit must last over the threshold to count. Longer misses less than it mistakes.",
        "retrigger" => "The shortest time between two hits.",
        "note" => "The MIDI note each hit plays: 36 is a kick.",
        "vel_min" => "How hard the softest hit plays.",
        "vel_max" => "How hard the hardest hit plays.",
        "listen" => "Plays what it listens to instead of the track. For setting up only.",
        "sc_hpf" => "Takes the low end out of what it listens to. 0 is off.",
        "sc_lpf" => "Takes the top out of what it listens to. 0 is off.",
        "algorithm" => "How hits are found: Peak Env is quickest, the others find softer or busier hits but are later.",
        "vel_curve" => "How a hit's level becomes how hard it plays. Fixed ignores the level.",
        "dynamics" => "How much the hits' levels differ in what is played: 0 all alike, 100 % as played.",
        _ => "",
    }
}
