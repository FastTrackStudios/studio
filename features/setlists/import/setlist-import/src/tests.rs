use std::path::Path;

use setlist::{Piece, SetlistAction, SetlistId};
use song::LibraryAction;

use crate::{chart, plan, session, vault};

const NOTE: &str = "---
sets:
- name: First
title: 'Carols & Co'
type: setlist
---
# Carols & Co

## First

```studio-setlist downloads
1 | Silent Night | Libraries/Christmas/Silent Night/Silent Night.md | A · 83 bpm · 3/4 | Libraries/Christmas/Silent Night/Media/Silent Night.mp4 | Someone | 300.0
2 | Joy | Libraries/Christmas/Joy/Joy.md | D · 128.0 bpm · 4/4
```

## Second

```studio-setlist
3 | Not Here Yet | Libraries/Christmas/Not Here Yet/Not Here Yet.md
```
";

#[test]
fn a_note_reads_as_its_sets_and_songs() {
    let note = vault::read(NOTE).unwrap();
    assert_eq!(note.title, "Carols & Co");
    assert_eq!(note.sets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
    let songs: Vec<_> = note.songs().collect();
    assert_eq!(songs.len(), 3);
    assert_eq!(songs[0].folder, "Libraries/Christmas/Silent Night");
    assert_eq!(
        (songs[0].key.as_deref(), songs[0].tempo, songs[0].meter.as_deref()),
        (Some("A"), Some(83.0), Some("3/4"))
    );
    assert_eq!((songs[0].artist.as_deref(), songs[0].length), (Some("Someone"), Some(300.0)));
    assert_eq!((songs[1].tempo, songs[1].artist.as_deref()), (Some(128.0), None));
    assert_eq!((songs[2].key.as_deref(), songs[2].tempo), (None, None));
}

#[test]
fn a_note_without_a_setlist_block_is_refused() {
    assert_eq!(vault::read("# nothing\n"), Err(vault::NotASetlist::Empty));
}

#[test]
fn a_song_line_without_its_note_is_refused_with_its_line() {
    let text = "## A\n```studio-setlist\n1 | Only a title\n```\n";
    assert!(matches!(vault::read(text), Err(vault::NotASetlist::Line { line: 3, .. })));
}

#[test]
fn the_plan_makes_every_song_a_section_a_set_and_songs_without_a_session_none() {
    let note = vault::read(NOTE).unwrap();
    let id = SetlistId("carols".into());
    let (planned, library, setlist) = plan::plan(&note, &id, &|line| line.title != "Not Here Yet");
    assert_eq!(planned.len(), 3);
    assert_eq!(library.len(), 3);
    assert!(planned[2].song.session.is_none() && planned[0].song.session.is_some());
    assert_eq!(planned[0].song.key, plan::key("A"));
    assert_eq!(planned[0].song.colour, Some(song::title_colour("Silent Night")));
    let LibraryAction::PutSong { folder, .. } = &library[0] else {
        panic!()
    };
    assert_eq!(folder.as_ref().map(ToString::to_string).as_deref(), Some("Silent Night"));
    let pieces: Vec<String> = setlist
        .iter()
        .skip(1)
        .map(|action| match action {
            SetlistAction::AddEntry {
                piece: Piece::Section { name },
                ..
            } => format!("[{name}]"),
            SetlistAction::AddEntry {
                piece: Piece::Song { title, .. },
                ..
            } => title.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(pieces, ["[First]", "Silent Night", "Joy", "[Second]", "Not Here Yet"]);
    // The actions are the setlist contract's own, and it takes them.
    let mut library_state = song::Library::default();
    for action in &library {
        library_state = library_state.apply(action).unwrap();
    }
    let mut setlists = setlist::Setlists::default();
    for action in &setlist {
        setlists = setlists.apply(action, &library_state).unwrap();
    }
    assert_eq!(setlists.get(&id).unwrap().entries.len(), 5);
}

const RPP: &str = r#"<REAPER_PROJECT 0.1 "7.0/x64" 0
  SAMPLERATE 44100 0 0
  TEMPO 120 4 4 0
  MARKER 1 2 "SONGSTART" 0 0 0 B  0
  MARKER 10 2 "Intro" 1 0 0 B  0
  MARKER 10 10 "" 1
  MARKER 11 10 "Verse" 1 0 0 B  0
  MARKER 11 26 "" 1
  <TRACK
    NAME Reference
    <ITEM
      POSITION 0
      LENGTH 30
      NAME Reference
      <SOURCE WAVE
        FILE "Media/Song.wav"
      >
    >
  >
>
"#;

#[test]
fn a_reaper_project_imports_with_its_media_played_where_it_is() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    assert_eq!(imported.file.tracks, 1);
    assert_eq!(imported.session.tracks, 1);
    assert_eq!(imported.session.items, 1);
    assert_eq!(imported.file.regions, imported.session.regions);
    let item = &imported.project.items.all()[0];
    let text = format!("{item:?}");
    assert!(text.contains("/songs/Song/Media/Song.wav"), "{text}");
}

#[test]
fn text_that_isnt_a_reaper_project_is_refused() {
    assert!(matches!(
        session::from_rpp("hello", Path::new("/x")),
        Err(session::NotImported::NotAReaperProject(_))
    ));
}

const KF: &str = "Title - Artist\n120bpm 4/4 #C\n\nIn\nC G Am F\n\nVs\nC G Am F\nC G Am F\n";

#[test]
fn a_chart_lays_into_the_session_and_says_how_its_sections_line_up() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    let charted = chart::lay(&imported.project, KF, None, "Song").unwrap();
    assert_eq!(charted.project.chart.text.as_deref(), Some(KF));
    assert_eq!(charted.sections.len(), 2, "{:?}", charted.sections);
    assert_eq!(charted.sections[0].session.as_ref().map(|s| s.0.as_str()), Some("Intro"));
    assert_eq!(charted.sections[1].session.as_ref().map(|s| s.0.as_str()), Some("Verse"));
    assert_eq!(charted.tempo.1, 120.0);
}

/// The session's timeline is the truth: laying a chart keeps its tempo
/// map, regions and markers exactly, and puts the chart's bar 1 on its
/// SONGSTART (2 s), its bars on the session's beats.
#[test]
fn laying_a_chart_never_moves_the_sessions_timeline() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    let before = imported.project.clone();
    let charted = chart::lay(&before, KF, None, "Song").unwrap();
    assert!(charted.conformed);
    let after = &charted.project;
    assert_eq!(after.tempo, before.tempo, "the tempo map");
    assert_eq!(after.marks, before.marks, "every marker and region");
    assert_eq!(after.items.get(item::ItemId(1)), before.items.get(item::ItemId(1)), "the recording");
    assert!(
        (charted.song_start.0 - 2.0).abs() < 1e-9,
        "bar 1 on SONGSTART: {:?}",
        charted.song_start
    );
    assert!(
        charted.worst().unwrap() < 1e-9,
        "the chart's sections on the session's: {:?}",
        charted.sections
    );
    assert_eq!(after.chart.text.as_deref(), Some(KF));
    assert!(after.items.all().iter().all(|item| item.position >= 0.0));
}

