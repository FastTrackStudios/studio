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
//! REAPER's notation events (type 15, `TRAC` and `NOTE`) become the item's
//! own notation ([`crate::notation`]): on its note, or at its place.

use std::collections::BTreeMap;

use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Notation, Note, NoteId, TICKS_PER_QUARTER, TextKind};

use crate::notation::{self, Read};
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
    type Open = BTreeMap<(u8, u8), Vec<(i64, u8, bool)>>;
    let mut open: Open = BTreeMap::new();
    let mut at = 0i64;
    let mut last = 0i64;
    let (mut note_id, mut event_id) = (1u64, 1u64);
    let mut add = |content: &mut MidiItem, event: Event| {
        content.events.insert(EventId(event_id), event);
        event_id += 1;
    };
    // Notation for a note: (tick, channel, pitch, its events), placed once
    // every note is read.
    let mut on_notes: Vec<(i64, u8, u8, Vec<Notation>)> = Vec::new();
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
                        if let Some((start, velocity, muted)) = open
                            .get_mut(&(channel, byte(1)))
                            .and_then(|starts| (!starts.is_empty()).then(|| starts.remove(0)))
                        {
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
                    0xb0 => add(
                        &mut content,
                        Event {
                            at: scale(at),
                            body: message(Message::Controller {
                                controller: byte(1),
                                value: byte(2),
                            }),
                        },
                    ),
                    0xc0 => add(
                        &mut content,
                        Event {
                            at: scale(at),
                            body: message(Message::Program { program: byte(1) }),
                        },
                    ),
                    0xd0 => add(
                        &mut content,
                        Event {
                            at: scale(at),
                            body: message(Message::ChannelPressure { pressure: byte(1) }),
                        },
                    ),
                    0xa0 => add(
                        &mut content,
                        Event {
                            at: scale(at),
                            body: message(Message::PolyPressure {
                                note: byte(1),
                                pressure: byte(2),
                            }),
                        },
                    ),
                    0xe0 => add(
                        &mut content,
                        Event {
                            at: scale(at),
                            body: message(Message::PitchBend {
                                value: ((i16::from(byte(2)) << 7) | i16::from(byte(1))) - 8192,
                            }),
                        },
                    ),
                    _ => {}
                }
            }
            MidiSourceEvent::Extended(block) => {
                at += i64::from(block.delta_ticks());
                last = at;
                match extended(block) {
                    Some(Body::Text {
                        kind: TextKind::Notation,
                        text,
                    }) => match notation::read(&text) {
                        Some(Read::Place(notation)) => add(
                            &mut content,
                            Event {
                                at: scale(at),
                                body: Body::Notation { notation },
                            },
                        ),
                        Some(Read::Note { channel, pitch, notation }) => on_notes.push((scale(at), channel, pitch, notation)),
                        None => add(
                            &mut content,
                            Event {
                                at: scale(at),
                                body: Body::Text {
                                    kind: TextKind::Notation,
                                    text,
                                },
                            },
                        ),
                    },
                    Some(body) => add(&mut content, Event { at: scale(at), body }),
                    None => {}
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
    for (at, channel, pitch, list) in on_notes {
        let note = content
            .notes
            .iter()
            .find(|(_, n)| n.start == at && n.channel == channel && n.pitch == pitch)
            .map(|(id, _)| *id);
        match note.filter(|id| !content.notation.contains_key(id)) {
            Some(id) => {
                content.notation.insert(id, list);
            }
            // No such note, or a second text for one: kept at its place, as written.
            None => add(
                &mut content,
                Event {
                    at,
                    body: Body::Notation {
                        notation: Notation::custom(
                            notation::RAW_NOTE,
                            [notation::note_text(channel, pitch, &list)["NOTE ".len()..].to_string()],
                        ),
                    },
                },
            ),
        }
    }
    content
}

/// The item's notation as REAPER's type-15 texts, `(tick, text)` in time
/// order: what writing it back into a REAPER file puts there.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "what writing it back into a REAPER file puts there: the tests check it")
)]
pub(crate) fn reaper_notation(content: &MidiItem) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for event in content.events.values() {
        if let Body::Notation { notation } = &event.body {
            let text = if notation.name == notation::RAW_NOTE {
                format!("NOTE {}", notation.values.first().map_or("", String::as_str))
            } else {
                notation::place_text(notation)
            };
            out.push((event.at, text));
        }
    }
    for (id, list) in &content.notation {
        let note = &content.notes[id];
        out.push((note.start, notation::note_text(note.channel, note.pitch, list)));
    }
    out.sort();
    out
}

