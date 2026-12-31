//! Standard MIDI files follow the song tempo. Keep channel and release information.
#![forbid(unsafe_code)]

use midi_item::{Body, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use midly::{MidiMessage as M, TrackEventKind};
use std::collections::{BTreeMap, VecDeque};

/// `bytes`, a type 0 or 1 MIDI file, as an item's content.
///
/// # Errors
///
/// Said to the person: another type, no channel events, a note with no end.
pub fn read(bytes: &[u8]) -> Result<MidiItem, String> {
    let file = midly::Smf::parse(bytes).map_err(|why| why.to_string())?;
    let midly::Timing::Metrical(ppq) = file.header.timing else {
        return Err("SMPTE MIDI timing is unsupported".into());
    };
    let ppq = i64::from(ppq.as_int());
    if ppq == 0 || file.header.format == midly::Format::Sequential {
        return Err("Expected a type 0 or 1 MIDI file with a positive tick rate".into());
    }
    let mut out = MidiItem::new();
    for track in file.tracks {
        let mut active = BTreeMap::<_, VecDeque<Note>>::new();
        let mut tick = 0i64;
        for event in track {
            tick += i64::from(event.delta.as_int());
            let at = (tick.checked_mul(TICKS_PER_QUARTER).ok_or("MIDI file too long")? + ppq / 2) / ppq;
            out.length = out.length.max(at);
            let TrackEventKind::Midi { channel, message } = event.kind else {
                continue;
            };
            let channel = channel.as_int();
            let message = match message {
                M::NoteOn { key, vel } if vel.as_int() != 0 => {
                    let mut note = Note::new(at, 1, key.as_int(), vel.as_int());
                    note.channel = channel;
                    active.entry((channel, key)).or_default().push_back(note);
                    continue;
                }
                M::NoteOff { key, vel } | M::NoteOn { key, vel } => {
                    if let Some(mut note) = active.entry((channel, key)).or_default().pop_front() {
                        note.length = (at - note.start).max(1);
                        note.release = vel.as_int();
                        out.notes.insert(NoteId(out.notes.len() as u64 + 1), note);
                    }
                    continue;
                }
                M::Controller { controller, value } => Message::Controller {
                    controller: controller.as_int(),
                    value: value.as_int(),
                },
                M::ProgramChange { program } => Message::Program { program: program.as_int() },
                M::Aftertouch { key, vel } => Message::PolyPressure {
                    note: key.as_int(),
                    pressure: vel.as_int(),
                },
                M::ChannelAftertouch { vel } => Message::ChannelPressure { pressure: vel.as_int() },
                M::PitchBend { bend } => Message::PitchBend { value: bend.as_int() },
            };
            out.events.insert(
                EventId(out.events.len() as u64 + 1),
                Event {
                    at,
                    body: Body::Channel {
                        channel,
                        message,
                        shape: Default::default(),
                    },
                },
            );
        }
        if active.values().any(|notes| !notes.is_empty()) {
            return Err("MIDI note missing its end".into());
        }
    }
    if out.notes.is_empty() && out.events.is_empty() {
        return Err("No MIDI channel events".into());
    }
    Ok(out)
}

/// Whether `path` is called as a MIDI file is.
#[must_use]
pub fn is_midi(path: &std::path::Path) -> bool {
    let end = path.extension().unwrap_or_default().to_ascii_lowercase();
    matches!(end.to_str(), Some("mid" | "midi"))
}
