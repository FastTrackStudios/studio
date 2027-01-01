//! REAPER's notation events onto a MIDI item's own notation.
//!
//! REAPER keeps its notation editor's data as text meta events of type 15
//! (`FF 0F`) in the MIDI source. What is known for certain, from the
//! reader's fixture `key-signatures.RPP` (REAPER 7's own file) and
//! the reader's `notation` module: `TRAC <what> <value>` is notation at a place on no
//! note (`TRAC dynamic pp`, `TRAC text "Something Here"`). `NOTE <channel>
//! <pitch> <what> <value>…` attaches notation to the note of that channel
//! and pitch starting at that place (`NOTE 0 60 articulation staccato`);
//! no fixture in the tree holds one, so its pairs are read as `<what>
//! <value>` and anything that doesn't write back exactly as it was read is
//! kept whole.
//!
//! **Not decoded: how REAPER stores a note's displayed spelling** (its
//! notation editor can show a note as C# or Db). No file in the tree holds
//! one and its bytes aren't known for certain here, so it isn't guessed:
//! whatever REAPER writes for it comes through as a custom event,
//! `reaper.<word>`, unchanged, and goes back out as it came. When a
//! file shows the form, a line in [`kind`] maps it onto `Note::spelling`.
//!
//! **Losslessly**: each event read is written back ([`note_text`],
//! [`place_text`]) and compared with what was read; if it differs (an
//! unknown shape, odd spacing, an unquoted text), the whole text is kept
//! as one custom event (`reaper.note` / `reaper.trac`) and written back
//! word for word.

use midi_item::{Body, MidiItem, Notation, NotationKind};

/// The custom event a `TRAC` text that doesn't map is kept whole in.
pub const RAW_PLACE: &str = "reaper.trac";
/// The custom event a `NOTE` text that doesn't map is kept whole in.
pub const RAW_NOTE: &str = "reaper.note";
/// The prefix of an unknown REAPER notation word kept as a custom event.
const REAPER: &str = "reaper.";

/// What a type-15 text says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// Notation at a place (`TRAC`).
    Place(Notation),
    /// Notation on the note of `channel` and `pitch` starting here (`NOTE`).
    Note { channel: u8, pitch: u8, notation: Vec<Notation> },
}

/// The REAPER word for a kind, and back.
fn kind(word: &str) -> Option<NotationKind> {
    Some(match word {
        "articulation" => NotationKind::Articulation,
        "ornament" => NotationKind::Ornament,
        "dynamic" => NotationKind::Dynamic,
        "text" => NotationKind::Text,
        "fingering" => NotationKind::Fingering,
        _ => return None,
    })
}

fn word(kind: NotationKind) -> Option<&'static str> {
    Some(match kind {
        NotationKind::Articulation => "articulation",
        NotationKind::Ornament => "ornament",
        NotationKind::Dynamic => "dynamic",
        NotationKind::Text => "text",
        NotationKind::Fingering => "fingering",
        NotationKind::Custom => return None,
    })
}

/// The words of a REAPER notation text: a `"…"` is one word, its quotes kept.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim_start_matches(' ');
    while !rest.is_empty() {
        let end = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.find('"').map_or(rest.len(), |close| close + 2)
        } else {
            rest.find(' ').unwrap_or(rest.len())
        };
        out.push(&rest[..end]);
        rest = rest[end..].trim_start_matches(' ');
    }
    out
}

fn unquoted(word: &str) -> String {
    word.strip_prefix('"').and_then(|w| w.strip_suffix('"')).unwrap_or(word).to_string()
}

