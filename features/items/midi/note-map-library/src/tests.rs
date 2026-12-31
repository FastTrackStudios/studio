//! The maps we ship: each reads, says what it says once, and any
//! percussion map's notes go to any other's by the part they play.

use std::collections::BTreeSet;

use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId};
use note_map::{NoteMap, convert::converted};

use super::*;

fn map(name: &str) -> NoteMap {
    all().into_iter().find(|map| map.name == name).expect("a map we ship")
}

#[test]
fn every_map_we_ship_reads() {
    for text in FILES {
        let map = read(text).unwrap_or_else(|why| panic!("{why}\n{}", &text[..80]));
        assert!(!map.rows.is_empty(), "{}", map.name);
    }
}

#[test]
fn a_map_written_and_read_is_the_same_map() {
    for map in all() {
        assert_eq!(read(&write(&map)).as_ref(), Ok(&map), "{}", map.name);
    }
}

#[test]
fn a_maps_programs_are_written_with_it() {
    let named = |name: &str, program| ProgramName {
        name: name.into(),
        program,
        ..ProgramName::default()
    };
    let map = NoteMap {
        programs: vec![
            ProgramName {
                bank: Some(130),
                channel: Some(15),
                colour: Some([1, 2, 255]),
                ..named("Warm \"pad\"", 127)
            },
            named("Bell", 0),
        ],
        ..map("Percussion")
    };
    assert_eq!(read(&write(&map)), Ok(map));
}

#[test]
fn the_parts_are_forty_five_and_each_ends_somewhere() {
    let parts = parts();
    assert_eq!(parts.nearest.len(), 45);
    for (name, _) in &parts.nearest {
        let mut at = name;
        let mut steps = 0;
        while let Some(next) = &parts.nearest[at] {
            at = next;
            steps += 1;
            assert!(steps < 45, "{name} goes round");
        }
    }
    for row in all().iter().flat_map(|map| &map.rows).filter(|row| !row.part.is_empty()) {
        assert!(parts.nearest.contains_key(&row.part), "{} is no part", row.part);
    }
}

#[test]
fn the_click_and_the_guide_are_what_the_conventions_say() {
    use midi_conventions::{Cue, click, count};
    let clicks = map("Click");
    for (pitch, name) in [(click::ACCENT, "Accent"), (click::BEAT, "Beat"), (click::HIGH_TONE, "High tone")] {
        let row = clicks.row_of(pitch, 0, |_| None).expect("a row");
        assert_eq!(clicks.rows[row].name, name);
    }
    let guide = map("Guide");
    for row in guide.rows.iter().filter(|row| row.group == "Sections") {
        assert_eq!(Cue::from_note(row.pitch).map(Cue::name), Some(row.name.as_str()));
    }
    let counts = guide.rows.iter().filter(|row| row.group == "Count");
    assert!(counts.clone().count() == 8 && counts.clone().all(|row| count::number(row.pitch).is_some()));
}

/// A note for every row of `map` that plays a part, a beat apart, its
/// controller sent with it.
fn played(map: &NoteMap) -> MidiItem {
    let mut content = MidiItem::new();
    for (n, row) in map.rows.iter().filter(|row| !row.part.is_empty()).enumerate() {
        let at = n as i64 * 960;
        content.notes.insert(NoteId(n as u64 + 1), Note::new(at, 240, row.pitch, 100));
        if let Some(held) = row.held {
            let body = Body::Channel {
                channel: 0,
                message: Message::Controller {
                    controller: held.controller,
                    value: held.high,
                },
                shape: CurveShape::Square,
            };
            content.events.insert(EventId(n as u64 + 1), Event { at, body });
        }
    }
    content
}

/// The part each note of `content` plays on `map`, in time order.
fn heard(content: &MidiItem, map: &NoteMap) -> Vec<String> {
    let mut notes: Vec<&Note> = content.notes.values().collect();
    notes.sort_by_key(|note| note.start);
    let sent = |at: i64, controller: u8| {
        let events = content.events.values().filter(|event| event.at <= at);
        events
            .filter_map(|event| match event.body {
                Body::Channel {
                    message: Message::Controller { controller: which, value },
                    ..
                } if which == controller => Some((event.at, value)),
                _ => None,
            })
            .max_by_key(|(at, _)| *at)
            .map(|(_, value)| value)
    };
    notes
        .iter()
        .map(|note| {
            let row = map.row_of(note.pitch, note.channel, |controller| sent(note.start, controller));
            row.map_or_else(|| format!("nothing at {}", note.pitch), |row| map.rows[row].part.clone())
        })
        .collect()
}

/// `content` written for `from`, as `to` has it.
fn gone_to(content: &MidiItem, from: &NoteMap, to: &NoteMap) -> MidiItem {
    let done = converted(content, &BTreeSet::new(), (from, to), &parts(), EventId(1000));
    assert_eq!(done.left, 0, "{} to {}: nothing left behind", from.name, to.name);
    let action = midi_item::MidiItemAction::PlaceNotes {
        id: midi_item_id(),
        notes: done.notes,
        ticks: 0,
        copies: None,
        new: Vec::new(),
        remove_events: done.controls.remove,
        add_events: done.controls.add,
    };
    content.apply(&action).expect("taken")
}

fn midi_item_id() -> item::ItemId {
    item::ItemId(1)
}

const KITS: [&str; 3] = ["Percussion", "General MIDI percussion", "Percussion with a pedal"];

#[test]
fn every_part_goes_to_every_kit_as_itself_or_the_nearest_it_has() {
    let nearest = parts().nearest;
    for from in KITS.map(map) {
        for to in KITS.map(map) {
            let content = played(&from);
            let (was, now) = (heard(&content, &from), heard(&gone_to(&content, &from, &to), &to));
            for (had, has) in was.iter().zip(&now) {
                let mut part = had.clone();
                while !to.rows.iter().any(|row| row.part == part) {
                    part = nearest[&part].clone().expect("a nearest");
                }
                assert_eq!(*has, part, "{} to {}: {had}", from.name, to.name);
            }
        }
    }
}

#[test]
fn a_pedals_openness_survives_there_and_back() {
    let (own, pedal) = (map("Percussion"), map("Percussion with a pedal"));
    // The hats both have: five opennesses, two of them tip and edge.
    let hats = NoteMap {
        rows: own
            .rows
            .iter()
            .filter(|row| pedal.rows.iter().any(|other| other.held.is_some() && other.part == row.part))
            .cloned()
            .collect(),
        ..own.clone()
    };
    assert_eq!(hats.rows.len(), 7);
    let content = played(&hats);
    let there = gone_to(&content, &own, &pedal);
    assert_eq!(
        there.notes.values().map(|note| note.pitch).collect::<BTreeSet<_>>(),
        BTreeSet::from([18, 20])
    );
    assert!(!there.events.is_empty(), "the pedal is written");
    let back = gone_to(&there, &pedal, &own);
    assert_eq!(back.notes, content.notes);
    assert!(back.events.is_empty(), "the pedal says nothing here, and is gone");
}

#[test]
fn a_hat_before_the_pedal_is_sent_is_shut() {
    let (own, pedal) = (map("Percussion"), map("Percussion with a pedal"));
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 240, 18, 100));
    assert_eq!(heard(&gone_to(&content, &pedal, &own), &own), ["hat.tight.tip"]);
}