/// At another tempo than the chart's (the session at 100, the chart at
/// 120), the chart's bars fall on the session's beats: the verse, 4 bars
/// after bar 1, is 16 of the session's beats after SONGSTART, and the
/// chart's tempo is reported, not applied.
#[test]
fn a_chart_at_another_tempo_falls_on_the_sessions_beats() {
    let rpp = RPP.replace("TEMPO 120 4 4 0", "TEMPO 100 4 4 0");
    let imported = session::from_rpp(&rpp, Path::new("/songs/Song")).unwrap();
    let charted = chart::lay(&imported.project, KF, None, "Song").unwrap();
    assert_eq!(charted.project.tempo, imported.project.tempo);
    assert_eq!(charted.tempo, (120.0, 100.0));
    let verse = &charted.sections[1];
    assert!((verse.chart_start - (2.0 + 16.0 * 0.6)).abs() < 1e-9, "{verse:?}");
}

/// Drive To LA in the recital: a session at 160 (a bar 1.5 s) whose
/// SONGSTART is its 4-bar intro, and a chart with a 2-bar count-in that
/// leaves the intro out (its bar 1 is the verse).
const INTRO_LEFT_OUT: &str = r#"<REAPER_PROJECT 0.1 "7.0/x64" 0
  SAMPLERATE 44100 0 0
  TEMPO 160 4 4 0
  MARKER 1 0 "SONGSTART" 0 0 0 B  0
  MARKER 10 0 "Intro" 1 0 0 B  0
  MARKER 10 6 "" 1
  MARKER 11 6 "Verse" 1 0 0 B  0
  MARKER 11 18 "" 1
  MARKER 12 18 "Chorus" 1 0 0 B  0
  MARKER 12 24 "" 1
  <TRACK
    NAME Reference
    <ITEM
      POSITION 0
      LENGTH 24
      NAME Reference
      <SOURCE WAVE
        FILE "Media/Song.wav"
      >
    >
  >
>
"#;
const VERSE_FIRST: &str = "Song\n#C 160bpm 4/4\n\nCount 2\n\nVS 8\nC\nC\nC\nC\nG\nG\nG\nG\n\nCH 4\nF\nF\nF\nF\n";

/// Where each chart MIDI item's first note sounds in the session, seconds.
fn first_notes(project: &project::ProjectState) -> Vec<f64> {
    let tpq = midi_item::TICKS_PER_QUARTER as f64;
    project
        .items
        .all()
        .iter()
        .filter_map(|item| {
            let content = midi_item::MidiItem::from_data(&item.data)?;
            let first = content.notes.values().map(|note| note.start).min()?;
            let beats = project.tempo.beats_at(time::Seconds(item.position)).0 + first as f64 / tpq;
            Some(project.tempo.seconds_at(time::Beats(beats)).0)
        })
        .collect()
}

/// The chart's bar 1 goes on the session region its sections line up with
/// (the verse, 6 s), not SONGSTART (the intro, 0 s): its sections, its
/// MIDI's first notes and its parts all on the session's regions.
#[test]
fn a_chart_that_leaves_the_intro_out_starts_at_the_sessions_verse() {
    let imported = session::from_rpp(INTRO_LEFT_OUT, Path::new("/songs/Song")).unwrap();
    let charted = chart::lay(&imported.project, VERSE_FIRST, None, "Song").unwrap();
    assert_eq!(charted.song_start, (6.0, Some(0.0)), "bar 1 on the verse, SONGSTART as it was");
    assert!(charted.worst().is_some_and(|worst| worst < 1e-9), "{:?}", charted.sections);
    let notes = first_notes(&charted.project);
    assert!(
        !notes.is_empty() && notes.iter().all(|at| (at - 6.0).abs() < 1e-6),
        "every chart item's first note on bar 1: {notes:?}"
    );
    assert_eq!(charted.project.marks, imported.project.marks, "the session's timeline kept");
}

