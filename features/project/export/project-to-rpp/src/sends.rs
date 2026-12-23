//! A track's sends as REAPER keeps them: the import's reading
//! (`rpp-to-project`'s `carry::sends`) backwards, so what's written reads
//! back as the same sends.
//!
//! - **Receives:** a send into a track is an `AUXRECV` line on the track it
//!   goes into, naming its source by place, with its envelopes (`AUXVOLENV`,
//!   `AUXPANENV`, `AUXMUTEENV`) straight after it, as REAPER writes them and
//!   the import finds them.
//! - **Hardware outputs:** a send out of the sound card is an `HWOUT` line
//!   on the track it leaves, with its envelopes (`HWVOLENV`, `HWPANENV`,
//!   `HWMUTEENV`) straight after it, as REAPER writes them (a file REAPER
//!   saved: `rpp`'s `tests/fixtures/envelopes`).
//! - **Channels:** REAPER's channel field: the first channel, `| 1024` for
//!   one channel, the pairs above bit 11.
//!
//! Each track's receives are written before its hardware outputs, each in
//! the order of their ids, which is how the import numbers them.
//!
//! What REAPER's lines can't hold is listed: a run of an odd number of
//! channels above one, and a hardware output summed to mono or carrying
//! MIDI.

use automation::{Envelope, Target};
use project::ProjectState;
use routing::{Channels, Destination, MidiRoute, Send};
use track::TrackId;

/// REAPER's field for a run of channels; none, -1. A run REAPER can't
/// name (an odd count above one) has no field.
fn channel_field(channels: Option<Channels>) -> Option<i32> {
    let Some(channels) = channels else { return Some(-1) };
    let flags = match channels.count {
        1 => 1024,
        2 => 0,
        count if count % 2 == 0 && count / 2 <= 0x1f => (count / 2) << 11,
        _ => return None,
    };
    i32::try_from(channels.start | flags).ok().filter(|_| channels.start < 1024)
}

/// REAPER's MIDI field: the channel taken in the low five bits (0 every
/// one), the channel put on in the next five (0 its own); -1 none.
fn midi_field(midi: Option<MidiRoute>) -> i32 {
    midi.map_or(-1, |route| {
        i32::from(route.from_channel.unwrap_or(0)) | (i32::from(route.to_channel.unwrap_or(0)) << 5)
    })
}

/// The track a send goes into, if it goes into one.
fn into_track(send: &Send) -> Option<(TrackId, Channels)> {
    match send.to {
        Destination::Track { track, channels } => Some((track, channels)),
        Destination::Hardware { .. } => None,
    }
}

/// `send`'s line, given its source's place among the written tracks; none
/// for one REAPER can't hold.
fn line(send: &Send, place_of: &dyn Fn(TrackId) -> Option<usize>) -> Option<String> {
    let audio = channel_field(send.audio)?;
    match send.to {
        Destination::Track { channels, .. } => {
            let source = place_of(send.from)?;
            let into = channel_field(Some(channels))?;
            Some(format!(
                "    AUXRECV {source} {} {} {} {} {} {} {audio} {into} -1 {} -1 ''\n",
                send.tap.to_reaper(),
                send.gain,
                send.pan,
                u8::from(send.muted),
                u8::from(send.mono),
                u8::from(send.inverted),
                midi_field(send.midi),
            ))
        }
        Destination::Hardware { outputs } => {
            if send.mono || send.midi.is_some() {
                return None;
            }
            let outputs = channel_field(Some(outputs))?;
            Some(format!(
                "    HWOUT {outputs} {} {} {} {} {} {audio} -1 -1\n",
                send.tap.to_reaper(),
                send.gain,
                send.pan,
                u8::from(send.muted),
                u8::from(send.inverted),
            ))
        }
    }
}

/// Whether `send` is written: its line can be, and a receive's source is
/// one of the project's tracks.
pub(crate) fn writable(project: &ProjectState, send: &Send) -> bool {
    let place_of = |id: TrackId| project.tracks.all().iter().position(|track| track.id == id);
    line(send, &place_of).is_some()
}

/// The chunk a send's envelope is written as, and the send, if it's one
/// that is written: a receive's after its `AUXRECV` line, a hardware
/// output's after its `HWOUT` line.
pub(crate) fn chunk_of<'a>(project: &'a ProjectState, envelope: &Envelope) -> Option<(&'a Send, &'static str)> {
    if envelope.time != automation::EnvelopeTime::Seconds {
        return None;
    }
    let (id, receive, output) = match Target::from_address(&envelope.target)? {
        Target::SendVolume(id) => (id, "AUXVOLENV", "HWVOLENV"),
        Target::SendPan(id) => (id, "AUXPANENV", "HWPANENV"),
        Target::SendMute(id) => (id, "AUXMUTEENV", "HWMUTEENV"),
        _ => return None,
    };
    let send = project.routing.send(id)?;
    let name = if into_track(send).is_some() { receive } else { output };
    writable(project, send).then_some((send, name))
}

/// Track `track`'s receives, each with its envelopes, then its hardware
/// outputs. One it can't write is skipped (the project's notes list it).
pub(crate) fn write(project: &ProjectState, track: TrackId, text: &mut String, instances: &mut i32, bpm: f64) {
    let place_of = |id: TrackId| project.tracks.all().iter().position(|track| track.id == id);
    let mut receives: Vec<&Send> = project
        .routing
        .sends()
        .iter()
        .filter(|send| into_track(send).is_some_and(|(to, _)| to == track))
        .collect();
    receives.sort_by_key(|send| send.id.0);
    let mut outputs: Vec<&Send> = project
        .routing
        .sends_from(track)
        .filter(|send| matches!(send.to, Destination::Hardware { .. }))
        .collect();
    outputs.sort_by_key(|send| send.id.0);
    for send in receives.into_iter().chain(outputs) {
        let Some(written) = line(send, &place_of) else { continue };
        text.push_str(&written);
        for envelope in project.automation.envelopes() {
            if let Some((of, name)) = chunk_of(project, envelope)
                && of.id == send.id
            {
                text.push_str(&crate::envelopes::chunk(project, envelope, name, instances, bpm, "    "));
            }
        }
    }
}
