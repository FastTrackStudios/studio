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
    assert_eq!((songs[0].key.as_deref(), songs[0].tempo, songs[0].meter.as_deref()), (Some("A"), Some(83.0), Some("3/4")));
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
    let LibraryAction::PutSong { folder, .. } = &library[0] else { panic!() };
    assert_eq!(folder.as_ref().map(ToString::to_string).as_deref(), Some("Silent Night"));
    let pieces: Vec<String> = setlist
        .iter()
        .skip(1)
        .map(|action| match action {
            SetlistAction::AddEntry { piece: Piece::Section { name }, .. } => format!("[{name}]"),
            SetlistAction::AddEntry { piece: Piece::Song { title, .. }, .. } => title.clone(),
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
    assert!(matches!(session::from_rpp("hello", Path::new("/x")), Err(session::NotImported::NotAReaperProject(_))));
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

/// The session's song starts 2 s in (SONGSTART at 2): the chart, which
/// `chart_apply` lays from 0, is moved so its bar 1 is there, and its
/// sections then land on the session's own regions.
#[test]
fn a_chart_is_laid_with_its_bar_one_on_the_sessions_song_start() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    let charted = chart::lay(&imported.project, KF, None, "Song").unwrap();
    assert!((charted.moved - 2.0).abs() < 1e-9, "{}", charted.moved);
    assert!(charted.worst().unwrap() < 1e-9, "{:?}", charted.sections);
    let project = &charted.project;
    let song_start = project.marks.markers().iter().find(|m| m.name == chart_apply::SONG_START).unwrap();
    assert!((song_start.at - 2.0).abs() < 1e-9);
    // A bar starts on bar 1: the tempo map has a meter there.
    assert!(project.tempo.points().iter().any(|p| (p.at - 2.0).abs() < 1e-9 && p.signature.is_some()), "{:?}", project.tempo.points());
    // The song's own region still from 0, the sections where the session's were.
    let song = project.marks.regions().iter().find(|r| r.lane == Some(chart_apply::SONG_LANE)).unwrap();
    assert_eq!(song.start, 0.0);
    let verse = project.marks.regions().iter().find(|r| r.lane == Some(chart_apply::SECTIONS_LANE) && r.start > 5.0).unwrap();
    assert!((verse.start - 10.0).abs() < 1e-9, "{verse:?}");
    // The chart's items start with it, never before 0.
    assert!(project.items.all().iter().all(|item| item.position >= 0.0));
}

/// Laid again over the song it was laid over (the import run again on its
/// own output), it lands in the same place.
#[test]
fn a_chart_laid_twice_lands_once() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    let once = chart::lay(&imported.project, KF, None, "Song").unwrap();
    let twice = chart::lay(&once.project, KF, None, "Song").unwrap();
    let places = |project: &project::ProjectState| {
        let mut regions: Vec<(String, u64, u64)> =
            project.marks.regions().iter().map(|r| (r.name.clone(), (r.start * 1e6).round() as u64, (r.end * 1e6).round() as u64)).collect();
        regions.sort();
        (regions, project.tempo.clone(), project.items.all().iter().map(|i| (i.track, (i.position * 1e6).round() as u64)).collect::<Vec<_>>())
    };
    assert_eq!(places(&once.project), places(&twice.project));
}

#[test]
fn a_chart_that_doesnt_read_is_refused_with_the_parsers_words() {
    let imported = session::from_rpp(RPP, Path::new("/songs/Song")).unwrap();
    assert!(chart::lay(&imported.project, "", None, "Song").is_err());
}
