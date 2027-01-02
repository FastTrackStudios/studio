//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "threshold" => "Level that opens the gate. Under it, the sound is turned down.",
        "reduction" => "Drum style: level of the sound while the gate is shut. -80 is all but silent.",
        "length" => "Drum style: how long it takes to shut after a hit.",
        "mode" => "Drum style: the drum it is tuned for (how far it looks ahead and what it listens to).",
        "debleed" => "Drum style: how much of the other drums' top end is taken out of the tail. Under 0 is gentler, over 0 stronger.",
        "ghost" => "Drum style: opens 20 dB earlier, so quiet hits come through.",
        "output" => "Drum style: level after the gate.",
        "style" => "Classic is an ordinary gate; Drum is made for close drum microphones. Each reads its own settings.",
        "key" => "Classic style: what opens it, this track (Input) or the key another track sends (Sidechain).",
        "attack" => "Classic style: how fast it opens.",
        "hold" => "Classic style: how long it stays open after the sound drops under the threshold.",
        "release" => "Classic style: how fast it shuts.",
        "range" => "Classic style: how far it turns the sound down when shut.",
        "hysteresis" => "Classic style: how far under the threshold the sound must fall before it shuts. Stops chattering.",
        "sidechain" => "Drum style: opened by the key another track sends instead of this track.",
        _ => "",
    }
}
