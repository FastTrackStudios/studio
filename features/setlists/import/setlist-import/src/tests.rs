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
    assert!((charted.song_start.0 - 2.0).abs() < 1e-9, "bar 1 on SONGSTART: {:?}", charted.song_start);
    assert!(charted.worst().unwrap() < 1e-9, "the chart's sections on the session's: {:?}", charted.sections);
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
        .map(|event| project.tempo.seconds_at(time::Beats(start + event.at as f64 / midi_item::TICKS_PER_QUARTER as f64)).0)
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
        let mut regions: Vec<(String, u64, u64)> =
            project.marks.regions().iter().map(|r| (r.name.clone(), (r.start * 1e6).round() as u64, (r.end * 1e6).round() as u64)).collect();
        regions.sort();
        (regions, project.tempo.clone(), project.items.all().iter().map(|i| (i.track, (i.position * 1e6).round() as u64)).collect::<Vec<_>>())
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
    assert_eq!(note.sets.iter().map(|s| (s.name.as_str(), s.songs.len())).collect::<Vec<_>>(), [("Act I", 2), ("Act II", 1)]);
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
    assert_eq!(part("Know Me (Extended)"), Some((123.0, 300.0)), "its arrangement aside; a `>` mark isn't an end");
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
    let show = plan::Planned { song: show, folder: "The Show".into(), has_session: true };
    let id = SetlistId("recital".into());
    let (_, library, setlist) = plan::plan_shaped(&note, &id, Some(&show), &|line| {
        if line.title.starts_with("Seven") { plan::Shape::Own } else { plan::Shape::PartOf(setlist::Part { start: 1.0, end: 2.0 }) }
    });
    let put: Vec<String> = library
        .iter()
        .filter_map(|action| match action {
            LibraryAction::PutSong { song, .. } => Some(song.title.clone()),
            LibraryAction::RemoveSong { .. } => None,
        })
        .collect();
    assert_eq!(put, ["Seven Nation Army", "The Show"], "the show once, the parts not as songs");
    let parts: Vec<(String, Option<setlist::Part>)> = setlist
        .iter()
        .filter_map(|action| match action {
            SetlistAction::AddEntry { piece: Piece::Song { song, title, part, .. }, .. } => Some((format!("{}:{title}", song.0), *part)),
            _ => None,
        })
        .collect();
    assert_eq!(parts[0], ("the-show:DTLA Cinematic Intro".into(), Some(setlist::Part { start: 1.0, end: 2.0 })));
    assert_eq!(parts[2].1, None);
}
