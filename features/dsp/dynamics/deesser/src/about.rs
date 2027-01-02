//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "threshold" => "Level of the harsh sound above which it is turned down.",
        "range" => "The most it is turned down.",
        "hp" => "Lowest frequency it listens to.",
        "lp" => "Highest frequency it listens to.",
        "split" => "Split-band: everything above this is turned down, the rest is left alone.",
        "lookahead" => "How far ahead it hears, to catch an S as it starts. Delays the track by that much; the song makes up for it.",
        "link" => "How much both sides are turned down together: 100 % keeps the stereo image still.",
        "mode" => "How it finds harshness: made for one voice, or for anything.",
        "band" => "Whether all of the sound is turned down (Wide-band) or only what is above the split.",
        "channel" => "Which part of the stereo sound it works on.",
        "key" => "What it listens to: itself (Internal), or the key another track sends (External).",
        "monitor" => {
            "What is heard: the result (Output), what it listens to (Detection), or what it takes away (Listen). For setting up only."
        }
        "oversampling" => "Runs the split at a higher rate, at more processor load.",
        "output" => "Level after the de-esser.",
        _ => "",
    }
}
