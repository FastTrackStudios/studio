//! "Not carried" in words, for the command line to print.

use std::fmt;

use crate::{NotCarried, Place, What};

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
            What::FxContainer { name, channels } => write!(
                f,
                "effect container \"{name}\" routes {channels} channels: its effects play in the chain, in order, on the first two (channels 3 and up reach only sidechains)"
            ),
            What::NoHostFormat { name, effect } => write!(f, "\"{name}\" ({effect}): no host loads its format; left out"),
            What::DeltaSolo { name } => write!(f, "\"{name}\" plays only what it changes: here all of its sound is heard"),
            What::KnobAutomation { name, knob } => write!(f, "\"{name}\"'s {knob} knob has an envelope: it stays where it's set"),
            What::ParallelFx { name } => write!(f, "\"{name}\" runs in parallel with the effect before it: kept in series"),
            What::FadeCurve { shape, curve } => write!(
                f,
                "a {shape:?} fade bent by curve {curve}: played unbent (that shape's curve isn't measured yet)"
            ),
            What::ParameterModulation { effect, parameter, kind } => write!(
                f,
                "\"{effect}\"'s parameter {parameter} is modulated by {kind}: it plays unmodulated"
            ),
            What::AutomationItems { count } => write!(
                f,
                "{count} automation items: the envelope's own points are kept, the items left out"
            ),
            What::Envelopes { count } => write!(f, "{count} envelopes of a kind with no target: left out"),
            What::Receives { count } => write!(f, "{count} receives from no track in the file: left out"),
            What::Feedback { count } => write!(f, "{count} sends that would feed back or are out of range: left out"),
            What::Frozen => write!(f, "frozen: its items play, not the freeze"),
            What::GainClamped { gain } => write!(f, "gain {gain}: held at {}", audio_item::MAX_GAIN),
            What::ItemsOutsideTracks { count } => write!(f, "{count} items outside any track: left out"),
            What::TakeEffects { names } => write!(f, "effects on a take ({}): it plays without them", names.join(", ")),
            What::RecoveredLength { length } => write!(
                f,
                "negative length {length} s: kept muted at its original position with a positive length"
            ),
            What::ShadowedCompItem => write!(
                f,
                "Two comp links start together. The longer copy is muted as in REAPER. Unmute to hear it."
            ),
            What::NativeClick => write!(f, "CLICK: beats follow the project, played with the built-in click sound"),
            What::TakeMarkers { count, kept: true } => write!(f, "take markers ({count}): positions and lengths kept"),
            What::TakeMarkers { count, kept: false } => write!(
                f,
                "take markers or ratings ({count}): left out, as the item is on no lane, or this take is the one playing of several"
            ),
            What::ContainerWet { name, wet } => {
                write!(
                    f,
                    "container \"{name}\" is {:.0}% wet, or solos its delta: its effects play in full",
                    wet * 100.0
                )
            }
            What::Unread { part } => write!(f, "couldn't be read, left out: {part}"),
            What::PlayOffset { by, samples } => write!(
                f,
                "its media plays {by} {} later in REAPER: played on time here",
                if *samples { "samples" } else { "s" }
            ),
            What::ProjectRate { rate } => write!(f, "REAPER plays it at rate {rate}: played at 1 here"),
            What::NoAudio { source } => write!(f, "no audio to play ({source}): left out"),
            What::VideoSound => write!(f, "a video item: its picture is carried, its sound isn't yet"),
            What::Undecoded { format } => write!(f, "{format} media: kept, but silent until the store decodes it"),
            What::TakeRate { rate } => write!(f, "a take at rate {rate}: plays at its item's rate"),
            What::Takes { count } => write!(f, "{count} takes of a MIDI or video item: only the playing one is kept"),
            What::SeveralLanesPlay { count } => write!(f, "{count} lanes play at once: only the first is chosen"),
            What::ChannelMode { mode } => write!(f, "channel mode {mode}: played as normal"),
            What::PastItsSection { seconds } => write!(
                f,
                "plays {seconds} s past the end of its source's section: REAPER stops there, it plays its source on"
            ),
            What::ReversedToTheSourcesEnd => write!(f, "a reversed section to its source's end: its end not known here, played forward"),
            What::BeforeItsSource { seconds } => {
                write!(
                    f,
                    "starts {seconds} s before its source: trimmed to it, and its fade in shortened as much"
                )
            }
            What::Unplayable { length } => write!(f, "length {length} s, or its offset, rate or fades: no item can be that; left out"),
            What::EqKeyRecovered { slot, source } => {
                write!(f, "slot {slot} takes its external detector from track {source} on channels 3/4")
            }
            What::EqKeyUnmapped { slot } => write!(f, "slot {slot} uses an external detector with no mapped sidechain input"),
            What::StockEffect {
                slot,
                name,
                kept: Some(reason),
                ..
            } => write!(f, "slot {slot}, \"{name}\", stays REAPER's own, which nothing here plays: {reason}"),
            What::StockEffect { slot, name, near, .. } => write!(
                f,
                "slot {slot}, \"{name}\", plays as Studio's own, near REAPER's: {}",
                near.as_deref().unwrap_or("alike")
            ),
            What::StockAutomation { slot, name, held, left } => {
                write!(f, "slot {slot}, \"{name}\", plays as Studio's own, which doesn't follow its ")?;
                let parts = [(held, "held where it starts"), (left, "left out")];
                let mut parts = parts.iter().filter(|(names, _)| !names.is_empty());
                if let Some((names, what)) = parts.next() {
                    write!(f, "{}: {what}", names.join(", "))?;
                }
                parts.try_for_each(|(names, what)| write!(f, "; its {}: {what}", names.join(", ")))
            }
            What::AmpModel {
                slot,
                name,
                model,
                impulse_response,
            } => {
                write!(
                    f,
                    "slot {slot}, \"{name}\", plays where the plug-in is installed; elsewhere Studio's amp plays its model, {model}, without its tone controls"
                )?;
                impulse_response
                    .iter()
                    .try_for_each(|path| write!(f, " or its impulse response, {path}"))
            }
            What::ProQ4 { slot, kept: None } => write!(f, "slot {slot} uses Studio EQ in place of Pro-Q 4"),
            What::ProQ4 { slot, kept: Some(reason) } => write!(f, "slot {slot} keeps Pro-Q 4 because {reason}"),
        }
    }
}