/// What an `<X>` block holds, if it's one a MIDI item has.
fn extended(block: &MidiExtendedEvent) -> Option<Body> {
    let bytes = base64(&block.data_lines.concat())?;
    match bytes.as_slice() {
        [0xff, 0x59, rest @ ..] => {
            // With or without its length byte.
            let [sharps, minor] = rest.get(rest.len().checked_sub(2)?..)? else {
                return None;
            };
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
    use std::path::{Path, PathBuf};

    use super::*;

    /// Every REAPER file in the tree: the reader's fixtures and the reference sessions.
    fn fixtures() -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpp")) {
                    out.push(path);
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut out = Vec::new();
        for dir in [
            "../rpp/resources",
            "../rpp/tests/fixtures",
            "../../../../reference/6985ad98f/sessions",
        ] {
            walk(&root.join(dir), &mut out);
        }
        out.sort();
        out
    }

    fn sources(project: &rpp::ReaperProject) -> Vec<&MidiSource> {
        let items = project.tracks.iter().flat_map(|t| t.items.iter()).chain(project.items.iter());
        items
            .flat_map(|i| i.takes.iter())
            .filter_map(|t| t.source.as_ref()?.midi_data.as_ref())
            .collect()
    }

    /// The type-15 texts a source holds, `(tick, text)` at 960 to the quarter.
    fn texts(source: &MidiSource) -> Vec<(i64, String)> {
        let per_quarter = i64::from(source.ticks_per_qn.max(1));
        let mut at = 0i64;
        let mut out = Vec::new();
        for event in &source.event_stream {
            match event {
                MidiSourceEvent::Midi(event) => at += i64::from(event.delta_ticks),
                MidiSourceEvent::Extended(block) => {
                    at += i64::from(block.delta_ticks());
                    if let Some([0xff, 0x0f, text @ ..]) = base64(&block.data_lines.concat()).as_deref() {
                        out.push((
                            (at * TICKS_PER_QUARTER + per_quarter / 2).div_euclid(per_quarter),
                            String::from_utf8_lossy(text).into_owned(),
                        ));
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// Read, written back as REAPER's texts, read again: the same texts,
    /// the same notation, for every REAPER file in the tree.
    #[test]
    fn every_fixtures_notation_reads_writes_and_reads_back_the_same() {
        let files = fixtures();
        assert!(files.len() >= 18, "{files:?}");
        let mut seen = 0;
        for path in &files {
            let text = std::fs::read_to_string(path).unwrap();
            let Ok(project) = rpp::parse_project_text(&text) else { continue };
            for source in sources(&project) {
                let content = content(source);
                let written = reaper_notation(&content);
                assert_eq!(written, texts(source), "{}", path.display());
                let again: Vec<Option<Read>> = written.iter().map(|(_, text)| notation::read(text)).collect();
                let first: Vec<Option<Read>> = texts(source).iter().map(|(_, text)| notation::read(text)).collect();
                assert_eq!(again, first, "{}", path.display());
                seen += written.len();
            }
        }
        assert!(seen >= 4, "the key-signatures fixture's four TRAC events, at least: {seen}");
    }

    /// A source written by hand in REAPER's form (no fixture holds a `NOTE`
    /// event): notation lands on its note, and comes back out as it went in.
    #[test]
    fn note_notation_lands_on_its_note() {
        let b64 = |bytes: &[u8]| -> String {
            const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            bytes
                .chunks(3)
                .flat_map(|chunk| {
                    let word = chunk.iter().enumerate().fold(0u32, |w, (n, b)| w | (u32::from(*b) << (16 - 8 * n)));
                    (0..4).map(move |n| {
                        if n <= chunk.len() {
                            DIGITS[((word >> (18 - 6 * n)) & 63) as usize] as char
                        } else {
                            '='
                        }
                    })
                })
                .collect()
        };
        let x = |delta: u32, text: &str| format!("<X {delta} 0\n{}\n>\n", b64(&[&[0xff, 0x0f][..], text.as_bytes()].concat()));
        let project = format!(
            "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\n<ITEM\nPOSITION 0\nLENGTH 2\n<SOURCE MIDI\nHASDATA 1 960 QN\nE 0 90 3d 60\n{}{}{}E 960 80 3d 00\nE 0 b0 7b 00\n>\n>\n>\n>\n",
            x(0, "NOTE 0 61 articulation staccato text \"let ring\""),
            x(0, "NOTE 0 61 spelling Db"),
            x(480, "TRAC dynamic mf"),
        );
        let project = rpp::parse_project_text(&project).unwrap();
        let source = sources(&project)[0];
        let content = content(source);
        let (id, note) = content.notes.iter().next().unwrap();
        assert_eq!(note.pitch, 61);
        assert_eq!(
            content.notation[id],
            [
                midi_item::Notation::new(midi_item::NotationKind::Articulation, "staccato"),
                midi_item::Notation::new(midi_item::NotationKind::Text, "let ring")
            ]
        );
        assert_eq!(note.spelling, None, "REAPER's spelling form isn't known for certain: not guessed");
        let places: Vec<&Body> = content.events.values().map(|e| &e.body).collect();
        assert!(places.contains(&&Body::Notation {
            notation: midi_item::Notation::new(midi_item::NotationKind::Dynamic, "mf")
        }));
        assert_eq!(reaper_notation(&content), texts(source), "and every text goes back out as it came");
    }

    #[test]
    fn base64_reads_a_marker() {
        assert_eq!(base64("/wZBbTc="), Some(vec![0xff, 0x06, b'A', b'm', b'7']));
        assert_eq!(base64("8H4B9w"), Some(vec![0xf0, 0x7e, 0x01, 0xf7]));
        assert_eq!(base64("not base64!"), None);
    }
}
