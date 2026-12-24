//! `midi`: one MIDI item to open the MIDI editor on: four bars in E♭ major
//! at 120 bpm, a chord a bar (E♭, Cm, A♭, B♭) under a melody, a C♯ spelt
//! as a person chose it (the key would write D♭), and a CC 1 swell.

use item::{ItemAction, ItemId};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId};
use project::ProjectAction;
use tempo_map::TempoAction;
use timeline::{Pick, Timeline, TimelineAction};
use track::{Track, TrackAction, TrackId};

use crate::{Fixture, built};

/// The ids `midi` gives, for tests.
pub mod ids {
    use super::{ItemId, NoteId, TrackId};
    pub const TRACK: TrackId = TrackId(1);
    pub const ITEM: ItemId = ItemId(1);
    /// The first chord's root, E♭3 (bar 1).
    pub const EB_ROOT: NoteId = NoteId(1);
    /// The melody's first note, G5 (bar 1, beat 1).
    pub const FIRST_MELODY: NoteId = NoteId(101);
    /// C♯5, spelt so by a person, leading to D (bar 4, beat 3).
    pub const C_SHARP: NoteId = NoteId(112);
}

/// A bar of 4/4, in ticks.
const BAR: i64 = 4 * midi_item::TICKS_PER_QUARTER;
const Q: i64 = midi_item::TICKS_PER_QUARTER;

/// The item's content.
pub fn content() -> MidiItem {
    let mut content = MidiItem {
        length: 4 * BAR,
        ..MidiItem::new()
    };
    // E♭ (E♭3 G3 B♭3), Cm (C3 E♭3 G3), A♭ (A♭2 C3 E♭3), B♭ (B♭2 D3 F3).
    let chords: [[u8; 3]; 4] = [[51, 55, 58], [48, 51, 55], [44, 48, 51], [46, 50, 53]];
    let mut id = 1;
    for (bar, chord) in chords.iter().enumerate() {
        for pitch in chord {
            content.notes.insert(NoteId(id), Note::new(bar as i64 * BAR, BAR, *pitch, 80));
            id += 1;
        }
    }
    // The melody: (start in quarters, length in quarters, pitch, velocity).
    let melody: [(f64, f64, u8, u8); 13] = [
        (0.0, 1.0, 79, 96),
        (1.0, 1.0, 82, 88),
        (2.0, 1.0, 80, 84),
        (3.0, 1.0, 79, 80),
        (4.0, 2.0, 77, 92),
        (6.0, 2.0, 75, 76),
        (8.0, 1.0, 84, 104),
        (9.0, 1.0, 82, 96),
        (10.0, 0.5, 80, 84),
        (10.5, 0.5, 79, 80),
        (11.0, 1.0, 77, 88),
        (14.0, 1.0, 73, 72),
        (15.0, 1.0, 74, 100),
    ];
    for (n, (start, length, pitch, velocity)) in melody.into_iter().enumerate() {
        let note = Note::new((start * Q as f64) as i64, (length * Q as f64) as i64, pitch, velocity);
        content.notes.insert(NoteId(101 + n as u64), note);
    }
    let c_sharp = content.notes.get_mut(&ids::C_SHARP).expect("the melody's twelfth note");
    c_sharp.spelling = spelling::Spelling::parse("C#");
    // Bar 3's melody is longer: B♭5 held into bar 4.
    content.notes.insert(NoteId(114), Note::new(12 * Q, 2 * Q, 82, 90));
    content.events.insert(
        EventId(1),
        Event {
            at: 0,
            body: Body::Key { sharps: -3, minor: false },
        },
    );
    for (n, (at, value)) in [(0, 20u8), (BAR, 60), (2 * BAR, 100), (3 * BAR, 70)].into_iter().enumerate() {
        let body = Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 1, value },
            shape: CurveShape::Square,
        };
        content.events.insert(EventId(10 + n as u64), Event { at, body });
    }
    content
}

/// One track, "Keys", holding the item over the first four bars, selected.
pub fn midi() -> Fixture {
    let actions: Vec<ProjectAction> = vec![
        TempoAction::SetSongTempo { bpm: 120.0 }.into(),
        TrackAction::AddTrack {
            track: Track::new(ids::TRACK, "Keys"),
        }
        .into(),
        ItemAction::AddItem {
            item: content().item(ids::ITEM, ids::TRACK, 0.0, 8.0),
        }
        .into(),
    ];
    let timeline = Timeline::default()
        .apply(&TimelineAction::SelectItems {
            items: vec![ids::ITEM],
            how: Pick::Only,
        })
        .expect("selecting an item is a plain value");
    built("midi", &actions, timeline)
}
