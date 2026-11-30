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
            What::Tempo {
                bpm,
                numerator,
                denominator,
            } => write!(f, "tempo {bpm} bpm in {numerator}/{denominator}: the project has no tempo map yet"),
            What::TempoChanges { count } => write!(f, "{count} tempo or meter changes: not held"),
            What::Markers { count } => write!(f, "{count} markers: not held"),
            What::Regions { count } => write!(f, "{count} regions: not held"),
            What::PanMode { mode } => write!(f, "pan mode {mode}: panned as stereo balance (mode 3)"),
            What::PanLaw { law } => write!(f, "pan law {law}: panned with a 0 dB law"),
            What::MasterVolume { gain, pan } => write!(f, "volume {gain}, pan {pan}: the master plays at unity"),
            What::MasterMuted => write!(f, "muted: the master plays"),
            What::Fx { count, bypassed } => write!(f, "{count} effects ({bypassed} bypassed): played dry"),
            What::Envelopes { count } => write!(f, "{count} envelopes: not followed"),
            What::Receives { count } => write!(f, "{count} receives: not routed"),
            What::NoParentSend => write!(f, "doesn't send to its parent: plays into the mix here"),
            What::PolarityInverted => write!(f, "polarity inverted: played as it is"),
            What::Frozen => write!(f, "frozen: its items play, not the freeze"),
            What::FixedLanes => write!(f, "fixed lanes: every lane's items play"),
            What::FolderMix => write!(f, "a folder's volume, pan, mute or solo: reaches the folder track only, not its tracks"),
            What::GainClamped { gain } => write!(f, "gain {gain}: held at 4"),
            What::ItemsOutsideTracks { count } => write!(f, "{count} items outside any track: left out"),
            What::Midi => write!(f, "a MIDI item: left out"),
            What::NoAudio { source } => write!(f, "no audio to play ({source}): left out"),
            What::Undecoded { format } => write!(f, "{format} media: kept, but silent until the store decodes it"),
            What::Takes { count } => write!(f, "{count} takes: only the playing one is kept"),
            What::PlayRate { rate } => write!(f, "play rate {rate}: kept, but silent until stretching is built"),
            What::Pitch { semitones } => write!(f, "pitch {semitones} semitones: not shifted"),
            What::FadeShape { end, shape } => {
                let end = match end {
                    End::In => "in",
                    End::Out => "out",
                };
                write!(f, "a {shape} fade {end}: faded in a straight line")
            }
            What::TakePan { pan } => write!(f, "take pan {pan}: played centred"),
            What::ChannelMode { mode } => write!(f, "channel mode {mode}: played as normal"),
            What::LoopSource => write!(f, "loop source: silent past its source's end instead of repeating"),
            What::StretchMarkers { count } => write!(f, "{count} stretch markers: not followed"),
            What::BeforeItsSource { seconds } => {
                write!(f, "starts {seconds} s before its source: trimmed to it, and its fade in shortened as much")
            }
            What::Unplayable { length } => write!(f, "length {length} s, or its offset, rate or fades: no item can be that; left out"),
        }
    }
}