/// Bar 1 nearer 0 than the count-in is long: the chart's items start at 0
/// without the count-in, their notes still on their bars (not the whole
/// item 2 bars late).
#[test]
fn a_count_in_longer_than_the_time_before_bar_one_is_left_out() {
    let rpp = INTRO_LEFT_OUT.replace("  MARKER 10 0 \"Intro\" 1 0 0 B  0\n  MARKER 10 6 \"\" 1\n", "");
    let rpp = rpp
        .replace("MARKER 11 6 \"Verse\"", "MARKER 11 0 \"Verse\"")
        .replace("MARKER 11 18 \"\"", "MARKER 11 12 \"\"");
    let rpp = rpp
        .replace("MARKER 12 18 \"Chorus\"", "MARKER 12 12 \"Chorus\"")
        .replace("MARKER 12 24 \"\"", "MARKER 12 18 \"\"");
    let imported = session::from_rpp(&rpp, Path::new("/songs/Song")).unwrap();
    let charted = chart::lay(&imported.project, VERSE_FIRST, None, "Song").unwrap();
    assert_eq!(charted.song_start, (0.0, Some(0.0)));
    assert!(charted.worst().is_some_and(|worst| worst < 1e-9), "{:?}", charted.sections);
    let notes = first_notes(&charted.project);
    assert!(
        !notes.is_empty() && notes.iter().all(|at| at.abs() < 1e-6),
        "bar 1's notes at 0: {notes:?}"
    );
}

/// A synced lyric line is where the recording has it: seconds from
/// SONGSTART, whatever the chart's tempo.
#[test]
fn the_lyrics_stay_at_their_seconds_from_the_song_start() {
    let rpp = RPP.replace("TEMPO 120 4 4 0", "TEMPO 100 4 4 0");
    let imported = session::from_rpp(&rpp, Path::new("/songs/Song")).unwrap();
    let lrc = "[00:04.00]Four seconds in\n[00:09.00]Nine seconds in\n";
    let charted = chart::lay(&imported.project, KF, Some(lrc), "Song").unwrap();
    let project = &charted.project;
    let lyrics = project
        .items
        .all()
        .iter()
        .find(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Lyrics))
        .expect("a lyrics item");
    let content = midi_item::MidiItem::from_data(&lyrics.data).unwrap();
    let start = project.tempo.beats_at(time::Seconds(lyrics.position)).0;
    let mut heard: Vec<f64> = content
        .events
        .values()
        .map(|event| {
            project
                .tempo
                .seconds_at(time::Beats(start + event.at as f64 / midi_item::TICKS_PER_QUARTER as f64))
                .0
        })
        .collect();
    heard.sort_by(f64::total_cmp);
    assert!(heard.iter().any(|t| (t - 6.0).abs() < 0.01), "4 s after SONGSTART (2 s): {heard:?}");
    assert!(heard.iter().any(|t| (t - 11.0).abs() < 0.01), "9 s after: {heard:?}");
}

/// A session with no timeline of its own takes the chart's.
#[test]
fn an_empty_session_is_laid_out_by_the_chart() {
    let charted = chart::lay(&project::ProjectState::default(), KF, None, "Song").unwrap();
    assert!(!charted.conformed);
    assert_eq!(charted.project.tempo.bpm, 120.0);
    assert!(!charted.project.marks.regions().is_empty());
}

