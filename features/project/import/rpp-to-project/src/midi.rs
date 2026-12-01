//! A REAPER MIDI source (`<SOURCE MIDI`) as a MIDI item's content.
//!
//! `E <delta> <status> <data…>` lines are channel messages, their deltas in
//! the source's ticks (`HASDATA 1 <ticks> QN`). A note is a note-on closed
//! by the next note-off (or note-on at velocity 0) on its channel and
//! pitch; one still open at the end lasts to the last event. REAPER ends a
//! source with an all-notes-off (`B0 7B 00`) at its length: that's the
//! content's length, not an event. `<X <delta> …>` blocks carry one
//! message in base64: text meta events (`FF 01`…`FF 0F`), a key signature
//! (`FF 59`) or sysex (`F0 … F7`). `IGNTEMPO 1 <bpm> <num> <den>` is the
//! item's own tempo. Old Studio kept the whole source as an opaque blob
//! (`session/import.rs:717`), so these rules are REAPER's file format's.

use std::collections::BTreeMap;

use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER, TextKind};
use rpp::types::item::{MidiExtendedEvent, MidiSource, MidiSourceEvent};
use timebase::Ruler;

/// The item's ruler: its own tempo if the source ignores the project's.
pub(crate) fn ruler(source: Option<&MidiSource>) -> Ruler {
    match source.and_then(|source| source.ignore_tempo.as_ref()) {
        Some(own) if own.enabled => {
            let ruler = Ruler::from_igntempo(true, own.bpm, own.numerator.max(1) as u32, own.denominator.max(1) as u32);
            if ruler.is_valid() { ruler } else { Ruler::Project }
        }
        _ => Ruler::Project,
    }
}

/// The source's notes and events, in ticks of 960 to the quarter note.
pub(crate) fn content(source: &MidiSource) -> MidiItem {
    let per_quarter = i64::from(source.ticks_per_qn.max(1));
    let scale = |ticks: i64| (ticks * TICKS_PER_QUARTER + per_quarter / 2).div_euclid(per_quarter);
    let mut content = MidiItem::new();
    let mut open: BTreeMap<(u8, u8), Vec<(i64, u8, bool)>> = BTreeMap::new();
    let mut at = 0i64;
    let mut last = 0i64;
    let (mut note_id, mut event_id) = (1u64, 1u64);
    let mut add = |content: &mut MidiItem, event: Event| {
        content.events.insert(EventId(event_id), event);
        event_id += 1;
    };
    let stream = &source.event_stream;
    for (n, event) in stream.iter().enumerate() {
        match event {
            MidiSourceEvent::Midi(event) => {
                at += i64::from(event.delta_ticks);
                last = at;
                let bytes = &event.bytes;
                let (status, channel) = (event.status() & 0xf0, event.channel());
                let byte = |n: usize| bytes.get(n).copied().unwrap_or(0) & 0x7f;
                let message = |message| Body::Channel {
                    channel,
                    message,
                    shape: CurveShape::Square,
                };
                match status {
                    0x90 if byte(2) > 0 => open.entry((channel, byte(1))).or_default().push((at, byte(2), event.muted)),
                    0x80 | 0x90 => {
                        if let Some((start, velocity, muted)) = open.get_mut(&(channel, byte(1))).and_then(|starts| (!starts.is_empty()).then(|| starts.remove(0))) {
                            let note = Note {
                                channel,
                                // REAPER mutes a note by its note-on (`Em`).
                                muted,
                                release: if status == 0x80 { byte(2) } else { midi_item::DEFAULT_RELEASE },
                                ..Note::new(scale(start), (scale(at) - scale(start)).max(1), byte(1), velocity)
                            };
                            content.notes.insert(NoteId(note_id), note);
                            note_id += 1;
                        }
                    }
                    0xb0 if byte(1) == 0x7b && n + 1 == stream.len() => content.length = scale(at),
                    0xb0 => add(&mut content, Event {
                        at: scale(at),
                        body: message(Message::Controller { controller: byte(1), value: byte(2) }),
                    }),
                    0xc0 => add(&mut content, Event {
                        at: scale(at),
                        body: message(Message::Program { program: byte(1) }),
                    }),
                    0xd0 => add(&mut content, Event {
                        at: scale(at),
                        body: message(Message::ChannelPressure { pressure: byte(1) }),
                    }),
                    0xa0 => add(&mut content, Event {
                        at: scale(at),
                        body: message(Message::PolyPressure { note: byte(1), pressure: byte(2) }),
                    }),
                    0xe0 => add(&mut content, Event {
                        at: scale(at),
                        body: message(Message::PitchBend {
                            value: ((i16::from(byte(2)) << 7) | i16::from(byte(1))) - 8192,
                        }),
                    }),
                    _ => {}
                }
            }
            MidiSourceEvent::Extended(block) => {
                at += i64::from(block.delta_ticks());
                last = at;
                if let Some(body) = extended(block) {
                    add(&mut content, Event { at: scale(at), body });
                }
            }
        }
    }
    for ((channel, pitch), starts) in open {
        for (start, velocity, muted) in starts {
            let note = Note {
                channel,
                muted,
                ..Note::new(scale(start), (scale(last) - scale(start)).max(1), pitch, velocity)
            };
            content.notes.insert(NoteId(note_id), note);
            note_id += 1;
        }
    }
    content
}

/// What an `<X>` block holds, if it's one a MIDI item has.
fn extended(block: &MidiExtendedEvent) -> Option<Body> {
    let bytes = base64(&block.data_lines.concat())?;
    match bytes.as_slice() {
        [0xff, 0x59, rest @ ..] => {
            // With or without its length byte.
            let [sharps, minor] = rest.get(rest.len().checked_sub(2)?..)? else { return None };
            Some(Body::Key {
                sharps: *sharps as i8,
                minor: *minor == 1,
            })
        }
        [0xff, meta, text @ ..] => Some(Body::Text {
            kind: TextKind::from_meta_type(*meta)?,
            text: String::from_utf8_lossy(text).into_owned(),
        }),
        [0xf0, ..] => Some(Body::Sysex { bytes }),
        _ => None,
    }
}

/// Standard base64, padding optional; `None` if it isn't.
fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let digits: Vec<u32> = text.bytes().filter(|c| *c != b'=').map(value).collect::<Option<_>>()?;
    let mut bytes = Vec::new();
    for chunk in digits.chunks(4) {
        let mut word = 0u32;
        for (n, digit) in chunk.iter().enumerate() {
            word |= digit << (18 - 6 * n);
        }
        bytes.extend(word.to_be_bytes()[1..].iter().take(chunk.len().saturating_sub(1)));
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_a_marker() {
        assert_eq!(base64("/wZBbTc="), Some(vec![0xff, 0x06, b'A', b'm', b'7']));
        assert_eq!(base64("8H4B9w"), Some(vec![0xf0, 0x7e, 0x01, 0xf7]));
        assert_eq!(base64("not base64!"), None);
    }
}
