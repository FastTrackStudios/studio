//! `read.get_score` (#851): a MIDI item's written score, as its MusicXML.

use actions::Refusal;
use item::{ItemAction, ItemId};
use midi_item::{MidiItem, MidiItemError, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project as _;
use serde_json::json;
use track::{Track, TrackAction, TrackId};

use super::arranging::run;
use super::studio_parts;
use crate::{Config, Output};

#[test]
fn a_midi_items_score_is_read_as_musicxml_with_its_tracks_name() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let mut line = MidiItem::new();
    line.notes.insert(NoteId(1), Note::new(0, Q, 60, 100));
    line.notes.insert(NoteId(2), Note::new(Q, 2 * Q, 67, 100));
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Flute"),
            }
            .into(),
            ItemAction::AddItem {
                item: line.item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
        ])
        .unwrap();
    let score = run(&engine, "read.get_score", json!({ "item": 1 })).expect("a score");
    assert_eq!(score["name"], "Flute");
    let xml = score["musicxml"].as_str().expect("text");
    assert!(xml.contains("<score-partwise"), "{xml}");
    let steps: Vec<&str> = xml.split("<step>").skip(1).filter_map(|rest| rest.split('<').next()).collect();
    assert_eq!(steps, ["C", "G"]);

    assert_eq!(
        run(&engine, "read.get_score", json!({ "item": 9 })),
        Err(Refusal::MidiItem(MidiItemError::NoSuchItem { id: ItemId(9) }))
    );
}