/// Laid again over the song it was laid over (the import run again on its
/// own output), it lands in the same place.
#[test]
fn a_chart_laid_twice_lands_once() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    let once = chart::lay(&imported.project, KF, None, "Song").unwrap();
    let twice = chart::lay(&once.project, KF, None, "Song").unwrap();
    let places = |project: &project::ProjectState| {
        let mut regions: Vec<(String, u64, u64)> = project
            .marks
            .regions()
            .iter()
            .map(|r| (r.name.clone(), (r.start * 1e6).round() as u64, (r.end * 1e6).round() as u64))
            .collect();
        regions.sort();
        (
            regions,
            project.tempo.clone(),
            project
                .items
                .all()
                .iter()
                .map(|i| (i.track, (i.position * 1e6).round() as u64))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(places(&once.project), places(&twice.project));
}

const ONE_BLOCK: &str = "---
title: 'A Recital'
---
```studio-setlist downloads
## Act I
1 | DTLA Cinematic Intro | Lib/DTLA Cinematic Intro/DTLA Cinematic Intro.md | C · 160 bpm · 4/4 | m.ogg | Nights Out | 123.0 | C
2 | Know Me (Extended) | Lib/Know Me/Know Me.md#Extended | E · 127 bpm · 4/4
## Act II
3 | Seven Nation Army | Lib/Seven Nation Army/Seven Nation Army.md |
```
";

#[test]
fn a_note_with_its_sets_inside_one_block_and_arrangements_reads() {
    let note = vault::read(ONE_BLOCK).unwrap();
    assert_eq!(
        note.sets.iter().map(|s| (s.name.as_str(), s.songs.len())).collect::<Vec<_>>(),
        [("Act I", 2), ("Act II", 1)]
    );
    let songs: Vec<_> = note.songs().collect();
    assert_eq!(songs[1].folder, "Lib/Know Me");
    assert_eq!(songs[1].arrangement.as_deref(), Some("Extended"));
    assert_eq!(songs[0].length, Some(123.0));
}

/// A show with three songs: each named by a marker, ending at the next
/// `SONG END`; names matched as a person reads them.
const SHOW: &str = r#"<REAPER_PROJECT 0.1 "7.0/x64" 0
  TEMPO 120 4 4 0
  MARKER 1 0 "Cinematic Intro" 0 0 0 B "" 0
  MARKER 2 119.5 "SONG END" 0 0 0 B "" 0
  MARKER 3 123 "Know Me" 0 0 0 B "" 0
  MARKER 4 130 ">" 0 0 0 B "" 0
  MARKER 5 300 "SONG END" 0 0 0 B "" 0
  MARKER 6 302 "7 Nation Army" 0 0 0 B "" 0
  MARKER 7 500 "SONG END" 0 0 0 B "" 0
  <TRACK
    NAME Reference
    <ITEM
      POSITION 0
      LENGTH 510
      <SOURCE WAVE
        FILE "/Users/someone/Music/Live Sets/Show Project/Samples/Imported/Mix.wav"
      >
    >
  >
>
"#;

#[test]
fn each_song_of_a_show_is_the_stretch_from_its_marker_to_its_song_end() {
    let show = session::from_rpp(SHOW, Path::new("/here/Show Project")).unwrap().project;
    let part = |title: &str| crate::show::part_of(&show, title).map(|p| (p.start, p.end));
    assert_eq!(part("DTLA Cinematic Intro"), Some((0.0, 119.5)), "the title's end");
    assert_eq!(
        part("Know Me (Extended)"),
        Some((123.0, 300.0)),
        "its arrangement aside; a `>` mark isn't an end"
    );
    assert_eq!(part("Seven Nation Army"), Some((302.0, 500.0)), "7 is seven");
    assert_eq!(part("Not In The Show"), None);
}

#[test]
fn another_machines_media_is_found_below_the_projects_folder() {
    let found = |path: &Path| path == Path::new("/here/Show Project/Samples/Imported/Mix.wav");
    let imported = session::from_rpp_finding(SHOW, Path::new("/here/Show Project"), &found).unwrap();
    let text = format!("{:?}", imported.project.items.all()[0]);
    assert!(text.contains("/here/Show Project/Samples/Imported/Mix.wav"), "{text}");
    // Not there either: left as it was, said by the media store when it's played.
    let nowhere = session::from_rpp_finding(SHOW, Path::new("/here/Show Project"), &|_| false).unwrap();
    assert!(format!("{:?}", nowhere.project.items.all()[0]).contains("/Users/someone/"));
}

#[test]
fn songs_of_a_show_are_entries_of_the_shows_song_with_their_parts() {
    let note = vault::read(ONE_BLOCK).unwrap();
    let mut show = song::Song::titled("The Show");
    show.id = song::SongId("the-show".into());
    let show = plan::Planned {
        song: show,
        folder: "The Show".into(),
        has_session: true,
    };
    let id = SetlistId("recital".into());
    let (_, library, setlist) = plan::plan_shaped(&note, &id, Some(&show), &|line| {
        if line.title.starts_with("Seven") {
            plan::Shape::Own
        } else {
            plan::Shape::PartOf(setlist::Part { start: 1.0, end: 2.0 })
        }
    });
    let put: Vec<String> = library
        .iter()
        .filter_map(|action| match action {
            LibraryAction::PutSong { song, .. } => Some(song.title.clone()),
            LibraryAction::RemoveSong { .. }
            | LibraryAction::SetArtist { .. }
            | LibraryAction::SetTags { .. }
            | LibraryAction::SetStage { .. } => None,
        })
        .collect();
    assert_eq!(put, ["Seven Nation Army", "The Show"], "the show once, the parts not as songs");
    let parts: Vec<(String, Option<setlist::Part>)> = setlist
        .iter()
        .filter_map(|action| match action {
            SetlistAction::AddEntry {
                piece: Piece::Song { song, title, part, .. },
                ..
            } => Some((format!("{}:{title}", song.0), *part)),
            _ => None,
        })
        .collect();
    assert_eq!(
        parts[0],
        ("the-show:DTLA Cinematic Intro".into(), Some(setlist::Part { start: 1.0, end: 2.0 }))
    );
    assert_eq!(parts[2].1, None);
}

/// A light show as `show-import` makes one, made up: an Ignition folder with
/// a Wash track holding a lighting item (from 3 s for 8 s), a Reference track
/// playing its recording from 2.877 s, its sections, and its show library;
/// at 159 bpm, 3/4 for a bar at 27.17 s. (What it plays, laid in a show:
/// `apps/studio/src/tests/setlist_show.rs`.)
fn light_show() -> project::ProjectState {
    let (ignition, wash, reference) = (track::TrackId(1), track::TrackId(2), track::TrackId(3));
    let mut parts = project::Parts {
        tracks: vec![
            track::Track::new(ignition, "Ignition").into(),
            track::Track {
                parent: Some(ignition),
                ..track::Track::new(wash, "Wash")
            }
            .into(),
            track::Track::new(reference, "Reference").into(),
        ],
        items: vec![
            item::Item::new(item::ItemId(1), wash, "lighting", 3.0, 8.0),
            item::Item::new(item::ItemId(2), reference, "audio", 2.877, 30.0),
        ],
        tempo: tempo_map::TempoMap::from_points(
            159.0,
            tempo_map::TimeSignature::COMMON,
            [
                tempo_map::TempoPoint {
                    signature: Some(tempo_map::TimeSignature::new(3, 4)),
                    ..tempo_map::TempoPoint::new(27.17, 159.0)
                },
                tempo_map::TempoPoint {
                    signature: Some(tempo_map::TimeSignature::COMMON),
                    ..tempo_map::TempoPoint::new(27.17 + 3.0 * 60.0 / 159.0, 159.0)
                },
            ],
        ),
        marks: marker::Marks::from_parts(
            [],
            [
                marker::Region::new(marker::MarkId(1), 0.0, 12.0, "intro"),
                marker::Region::new(marker::MarkId(2), 12.0, 30.0, "verse"),
            ],
            [],
        ),
        ..project::Parts::default()
    };
    parts.show.library.name = "Ignition".into();
    project::ProjectState::from(parts)
}

/// The show it's a part of, made up: 120 bpm for its first song, the light
/// show's 159 (and its 3/4 bar) from its marker at 100 s, the song's
/// recording there on the show's own Reference.
fn the_show() -> project::ProjectState {
    let reference = track::TrackId(1);
    let at = 100.0;
    project::ProjectState::from(project::Parts {
        tracks: vec![track::Track::new(reference, "SONG REFERENCE").into()],
        items: vec![item::Item::new(item::ItemId(1), reference, "audio", at + 2.877, 30.0)],
        tempo: tempo_map::TempoMap::from_points(
            120.0,
            tempo_map::TimeSignature::COMMON,
            [
                tempo_map::TempoPoint::new(at, 159.0),
                tempo_map::TempoPoint {
                    signature: Some(tempo_map::TimeSignature::new(3, 4)),
                    ..tempo_map::TempoPoint::new(at + 27.17, 159.0)
                },
                tempo_map::TempoPoint {
                    signature: Some(tempo_map::TimeSignature::COMMON),
                    ..tempo_map::TempoPoint::new(at + 27.17 + 3.0 * 60.0 / 159.0, 159.0)
                },
            ],
        ),
        marks: marker::Marks::from_parts(
            [
                marker::Marker::new(marker::MarkId(1), at, "Out Of The Black"),
                marker::Marker::new(marker::MarkId(2), at + 40.0, "SONG END"),
            ],
            [],
            [],
        ),
        ..project::Parts::default()
    })
}

#[test]
fn a_light_show_lays_into_the_show_where_its_part_starts() {
    let (show, song) = (the_show(), light_show());
    let part = crate::show::part_of(&show, "Out Of The Black").unwrap();
    let laid = crate::show::lay_in(&show, &song, part.start).unwrap();
    // Its lighting tracks, in their folder; its recording left to the show's own.
    assert_eq!(
        (laid.tracks.as_slice(), laid.left.as_slice()),
        (&["Ignition".to_owned(), "Wash".to_owned()][..], &["Reference".to_owned()][..])
    );
    let tracks = laid.project.tracks.all();
    let wash = tracks.iter().find(|t| t.name == "Wash").unwrap();
    assert_eq!(
        tracks.iter().find(|t| Some(t.id) == wash.parent).map(|t| t.name.as_str()),
        Some("Ignition")
    );
    assert_eq!(
        laid.project.items.all().iter().filter(|i| i.kind == "audio").count(),
        1,
        "the show's recording, not a second"
    );
    // The show's own timeline is as it was: its tempo map and its markers.
    assert_eq!(laid.project.tempo, show.tempo);
    assert!(show.marks.markers().iter().all(|m| laid.project.marks.markers().contains(m)));
    // The song's sections at its place; its show library with it.
    let regions: Vec<(f64, f64, &str)> = laid
        .project
        .marks
        .regions()
        .iter()
        .map(|r| (r.start, r.end, r.name.as_str()))
        .collect();
    assert_eq!(regions, [(100.0, 112.0, "intro"), (112.0, 130.0, "verse")]);
    assert!(laid.lighting && laid.project.show.library.name == "Ignition");
    assert!(laid.tempo_apart < 1e-6, "{}", laid.tempo_apart);
    // Its lighting item where it was in the song, moved by the part's start, as it was otherwise.
    let lit: Vec<&item::Item> = laid.project.items.all().iter().filter(|i| i.kind == "lighting").collect();
    let own = &song.items.all()[0];
    assert_eq!(lit.len(), 1);
    assert_eq!(lit[0].position, own.position + part.start);
    assert_eq!(
        (lit[0].length, lit[0].offset, &lit[0].data, lit[0].track),
        (own.length, own.offset, &own.data, wash.id)
    );
}

#[test]
fn a_light_show_on_another_clock_than_the_shows_is_refused() {
    let mut song = light_show();
    song.tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let laid = crate::show::lay_in(&the_show(), &song, 100.0);
    assert!(
        matches!(laid, Err(crate::show::LayError::Tempo { apart }) if apart > 1.0),
        "{laid:?}"
    );
}

#[test]
fn a_light_show_isnt_laid_over_a_shows_own_lighting() {
    let mut show = project::Parts::from(the_show());
    show.show.library.name = "Another rig".into();
    let laid = crate::show::lay_in(&project::ProjectState::from(show), &light_show(), 100.0);
    assert_eq!(laid.err(), Some(crate::show::LayError::Lighting("show library")));
}

#[test]
fn a_song_the_show_marks_is_a_part_of_it_even_with_a_session_of_its_own() {
    use crate::plan::Shape;
    let part = setlist::Part {
        start: 3846.609,
        end: 4173.61,
    };
    assert_eq!(
        Shape::of(Some(part), true),
        Shape::PartOf(part),
        "a light show besides: laid into the show"
    );
    assert_eq!(Shape::of(Some(part), false), Shape::PartOf(part));
    assert_eq!(Shape::of(None, true), Shape::Own);
    assert_eq!(Shape::of(None, false), Shape::Nothing);
}

#[test]
fn the_clocks_are_compared_only_as_far_as_the_song_goes() {
    // The show's next song, at 60 bpm, from where the light show's last item ends.
    let song = light_show();
    let end = song
        .items
        .all()
        .iter()
        .map(|item| item.position + item.length)
        .fold(0.0_f64, f64::max);
    let mut show = the_show();
    show.tempo = show
        .tempo
        .apply(&tempo_map::TempoAction::AddTempoPoint {
            point: tempo_map::TempoPoint::new(100.0 + end, 60.0),
        })
        .unwrap();
    assert!(
        crate::show::tempo_apart(&show, &song, 100.0) < 1e-6,
        "the next song's clock isn't the song's"
    );
}

#[test]
fn a_regions_name_says_its_kind_as_old_studio_read_it() {
    use crate::sections::kind_of;
    use chord_chart::sections::SectionType;
    let pre_chorus = Some(SectionType::Pre(Box::new(SectionType::Chorus)));
    assert_eq!(kind_of("Verse 1"), Some(SectionType::Verse));
    assert_eq!(kind_of("Pre-Chorus 1"), pre_chorus);
    assert_eq!(kind_of("pre chorus"), pre_chorus, "joined before the trailing word: not a chorus");
    assert_eq!(kind_of("PRE"), pre_chorus);
    assert_eq!(kind_of("TAG"), Some(SectionType::Tag));
    assert_eq!(kind_of("Outro"), Some(SectionType::Outro));
    assert_eq!(kind_of("VS 2:"), Some(SectionType::Verse));
    assert_eq!(kind_of("drum solo"), Some(SectionType::Solo));
    assert_eq!(kind_of("pre chorus/drum solo"), pre_chorus, "named for the first of two");
    assert_eq!(kind_of("Count In"), Some(SectionType::CountIn));
    assert_eq!(kind_of("Sleigh Ride"), None);
    assert_eq!(kind_of(""), None);
}

#[test]
fn the_sections_are_coloured_by_kind_and_nothing_else_is() {
    use crate::sections::{colour_of, coloured};
    use chord_chart::sections::SectionType;
    let region = |id: u64, start: f64, name: &str, lane: Option<u32>| marker::Region {
        lane,
        ..marker::Region::new(marker::MarkId(id), start, start + 10.0, name)
    };
    let project = project::ProjectState::from(project::Parts {
        marks: marker::Marks::from_parts(
            [marker::Marker::new(marker::MarkId(9), 0.0, "Verse marker")],
            [
                region(1, 0.0, "Verse 1", None),
                region(2, 10.0, "Chorus", Some(1)),
                region(3, 20.0, "Sleigh Ride", None),
                region(4, 0.0, "Verse", Some(0)),
                region(5, 30.0, "Count In", None),
            ],
            [],
        ),
        ..project::Parts::default()
    });
    let (done, changed) = coloured(&project);
    let colour = |id: u64| done.marks.region(marker::MarkId(id)).unwrap().color;
    assert_eq!(changed, 3);
    assert_eq!(colour(1), Some(colour_of(&SectionType::Verse)));
    assert_eq!(colour(2), Some(colour_of(&SectionType::Chorus)), "the SECTIONS lane");
    assert_eq!(colour(3), None, "a name that names no kind");
    assert_eq!(colour(4), None, "the SONG lane isn't a section");
    assert_eq!(colour(5), Some(0x00EC_4899), "a count-in in the COUNT-IN marker's colour");
    assert_ne!(colour_of(&SectionType::Verse), colour_of(&SectionType::Chorus));
    assert_eq!(done.marks.markers(), project.marks.markers(), "markers untouched");
    assert_eq!(coloured(&done).1, 0, "coloured once");
}

/// A show as a Live set saved as a REAPER project keeps its section cards:
/// named, empty MIDI items on its `SECTIONS +CC` track (one unnamed, one
/// on another track: not cards).
const SHOW_WITH_CARDS: &str = r#"<REAPER_PROJECT 0.1 "7.0" 1700000000
  TEMPO 120 4 4
  MARKER 1 0 "First Song" 0 0 0 B "" 0
  MARKER 2 60 "SONG END" 0 0 0 B "" 0
  <TRACK
    NAME "SECTIONS +CC"
    <ITEM
      POSITION 30
      LENGTH 30
      NAME " Chorus "
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
    <ITEM
      POSITION 0
      LENGTH 30
      NAME "Verse 1"
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
    <ITEM
      POSITION 60
      LENGTH 4
      NAME ""
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
  >
  <TRACK
    NAME CLICK
    <ITEM
      POSITION 0
      LENGTH 60
      NAME Click
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
  >
>
"#;

#[test]
fn a_shows_sections_are_its_cards_as_old_studio_read_them() {
    let cards = crate::show::cards(SHOW_WITH_CARDS);
    let read: Vec<(f64, f64, &str)> = cards.iter().map(|c| (c.start, c.end, c.name.as_str())).collect();
    assert_eq!(
        read,
        [(0.0, 30.0, "Verse 1"), (30.0, 60.0, "Chorus")],
        "in order, trimmed; unnamed and other tracks' items aren't cards"
    );
    let show = session::from_rpp(SHOW_WITH_CARDS, Path::new("/here")).unwrap().project;
    let (with, added) = crate::show::with_cards(&show, &cards);
    assert_eq!(added, 2);
    let regions: Vec<(f64, f64, &str)> = with.marks.regions().iter().map(|r| (r.start, r.end, r.name.as_str())).collect();
    assert_eq!(regions, [(0.0, 30.0, "Verse 1"), (30.0, 60.0, "Chorus")]);
    assert_eq!(with.marks.markers(), show.marks.markers(), "the songs' markers as they were");
}

#[test]
fn a_song_laid_in_brings_its_sections_in_place_of_the_shows_cards() {
    let show = the_show();
    let cards = [
        crate::show::Card {
            start: 90.0,
            end: 100.0,
            name: "Outro".into(),
        },
        crate::show::Card {
            start: 100.0,
            end: 110.0,
            name: "Intro".into(),
        },
        crate::show::Card {
            start: 110.0,
            end: 132.0,
            name: "Verse".into(),
        },
        crate::show::Card {
            start: 140.0,
            end: 150.0,
            name: "Next".into(),
        },
    ];
    let (show, _) = crate::show::with_cards(&show, &cards);
    let laid = crate::show::lay_in(&show, &light_show(), 100.0).unwrap();
    let regions: Vec<(f64, f64, &str)> = laid
        .project
        .marks
        .regions()
        .iter()
        .map(|r| (r.start, r.end, r.name.as_str()))
        .collect();
    assert_eq!(
        regions,
        [
            (90.0, 100.0, "Outro"),
            (100.0, 112.0, "intro"),
            (112.0, 130.0, "verse"),
            (140.0, 150.0, "Next")
        ]
    );
    assert_eq!(laid.replaced, 2, "the cards in its stretch");
}

/// A show as the recital's REAPER project has it: tracks named by family
/// (`VOX - `, `SYNTHS - `…), REAPER's default colours (one set by hand), a
/// folder opened and never closed, every track with an item.
const SHOW_TRACKS: &str = r#"<REAPER_PROJECT 0.1 "7.0" 1700000000
  TEMPO 120 4 4
  MARKER 1 0 "First Song" 0 0 0 B "" 0
  MARKER 2 10 "SONG END" 0 0 0 B "" 0
  <TRACK
    NAME "SONG REFERENCE Reference +G:REFERENCE"
    PEAKCOL 16738740
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "SONG REFERENCE Reference +G:REFERENCE"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "VOX - Lead"
    PEAKCOL 8388863
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "VOX - Lead"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "SYNTHS - PADS"
    PEAKCOL 16711680
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "SYNTHS - PADS"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "BASS - SUB"
    PEAKCOL 16777471
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "BASS - SUB"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "DRUMS - KICK"
    PEAKCOL 16711680
    <ITEM
      POSITION 0
      LENGTH 10
      NAME "DRUMS - KICK"
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "[Group] Ghosts +G:GHOSTS"
    ISBUS 1 1
  >
>
"#;

#[test]
fn what_a_shows_tracks_carry_of_their_look_is_said() {
    let notes = crate::show::track_look_notes(SHOW_TRACKS);
    assert!(
        notes[0].starts_with("track colours: 1 of 6 set by hand; 4 REAPER's default"),
        "{notes:?}"
    );
    assert!(
        notes[2].starts_with("folders: 1 opened, 0 closed (folders never closed"),
        "{notes:?}"
    );
}

/// A show of two songs as a Live set saved as a REAPER project: One from 0
/// to its SONG END at 10, Two from 10.5 to its SONG END at 30, an AbleSet
/// section marker (`>`) inside Two; the tempo 120, 90 from Two's start, 100
/// at 20; a recording from 9 s to 12 s (over Two's start), a part from
/// 20 s to 35 s (over Two's end), One's own from 0 to 5 s; and the section
/// cards: Two's count-in, a card named for Two, a chorus, and the count-in
/// of a song after Two (inside Two's stretch, the next song's).
const TWO_SONGS: &str = r#"<REAPER_PROJECT 0.1 "7.0" 1700000000
  TEMPO 120 4 4
  <TEMPOENVEX
    PT 0 120 1
    PT 10.5 90 1
    PT 20 100 1
  >
  MARKER 1 0 "One" 0 0 0 B "" 0
  MARKER 2 10 "SONG END" 0 0 0 B "" 0
  MARKER 3 10.5 "Two" 0 0 0 B "" 0
  MARKER 4 15 ">" 0 0 0 B "" 0
  MARKER 5 30 "SONG END" 0 0 0 B "" 0
  <TRACK
    NAME "SECTIONS +CC"
    <ITEM
      POSITION 10.5
      LENGTH 2
      NAME "Count In"
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
    <ITEM
      POSITION 12.5
      LENGTH 7.5
      NAME "TWO"
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
    <ITEM
      POSITION 20
      LENGTH 9
      NAME Chorus
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
    <ITEM
      POSITION 29
      LENGTH 1
      NAME "COUNT-IN"
      <SOURCE MIDI
        HASDATA 0 960 QN
      >
    >
  >
  <TRACK
    NAME "SONG REFERENCE"
    <ITEM
      POSITION 0
      LENGTH 5
      NAME "One mix"
      <SOURCE WAVE
        FILE "one.wav"
      >
    >
    <ITEM
      POSITION 9
      LENGTH 3
      NAME "Two mix"
      <SOURCE WAVE
        FILE "two.wav"
      >
    >
  >
  <TRACK
    NAME "SYNTHS - PADS"
    <ITEM
      POSITION 20
      LENGTH 15
      NAME Pad
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
>
"#;

/// The show as the import makes it, Two's recording given fades.
fn two_songs() -> project::ProjectState {
    let show = session::from_rpp(TWO_SONGS, Path::new("/here")).unwrap().project;
    let (show, _) = crate::show::with_cards(&show, &crate::show::cards(TWO_SONGS));
    let mut parts = project::Parts::from(show);
    for item in parts.items.iter_mut().filter(|i| (i.position - 9.0).abs() < 1e-9) {
        item.fade_in.seconds = 0.5;
        item.fade_out.seconds = 0.25;
    }
    project::ProjectState::from(parts)
}

#[test]
fn a_song_is_cut_from_the_show_from_its_own_zero_as_old_studio_split_it() {
    let show = two_songs();
    let part = crate::show::part_of(&show, "Two").expect("the show marks Two");
    assert_eq!((part.start, part.end), (10.5, 30.0));
    let two = crate::show::cut(&show, part, "Two");
    // Its items, cut at its edges: the recording over its start begins at
    // its zero 1.5 s into its file, its fade-in gone (the cut edge), its
    // fade-out kept; the part over its end stops at its end, its fade-out
    // gone; One's own isn't in it.
    let items: Vec<(f64, f64, f64)> = two
        .items
        .all()
        .iter()
        .filter(|i| i.kind != "midi" || i.length > 9.0)
        .map(|i| (i.position, i.length, i.offset))
        .collect();
    let audio = two.items.all().iter().find(|i| i.kind == "audio").expect("Two's recording");
    assert_eq!((audio.position, audio.length, audio.offset), (0.0, 1.5, 1.5), "{items:?}");
    assert_eq!((audio.fade_in.seconds, audio.fade_out.seconds), (0.0, 0.25));
    assert_eq!(
        two.items.all().iter().filter(|i| i.kind == "audio").count(),
        1,
        "One's recording isn't Two's"
    );
    let pad = two
        .items
        .all()
        .iter()
        .find(|i| i.position > 9.0 && i.kind == "midi" && i.length > 9.0)
        .expect("the pad");
    assert!(
        (pad.position - 9.5).abs() < 1e-9 && (pad.length - 10.0).abs() < 1e-9 && pad.offset == 0.0,
        "{pad:?}"
    );
    // Its marks: its own marker and the section marker moved; the count-in
    // before its first section the COUNT-IN, SONGSTART where it ends; its
    // end SONGEND and =END; the show's SONG END not.
    let markers: Vec<(String, f64)> = two.marks.markers().iter().map(|m| (m.name.clone(), m.at)).collect();
    let at = |name: &str| markers.iter().find(|(n, _)| n == name).map(|(_, at)| *at);
    assert_eq!(
        (at("Two"), at(">"), at("COUNT-IN"), at("SONGSTART"), at("SONGEND"), at("=END")),
        (Some(0.0), Some(4.5), Some(0.0), Some(2.0), Some(19.5), Some(19.5)),
        "{markers:?}"
    );
    assert_eq!(at("SONG END"), None);
    // Its sections: the card named for it its Intro; the next song's
    // count-in not one of them.
    let regions: Vec<(f64, f64, &str)> = two.marks.regions().iter().map(|r| (r.start, r.end, r.name.as_str())).collect();
    assert_eq!(regions, [(2.0, 9.5, "Intro"), (9.5, 18.5, "Chorus")]);
    // Its tempo: what was in force at its start from 0, then its own change.
    assert_eq!(two.tempo.tempo_at(time::Seconds(0.0)), 90.0);
    assert_eq!(two.tempo.tempo_at(time::Seconds(9.6)), 100.0);
    assert_eq!(two.tempo.points().iter().map(|p| p.at).collect::<Vec<_>>(), [9.5]);
    // Every track kept, as old Studio kept them.
    assert_eq!(two.tracks.all().len(), show.tracks.all().len());
}

/// Fire in the recital: its 120 point saved 3e-13 s after its marker, the
/// show at 107 before it. The song starts at 120, not 107.
#[test]
fn a_tempo_point_a_hair_after_a_songs_marker_is_its_starting_tempo() {
    let mut parts = project::Parts::from(two_songs());
    let point = tempo_map::TempoPoint::new;
    parts.tempo = tempo_map::TempoMap::from_points(
        107.0,
        Default::default(),
        [point(10.5 + 3e-13, 120.0), point(20.0, 140.0), point(30.0, 107.0)],
    );
    let show = project::ProjectState::from(parts);
    let two = crate::show::cut(&show, setlist::Part { start: 10.5, end: 30.0 }, "Two");
    assert_eq!(two.tempo.tempo_at(time::Seconds(0.0)), 120.0);
    assert_eq!(
        two.tempo.points().iter().map(|p| (p.at, p.bpm)).collect::<Vec<_>>(),
        [(9.5, 140.0)],
        "the start's point not a change, the end's not in it"
    );
}

#[test]
fn a_song_cut_from_the_show_is_as_long_as_its_stretch() {
    let show = two_songs();
    let one = crate::show::cut(&show, crate::show::part_of(&show, "One").unwrap(), "One");
    assert_eq!(one.end(), 10.0, "=END at its length");
    assert_eq!(
        one.items.all().iter().filter(|i| i.kind == "audio").count(),
        2,
        "One's recording, and Two's from 9 s (it sounds before 10)"
    );
}

/// She's American's drums: one item following the show's tempo by stretch
/// markers. Cut from the show, every marker moves with the cut, so each
/// second of its audio still plays where it did; those far outside go.
#[test]
fn a_cut_item_keeps_its_stretch_markers_where_they_were() {
    let mut parts = project::Parts::from(two_songs());
    let recording = parts
        .items
        .iter_mut()
        .find(|i| i.kind == "audio" && (i.position - 9.0).abs() < 1e-9)
        .expect("Two's recording");
    let pin = item::StretchMarker::new;
    recording.stretch_markers = vec![pin(0.0, 0.0), pin(1.0, 0.8), pin(2.0, 1.6), pin(3.0, 2.6)];
    let show = project::ProjectState::from(parts);
    let two = crate::show::cut(&show, setlist::Part { start: 10.5, end: 30.0 }, "Two");
    let audio = two.items.all().iter().find(|i| i.kind == "audio").expect("Two's recording");
    let kept: Vec<(f64, f64)> = audio.stretch_markers.iter().map(|m| (m.position, m.source)).collect();
    assert_eq!(
        kept,
        [(-0.5, 0.8), (0.5, 1.6), (1.5, 2.6)],
        "moved 1.5 s earlier, the one before 0 that still shapes it kept"
    );
}

#[test]
fn a_songs_chart_sits_at_the_top_under_the_guide() {
    let t = |id: u64, name: &str, parent: Option<u64>| track::Track {
        parent: parent.map(track::TrackId),
        ..track::Track::new(track::TrackId(id), name)
    };
    let project = project::ProjectState::from(project::Parts {
        tracks: vec![
            t(1, "Guide", None).into(),
            t(2, "Click", Some(1)).into(),
            t(3, "Drums", None).into(),
            t(4, "Kick", Some(3)).into(),
            t(5, "Chart", None).into(),
            t(6, "CHORD", Some(5)).into(),
            t(7, "Lyrics", Some(5)).into(),
        ],
        ..project::Parts::default()
    });
    let moved = crate::chart::chart_at_the_top(&project);
    let order: Vec<(&str, Option<u64>)> = moved
        .tracks
        .all()
        .iter()
        .map(|t| (t.name.as_str(), t.parent.map(|p| p.0)))
        .collect();
    assert_eq!(
        order,
        [
            ("Guide", None),
            ("Click", Some(1)),
            ("Chart", None),
            ("CHORD", Some(5)),
            ("Lyrics", Some(5)),
            ("Drums", None),
            ("Kick", Some(3))
        ]
    );
    let none = project::ProjectState::from(project::Parts {
        tracks: vec![t(1, "Drums", None).into()],
        ..project::Parts::default()
    });
    assert_eq!(
        crate::chart::chart_at_the_top(&none).tracks.all(),
        none.tracks.all(),
        "no chart: as it was"
    );
}
