//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "in_gain" => "Level into the limiter: more makes the result louder and denser.",
        "ceiling" => "The highest level that comes out.",
        "release" => "How fast it recovers after a peak.",
        "character" => "How the last peaks are caught: 0 a clean clip, 100 % rounded off.",
        "true_peak" => "Holds the ceiling between the samples too, as streaming services measure it. Adds a very short delay.",
        "match" => "Turns the output down by what the input was turned up, to compare at the same loudness.",
        "width" => "Stereo width: 0 is mono, 100 % as it came, 200 % wider.",
        "mono_bass" => "Everything under this is made mono. 0 is off.",
        _ => "",
    }
}
