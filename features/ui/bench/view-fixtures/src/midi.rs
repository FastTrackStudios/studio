//! `midi`: one MIDI item to open the MIDI editor on: four bars in E♭ major
//! at 120 bpm, a chord a bar (E♭, Cm, A♭, B♭) under a melody, a C♯ spelt
//! as a person chose it (the key would write D♭), and a CC 1 swell.

use item::{ItemAction, ItemId};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId};
use mixer::MixerAction;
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

/// The most notes one item is measured with.
const DENSE: u64 = 100_000;

/// One item of 100,000 notes: eight a sixteenth, each a sixteenth to a
/// quarter long, over five octaves. Not in `NAMES`: what walks them all
/// needn't draw it.
pub fn midi_dense() -> Fixture {
    let note = |k: u64| {
        let (start, length) = ((k / 8) as i64 * Q / 4, Q / 4 * (1 + (k % 4) as i64));
        (
            NoteId(k + 1),
            Note::new(start, length, 36 + ((k * 7) % 60) as u8, 40 + (k % 80) as u8),
        )
    };
    let content = MidiItem {
        length: DENSE as i64 / 8 * Q / 4,
        notes: (0..DENSE).map(note).collect(),
        ..MidiItem::new()
    };
    let seconds = content.length as f64 / Q as f64 / 2.0;
    let actions: Vec<ProjectAction> = vec![
        TempoAction::SetSongTempo { bpm: 120.0 }.into(),
        TrackAction::AddTrack {
            track: Track::new(ids::TRACK, "Keys"),
        }
        .into(),
        ItemAction::AddItem {
            item: content.item(ids::ITEM, ids::TRACK, 0.0, seconds),
        }
        .into(),
    ];
    let timeline = Timeline::default()
        .apply(&TimelineAction::SelectItems {
            items: vec![ids::ITEM],
            how: Pick::Only,
        })
        .expect("selecting an item is a plain value");
    built("midi-dense", &actions, timeline)
}

/// `midi`'s item from bar 2, its track tall enough to edit it where it lies
/// in the arrangement, over an empty one.
pub fn midi_inline() -> Fixture {
    let tracks = [(ids::TRACK, "Keys"), (beside::BASS, "Bass")];
    let tracks = tracks.map(|(id, name)| {
        TrackAction::AddTrack {
            track: Track::new(id, name),
        }
        .into()
    });
    let mut item = content().item(ids::ITEM, ids::TRACK, 2.0, 8.0);
    item.name = "Small Room".into();
    let actions: Vec<ProjectAction> = [TempoAction::SetSongTempo { bpm: 120.0 }.into()]
        .into_iter()
        .chain(tracks)
        .chain([ItemAction::AddItem { item }.into()])
        .collect();
    let seen = [
        TimelineAction::SetZoom { zoom: 90.0 },
        TimelineAction::SetTrackHeight {
            track: ids::TRACK,
            height: Some(480),
        },
        TimelineAction::SelectItems {
            items: vec![ids::ITEM],
            how: Pick::Only,
        },
    ];
    let timeline = seen.iter().fold(Timeline::default(), |timeline, action| {
        timeline.apply(action).expect("a view is plain values")
    });
    built("midi-inline", &actions, timeline)
}

/// "Small Room", made up: the four chords of `midi`, two a section.
const SMALL_ROOM: &str = "\
Small Room - Studio
120bpm 4/4 #Eb

VS 2
Eb
Cm

CH 2
Ab
Bb
";

/// The ids `midi-items` gives beside `midi`'s, for tests.
pub mod beside {
    use super::{ItemId, TrackId};
    pub const BASS: TrackId = TrackId(2);
    pub const PAD: TrackId = TrackId(3);
    /// The root of each chord, a note a bar.
    pub const BASS_ITEM: ItemId = ItemId(2);
    /// Two bars from bar 2, on a tempo of its own (60 bpm: half the song's).
    pub const PAD_ITEM: ItemId = ItemId(3);
}

/// Three items selected on three tracks, on one song with a chart: `midi`'s
/// keys, a bass under them, and a pad on its own tempo from bar 2 to 3.
pub fn midi_items() -> Fixture {
    let made = |notes: &[(i64, i64, u8)], length: i64| {
        let notes = notes.iter().map(|(start, length, pitch)| Note::new(*start, *length, *pitch, 90));
        MidiItem {
            notes: (1..).map(NoteId).zip(notes).collect(),
            length,
            ..MidiItem::new()
        }
    };
    let bass = made(
        &[(0, 3 * Q, 39), (BAR, 3 * Q, 36), (2 * BAR, 3 * Q, 32), (3 * BAR, 3 * Q, 34)],
        4 * BAR,
    );
    let pad = made(&[(0, 2 * Q, 67), (2 * Q, 2 * Q, 68)], 4 * Q);
    let mut pad = pad.item(beside::PAD_ITEM, beside::PAD, 2.0, 4.0);
    pad.ruler = timebase::Ruler::Own {
        bpm: 60.0,
        signature: tempo_map::TimeSignature::new(4, 4),
    };
    let tracks = [
        (ids::TRACK, "Keys", 0x4F_8F_E0, content().item(ids::ITEM, ids::TRACK, 0.0, 8.0)),
        (
            beside::BASS,
            "Bass",
            0xE0_8A_3C,
            bass.item(beside::BASS_ITEM, beside::BASS, 0.0, 8.0),
        ),
        (beside::PAD, "Pad", 0x5F_B8_6A, pad),
    ];
    let of_track = |(id, name, colour, item)| -> [ProjectAction; 3] {
        [
            TrackAction::AddTrack {
                track: Track::new(id, name),
            }
            .into(),
            MixerAction::SetColor { id, color: Some(colour) }.into(),
            ItemAction::AddItem { item }.into(),
        ]
    };
    let timeline = Timeline::default()
        .apply(&TimelineAction::SelectItems {
            items: vec![ids::ITEM, beside::BASS_ITEM, beside::PAD_ITEM],
            how: Pick::Only,
        })
        .expect("selecting items is a plain value");
    let chart = crate::charts::laid("midi-items", SMALL_ROOM, "Small Room");
    let actions: Vec<ProjectAction> = tracks.into_iter().flat_map(of_track).collect();
    Fixture {
        project: chart.project.apply_all(&actions).expect("the song takes three items"),
        timeline,
        ..chart
    }
}
