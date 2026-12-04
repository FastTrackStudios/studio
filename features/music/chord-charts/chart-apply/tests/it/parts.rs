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
    let folder = song.tracks.all().iter().find(|track| track.name == midi::FOLDER).expect("the chart's folder").id;
    let names: Vec<&str> = song.tracks.all().iter().filter(|track| track.parent == Some(folder)).map(|track| track.name.as_str()).collect();
    assert_eq!(names, [midi::CHORD_TRACK, "Hits", "Melodies", "Bass", "Guitar"], "the chart's track, then its parts");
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
    assert!(bass.events.values().any(|event| matches!(&event.body, midi_item::Body::Notation { notation } if notation.name == "Walk up")), "the bass's cue");
    let guitar = part("Guitar");
    assert!(guitar.notes.is_empty() && guitar.events.values().any(|event| matches!(&event.body, midi_item::Body::Notation { notation } if notation.name == "Riff in")));
}

#[test]
fn the_charts_track_is_made_twice_a_row_and_its_folder_thin() {
    let song = laid();
    let height = |name: &str| song.tracks.all().iter().find(|track| track.name == name).and_then(|track| track.height);
    assert_eq!(height(midi::CHORD_TRACK), Some(midi::CHART_HEIGHT));
    assert_eq!(height(midi::FOLDER), Some(midi::FOLDER_HEIGHT));
}

#[test]
fn a_chart_with_nothing_but_chords_makes_no_parts() {
    let chart = chart_midi::write(&keyflow_lang::text::chart::parse_chart("Plain - Nobody\n#C 120bpm 4/4\n\nVS 2\nC\nG\n").expect("reads"), &[]);
    assert!(parts::parts(&chart, &|_| false).is_empty());
}
