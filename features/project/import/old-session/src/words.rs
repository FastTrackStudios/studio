//! What each [`What`] means for the song, in a sentence, and where each
//! [`Place`] is: what the open report says.

use std::fmt;

use crate::{NotCarried, Place, What};

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Project => write!(f, "the session"),
            Place::Master => write!(f, "the master"),
            Place::Track { track, name } => write!(f, "track {track} ({name})"),
            Place::Item {
                track,
                track_name,
                item,
                at,
            } => write!(f, "item {item:?} on track {track} ({track_name}) at {at:.3} s"),
        }
    }
}

impl fmt::Display for NotCarried {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.what)
    }
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            What::History { steps } => write!(f, "its undo history ({steps} steps): the new session starts from opening it"),
            What::Branches { names } => write!(f, "its other branches ({}): only `main` is opened", names.join(", ")),
            What::OldSchema { schema } => write!(
                f,
                "written at schema {schema}: what that schema lacks opens at the engine's defaults"
            ),
            What::SessionDocument {
                lanes,
                items,
                rulers,
                extensions,
            } => write!(
                f,
                "the session document's own {lanes} lanes, {items} items and {rulers} rulers, and its extensions' state ({})",
                if extensions.is_empty() {
                    "none".to_owned()
                } else {
                    extensions.join(", ")
                }
            ),
            What::TakeMarkers { count } => write!(f, "{count} take markers outside playable lanes or with extra hit or note data"),
            What::ExtState { sections } => write!(f, "state extensions wrote, too large to keep ({})", sections.join(", ")),
            What::RulerLanes { count } => write!(f, "{count} named ruler lanes: markers and regions keep their lane's number"),
            What::AutomationOverride { mode } => write!(f, "the global automation override ({mode})"),
            What::MonitoringFx { count } => write!(f, "{count} monitoring effects"),
            What::MediaBay => write!(f, "the media bay's state"),
            What::PlayRate { rate } => write!(f, "a play rate of {rate}: it plays at 1"),
            What::RecordMode { mode } => write!(f, "the record mode {mode}: recording is normal"),
            What::TrackChannels { channels } => write!(f, "{channels} channels: the track is stereo"),
            What::AutomationMode { mode } => write!(f, "the automation mode {mode}: it reads"),
            What::RecordInput { input } => write!(f, "the record input {input}: none is set"),
            What::NoHostFormat { name, effect } => write!(f, "{name} ({effect}): no host loads it, so it and its envelopes are left out"),
            What::StateMissing { name } => write!(f, "{name}'s saved state, which the store doesn't hold: it opens at its defaults"),
            What::EffectConfig { name, count } => write!(f, "{name}'s {count} named config values"),
            What::AutomationItems { count } => write!(f, "{count} automation items: the envelope's own points are kept"),
            What::Envelope { key } => write!(f, "the envelope {key}: nothing in the project is its target"),
            What::SendNowhere { count } => write!(f, "{count} sends to a track that isn't in the session"),
            What::Feedback { count } => write!(f, "{count} sends the routing refuses (feedback, or out of range)"),
            What::GainClamped { gain } => write!(f, "a gain of {gain}: held at the most there is"),
            What::ItemsOutsideTracks { count } => write!(f, "{count} items on a track that isn't in the session"),
            What::NoAudio { source } => write!(f, "nothing to play ({source}): left out"),
            What::MissingSource => write!(f, "missing recording or events, kept as a silent item"),
            What::VideoSound => write!(f, "a video item's sound, which the media store can't decode yet"),
            What::Takes { count } => write!(f, "{count} takes: only the playing one is kept"),
            What::TakeNotAudio { take } => write!(f, "the take {take:?} isn't audio: its lane plays nothing"),
            What::TakeColor => write!(f, "a take's own colour"),
            What::TakeVolume { points } => write!(f, "a take volume envelope of {points} points"),
            What::TakeEnvelopes { kinds } => write!(f, "take envelopes ({})", kinds.join(", ")),
            What::StretchMode { mode } => write!(f, "stretch algorithm {mode}: the project's is used"),
            What::AutoStretch => write!(f, "its content stretched with the tempo"),
            What::StartOffset { seconds } => write!(f, "the item's own start offset of {seconds} s"),
            What::ChannelMode { mode } => write!(f, "channel mode {mode}: it plays its channels as they are"),
            What::MidiEvents { count } => write!(f, "{count} MIDI events other than notes and channel messages"),
            What::Unplayable { length } => write!(f, "an item of {length} s that can't be one: left out"),
            What::SeveralLanesPlay { count } => write!(f, "{count} fixed lanes play: the first is chosen"),
            What::StyxEdits => write!(f, "the folder's edits after it was made: the REAPER project opens as it was made"),
            What::Reaper { reaper } => write!(f, "{reaper}"),
        }
    }
}
