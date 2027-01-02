//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "type1" => "The microphone the recording is made to sound like.",
        "pattern1" => "That microphone's pattern, from Omni (all round) to Figure-8.",
        "filter1" => "That microphone's low cut.",
        "axis1" => "The angle it is turned away from the singer: 0 is straight on.",
        "dual" => "Uses a second modelled microphone beside the first.",
        "mix" => "Dual: how much of the second microphone: 0 is the first alone.",
        "type2" => "The second microphone.",
        "pattern2" => "The second microphone's pattern.",
        "filter2" => "The second microphone's low cut.",
        "axis2" => "The angle the second is turned away.",
        "align" => "How much nearer or further the second stands.",
        "solo" => "Plays one of the two alone. For setting up only.",
        "proximity" => "The low end of standing close: over 0 more, under 0 less.",
        "output" => "Level after it.",
        "phase" => "Turns the output upside down.",
        "rear_trim" => "Level of the recording's rear capsule, to match the two.",
        "swap" => "The recording's two capsules are the other way round.",
        "source" => "The microphone that was recorded with.",
        "stereo180" => "Puts the front on one side and the back on the other.",
        "link" => "The second microphone's pattern, filter and angle follow the first's.",
        "pan" => "180 stereo: where the sound sits.",
        "width" => "180 stereo: how wide it is: 0 is mono, 100 % as it is.",
        _ => "",
    }
}
