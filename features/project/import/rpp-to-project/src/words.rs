//! "Not carried" in words, for the command line to print.

use std::fmt;

use crate::{End, NotCarried, Place, What};

impl fmt::Display for NotCarried {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.what)
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Project => write!(f, "the project"),
            Place::Master => write!(f, "the master"),
            Place::Track { track, name } => write!(f, "track {track} \"{name}\""),
            Place::Item {
                track,
                track_name,
                item,
                at,
            } => write!(f, "track {track} \"{track_name}\", item \"{item}\" at {at} s"),
        }
    }
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            What::PanMode { mode } => write!(f, "pan mode {mode}: panned as stereo balance (mode 3)"),
            What::PanLaw { law } => write!(f, "pan law {law}: panned with a 0 dB law"),
            What::FxContainer { name } => write!(f, "an effect container \"{name}\": left out, its effects with it"),
            What::NoHostFormat { name, effect } => write!(f, "\"{name}\" ({effect}): no host loads its format; left out"),
            What::ParallelFx { name } => write!(f, "\"{name}\" runs in parallel with the effect before it: kept in series"),
            What::AutomationItems { count } => write!(f, "{count} automation items: the envelope's own points are kept, the items left out"),
            What::Envelopes { count } => write!(f, "{count} envelopes of a kind with no target: left out"),
            What::Receives { count } => write!(f, "{count} receives from no track in the file: left out"),
            What::Feedback { count } => write!(f, "{count} sends that would feed back or are out of range: left out"),
            What::Frozen => write!(f, "frozen: its items play, not the freeze"),
            What::GainClamped { gain } => write!(f, "gain {gain}: held at 4"),
            What::ItemsOutsideTracks { count } => write!(f, "{count} items outside any track: left out"),
            What::TakeColor => write!(f, "a take's own colour: left out (the item's colour is kept)"),
            What::PooledMidi => write!(f, "pooled MIDI: each item keeps its own copy, so editing one no longer edits the others"),
            What::NoAudio { source } => write!(f, "no audio to play ({source}): left out"),
            What::VideoSound => write!(f, "a video item: its picture is carried, its sound isn't yet"),
            What::Undecoded { format } => write!(f, "{format} media: kept, but silent until the store decodes it"),
            What::TakeRate { rate } => write!(f, "a take at rate {rate}: plays at its item's rate"),
            What::Takes { count } => write!(f, "{count} takes of a MIDI or video item: only the playing one is kept"),
            What::SeveralLanesPlay { count } => write!(f, "{count} lanes play at once: only the first is chosen"),
            What::PlayRate { rate } => write!(f, "play rate {rate}: kept, but silent until stretching is built"),
            What::Pitch { semitones } => write!(f, "pitch {semitones} semitones: kept, but not shifted until pitch shifting is built"),
            What::FadeShape { end, shape } => {
                let end = match end {
                    End::In => "in",
                    End::Out => "out",
                };
                write!(f, "a {shape} fade {end}: kept, but faded in a straight line until shapes are built")
            }
            What::TakePan { pan } => write!(f, "take pan {pan}: played centred"),
            What::ChannelMode { mode } => write!(f, "channel mode {mode}: played as normal"),
            What::LoopSource => write!(f, "loop source: kept, but silent past its source's end until looping is built"),
            What::StretchMarkers { count } => write!(f, "{count} stretch markers: kept, but not followed until stretching is built"),
            What::BeforeItsSource { seconds } => {
                write!(f, "starts {seconds} s before its source: trimmed to it, and its fade in shortened as much")
            }
            What::Unplayable { length } => write!(f, "length {length} s, or its offset, rate or fades: no item can be that; left out"),
        }
    }
}