/// A value as REAPER writes it: a text in quotes, a word with a space in
/// quotes, anything else bare.
fn quoted(value: &str, always: bool) -> String {
    if always || value.contains(' ') || value.is_empty() {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

/// One `<what> <value>` pair as a notation event.
fn pair(what: &str, value: &str) -> Notation {
    match kind(what) {
        Some(kind) => Notation::new(kind, unquoted(value)),
        None => Notation::custom(format!("{REAPER}{what}"), [value.to_string()]),
    }
}

/// One notation event as REAPER's words, if it is one REAPER has.
fn pair_text(notation: &Notation) -> Option<String> {
    match (word(notation.kind), notation.values.as_slice()) {
        (Some(word), []) => Some(format!("{word} {}", quoted(&notation.name, notation.kind == NotationKind::Text))),
        (None, [value]) => notation.name.strip_prefix(REAPER).map(|what| format!("{what} {value}")),
        _ => None,
    }
}

/// What a type-15 text says, if it's a `TRAC` or `NOTE` one.
pub fn read(text: &str) -> Option<Read> {
    if let Some(rest) = text.strip_prefix("TRAC ") {
        let words = words(rest);
        let mapped = match words.as_slice() {
            [what, value] => Some(pair(what, value)),
            _ => None,
        };
        let notation = mapped
            .filter(|n| n.is_valid() && place_text(n) == text)
            .unwrap_or_else(|| Notation::custom(RAW_PLACE, [rest.to_string()]));
        return Some(Read::Place(notation));
    }
    let whole = text.strip_prefix("NOTE ")?;
    let (channel, rest) = whole.split_once(' ')?;
    let (pitch, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (channel, pitch) = (
        channel.parse::<u8>().ok().filter(|c| *c < 16)?,
        pitch.parse::<u8>().ok().filter(|p| *p < 128)?,
    );
    let words = words(rest);
    let mapped: Option<Vec<Notation>> =
        (words.len().is_multiple_of(2) && !words.is_empty()).then(|| words.chunks(2).map(|w| pair(w[0], w[1])).collect());
    let notation = mapped
        .filter(|list| list.iter().all(Notation::is_valid) && note_text(channel, pitch, list) == text)
        .unwrap_or_else(|| vec![Notation::custom(RAW_NOTE, [whole.to_string()])]);
    Some(Read::Note { channel, pitch, notation })
}

/// Notation at a place, as REAPER's `TRAC` text.
pub fn place_text(notation: &Notation) -> String {
    match (notation.name.as_str(), notation.values.as_slice()) {
        (RAW_PLACE, [raw]) => format!("TRAC {raw}"),
        _ => format!("TRAC {}", pair_text(notation).unwrap_or_else(|| native(notation))),
    }
}

/// A note's notation, as REAPER's `NOTE` text. One kept whole goes back
/// word for word (channel and pitch as they were read).
pub fn note_text(channel: u8, pitch: u8, list: &[Notation]) -> String {
    if let [raw] = list
        && raw.name == RAW_NOTE
        && let [whole] = raw.values.as_slice()
    {
        return format!("NOTE {whole}");
    }
    let pairs: Vec<String> = list.iter().map(|n| pair_text(n).unwrap_or_else(|| native(n))).collect();
    format!("NOTE {channel} {pitch} {}", pairs.join(" "))
}

/// A notation event REAPER has no word for (a tool's own), as a pair
/// REAPER keeps and shows nowhere: its name, then its values in quotes.
fn native(notation: &Notation) -> String {
    let mut values = vec![notation.name.clone()];
    values.extend(notation.values.iter().cloned());
    format!("{} {}", notation.kind.word(), quoted(&values.join(" "), true))
}

/// The item's notation as REAPER's type-15 texts, `(tick, text)` in time
/// order: what writing it back into a REAPER file puts there.
pub fn texts(content: &MidiItem) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for event in content.events.values() {
        if let Body::Notation { notation } = &event.body {
            let text = if notation.name == RAW_NOTE {
                format!("NOTE {}", notation.values.first().map_or("", String::as_str))
            } else {
                place_text(notation)
            };
            out.push((event.at, text));
        }
    }
    for (id, list) in &content.notation {
        let note = &content.notes[id];
        out.push((note.start, note_text(note.channel, note.pitch, list)));
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reapers_own_place_events_map_onto_dynamics_and_text() {
        assert_eq!(
            read("TRAC dynamic pp"),
            Some(Read::Place(Notation::new(NotationKind::Dynamic, "pp")))
        );
        assert_eq!(
            read("TRAC text \"Something Here\""),
            Some(Read::Place(Notation::new(NotationKind::Text, "Something Here")))
        );
        assert_eq!(read("TRAC clef bass"), Some(Read::Place(Notation::custom("reaper.clef", ["bass"]))));
        assert_eq!(read("Fine"), None, "not REAPER's notation: left as text");
    }

    #[test]
    fn a_note_event_maps_each_pair() {
        assert_eq!(
            read("NOTE 0 60 articulation staccato text \"let ring\""),
            Some(Read::Note {
                channel: 0,
                pitch: 60,
                notation: vec![
                    Notation::new(NotationKind::Articulation, "staccato"),
                    Notation::new(NotationKind::Text, "let ring")
                ],
            })
        );
        assert_eq!(
            read("NOTE 1 61 voice 2"),
            Some(Read::Note {
                channel: 1,
                pitch: 61,
                notation: vec![Notation::custom("reaper.voice", ["2"])]
            })
        );
        assert_eq!(read("NOTE 0 999 articulation staccato"), None, "no such pitch");
    }

    #[test]
    fn what_doesnt_write_back_exactly_is_kept_whole() {
        for text in [
            "TRAC text \"\"",
            "NOTE 0 60 text unquoted",
            "NOTE 0 60  articulation  staccato",
            "NOTE 0 60 lonely",
            "TRAC dynamic",
            "TRAC text \"a\" extra",
            "NOTE 0 60",
        ] {
            let read = read(text).unwrap_or_else(|| panic!("{text}"));
            let back = match &read {
                Read::Place(notation) => place_text(notation),
                Read::Note { channel, pitch, notation } => note_text(*channel, *pitch, notation),
            };
            assert_eq!(back, text);
        }
    }

    #[test]
    fn a_tools_own_event_goes_out_as_one_quoted_pair() {
        let push = Notation::custom("keyflow.push", ["8"]);
        assert_eq!(note_text(0, 60, &[push]), "NOTE 0 60 custom \"keyflow.push 8\"");
    }
}
