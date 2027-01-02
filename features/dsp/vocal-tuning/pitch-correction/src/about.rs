//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "key" => "The key the voice is brought to.",
        "scale" => "The scale the voice is brought to.",
        "target" => "Which notes count: the key's, those held on MIDI, or those of the song's chords.",
        "speed" => "How fast a note is pulled in: 0 at once (the hard effect), slower sounds natural.",
        "humanise" => "Leaves held notes looser than short ones.",
        "vibrato" => "How much of the singer's own vibrato is kept.",
        "amount" => "How far a note is pulled towards the right one: 100 % all the way.",
        "formant" => "Makes the voice sound smaller (over 0) or bigger (under 0) without moving its pitch.",
        "voice" => "Who sings: the range it looks for the pitch in.",
        "latency" => "Playback is exact but later; Live is almost at once, for singing through it.",
        "reference" => "What A is tuned to.",
        "mix" => "How much tuned voice against the untouched one.",
        "output" => "Level after it.",
        "note-c" => "C: as the key says, always allowed, or never.",
        "note-cs" => "C sharp: as the key says, always allowed, or never.",
        "note-d" => "D: as the key says, always allowed, or never.",
        "note-ds" => "E flat: as the key says, always allowed, or never.",
        "note-e" => "E: as the key says, always allowed, or never.",
        "note-f" => "F: as the key says, always allowed, or never.",
        "note-fs" => "F sharp: as the key says, always allowed, or never.",
        "note-g" => "G: as the key says, always allowed, or never.",
        "note-gs" => "A flat: as the key says, always allowed, or never.",
        "note-a" => "A: as the key says, always allowed, or never.",
        "note-as" => "B flat: as the key says, always allowed, or never.",
        "note-b" => "B: as the key says, always allowed, or never.",
        _ => "",
    }
}
