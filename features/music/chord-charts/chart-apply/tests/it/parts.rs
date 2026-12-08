//! A chart's parts on tracks of their own (#1139): only what the chart
//! writes, each where it writes it.

use chart_apply::{apply, midi, parts};
use midi_conventions::Role;
use project::ProjectState;

/// Made up: a hit, a line, a line in the bass clef, cues for the guitar
/// and the bass.
const CHART: &str = "Parts Test - Nobody
#C 120bpm 4/4

VS 4
@guitar \"Riff in\"
>C_4 r2.
<< F ; m{ A:44 G:44 F:42 } >>
C
C

BR 2
\\clef bass
<< C ; m{ C:34 G:34 C:32 } >>
@bass \"Walk up\"
G
";

fn laid() -> ProjectState {
    let mut next = 100;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = apply(CHART, "Parts Test", &ProjectState::default(), &mut fresh).expect("the chart lays out");
    ProjectState::default().apply_all(&applied.actions).expect("the song takes it")
}

#[test]
fn a_chart_writes_its_hits_lines_bass_and_cues_each_on_a_track_of_its_own() {
    let song = laid();
    let folder = song
        .tracks
        .all()
        .iter()
        .find(|track| track.name == midi::FOLDER)
        .expect("the chart's folder")
        .id;
    let names: Vec<&str> = song
        .tracks
        .all()
        .iter()
        .filter(|track| track.parent == Some(folder))
        .map(|track| track.name.as_str())
        .collect();
    assert_eq!(
        names,
        [midi::CHORD_TRACK, "Hits", "Melodies", "Bass", "Guitar"],
        "the chart's track, then its parts"
    );
    let part = |name: &str| {
        let track = song.tracks.all().iter().find(|track| track.name == name).expect("its track").id;
        let item = song.items.on(track).next().expect("its item");
        assert_eq!(Role::of(&item.data), Some(Role::ChartPart), "{name}: a chart part");
        midi_item::MidiItem::of(item).expect("MIDI")
    };
    assert_eq!(part("Hits").notes.len(), 1, "the one hit the chart marks");
    assert_eq!(part("Melodies").notes.len(), 3, "the treble line");
    let bass = part("Bass");
    assert_eq!(bass.notes.len(), 3, "the line in the bass clef");
    assert!(
        bass.events
            .values()
            .any(|event| matches!(&event.body, midi_item::Body::Notation { notation } if notation.name == "Walk up")),
        "the bass's cue"
    );
    let guitar = part("Guitar");
    assert!(
        guitar.notes.is_empty()
            && guitar
                .events
                .values()
                .any(|event| matches!(&event.body, midi_item::Body::Notation { notation } if notation.name == "Riff in"))
    );
}

#[test]
fn the_whole_chart_is_drawn_on_its_folder_twice_a_row() {
    let song = laid();
    let folder = song
        .tracks
        .all()
        .iter()
        .find(|track| track.name == midi::FOLDER)
        .expect("the chart's folder");
    assert_eq!(folder.height, Some(midi::FOLDER_HEIGHT));
    let view: Vec<&item::Item> = song.items.on(folder.id).collect();
    assert_eq!(view.len(), 1, "one view of the chart on the folder");
    assert_eq!(Role::of(&view[0].data), Some(Role::ChartPart));
    assert_eq!(
        view[0].data.get(midi_conventions::chart::SOURCE),
        Some(&item::KindValue::Text(CHART.to_owned())),
        "the chart's text"
    );
    assert!(
        midi_item::MidiItem::of(view[0]).expect("MIDI").notes.is_empty(),
        "nothing it sounds"
    );
    let chords = song
        .tracks
        .all()
        .iter()
        .find(|track| track.name == midi::CHORD_TRACK)
        .expect("the chords' track");
    assert_eq!(chords.height, None, "the chords' track a row");
}

#[test]
fn a_chart_with_nothing_but_chords_makes_no_parts() {
    let chart = chart_midi::write(
        &keyflow_lang::text::chart::parse_chart("Plain - Nobody\n#C 120bpm 4/4\n\nVS 2\nC\nG\n").expect("reads"),
        &[],
    );
    assert!(parts::parts(&chart, &|_| false).is_empty());
}

#[test]
fn a_part_is_in_pieces_where_it_plays_each_with_its_key() {
    use midi_item::{Body, Event, EventId, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
    let bar = 4 * TICKS_PER_QUARTER;
    let mut content = MidiItem::new();
    content.events.insert(
        EventId(0),
        Event {
            at: 0,
            body: Body::Key { sharps: -1, minor: false },
        },
    );
    for (n, at) in [0, bar, 3 * bar].into_iter().enumerate() {
        content.notes.insert(
            NoteId(n as u64),
            Note {
                start: at,
                length: TICKS_PER_QUARTER,
                pitch: 71,
                velocity: 90,
                channel: 0,
                muted: false,
                release: 64,
                spelling: None,
            },
        );
    }
    let bars: Vec<i64> = (0..5).map(|n| n * bar).collect();
    let pieces = parts::pieces(&content, &bars);
    let spans: Vec<(i64, i64, usize)> = pieces.iter().map(|(start, end, piece)| (*start, *end, piece.notes.len())).collect();
    assert_eq!(
        spans,
        [(0, 2 * bar, 2), (3 * bar, 4 * bar, 1)],
        "bars 1-2, then bar 4 after an empty bar"
    );
    for (_, _, piece) in &pieces {
        assert!(
            piece
                .events
                .values()
                .any(|event| event.at == 0 && matches!(event.body, Body::Key { sharps: -1, .. })),
            "its key where it starts"
        );
        assert!(piece.notes.values().all(|note| note.start < piece.length), "its notes moved to it");
    }
}
