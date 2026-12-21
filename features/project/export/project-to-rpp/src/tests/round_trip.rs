//! A REAPER project read, written and read again is the same project, for
//! every session fixture in the tree (`rpp`'s `tests/fixtures/sessions`);
//! writing it again gives the same text; and what the writer can't hold is
//! listed, never dropped.

use std::path::Path;

use crate::{What, write};
use project::ProjectState;

fn read(text: &str) -> ProjectState {
    let file = rpp::parse_project_text(text).expect("the text parses");
    ProjectState::default()
        .apply_all(&rpp_to_project::open(&file).actions)
        .expect("the project builds")
}

#[test]
fn every_session_fixture_reads_back_as_the_same_project() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/sessions");
    let mut names: Vec<_> = std::fs::read_dir(&fixtures)
        .expect("the fixtures")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "RPP"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 6, "the six session fixtures");
    for path in names {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let first = read(&std::fs::read_to_string(&path).expect("it reads"));
        let written = write(&first);
        assert_eq!(written.not_written, [], "{name}: everything in it is written");
        let second = read(&written.text);
        assert_eq!(second, first, "{name}: read, written and read again, the same project");
        assert_eq!(write(&second).text, written.text, "{name}: written again, the same text");
    }
}

#[test]
fn what_it_cannot_write_is_listed() {
    let text = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <TEMPOENVEX
    PT 0 120 0
    PT 4 90 0
  >
  <TRACK
    NAME "Synth"
    <ITEM
      POSITION 0
      LENGTH 2
      <SOURCE MIDI
        HASDATA 1 960 QN
        E 0 90 3c 60
        E 960 80 3c 00
      >
    >
  >
  <TRACK
    NAME "Bass"
    AUXRECV 0 0 1 0 0 0 0 0 0 -1:U 0 -1 ''
  >
>
"#;
    let written = write(&read(text));
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(said.iter().any(|what| matches!(what, What::TempoChanges { .. })), "{said:?}");
    assert!(
        said.iter().any(|what| matches!(what, What::Kind { kind } if kind == "midi")),
        "{said:?}"
    );
    assert!(said.iter().any(|what| matches!(what, What::Sends { count: 1 })), "{said:?}");
}

/// A folder whose tracks don't follow it can't be written as REAPER nests
/// folders (by order), and says so.
#[test]
fn a_folder_whose_tracks_dont_follow_it_is_listed() {
    use track::{Track, TrackId};
    let drums = Track::new(TrackId(1), "Drums");
    let bass = Track::new(TrackId(2), "Bass");
    let kick = Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(3), "Kick")
    };
    let project = ProjectState::from_parts([drums, bass, kick], []);
    let said: Vec<What> = write(&project).not_written.into_iter().map(|entry| entry.what).collect();
    assert!(said.contains(&What::FolderOrder), "{said:?}");
}

/// A track with an envelope of every kind the writer holds, an automation
/// item on its pool, and a mode (#1127's export).
const ENVELOPES: &str = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <POOLEDENV
    ID 3
    NAME ""
    SRCLEN 4
    PPT 0 0.25 0 0 0
    PPT 2 0.5 5 0 0 0 0.4
    PPT 4 0.75 0 0 0
  >
  <TRACK
    NAME "Vox"
    AUTOMODE 2
    <VOLENV2
      EGUID {11111111-1111-1111-1111-111111111111}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 80 0
      ARM 1
      DEFSHAPE 0 -1 -1
      VOLTYPE 1
      PT 0 1 0
      PT 1.5 0.5 5 0 0 0 -0.6
      PT 3 0.25 2
      PT 10 1 0
      POOLEDENVINST 3 4 4 0 1 0 0.5 1 1 0 0 1 0 0 0 0
    >
    <PANENV2
      EGUID {22222222-2222-2222-2222-222222222222}
      ACT 0 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
      PT 2 -0.25 1
    >
    <MUTEENV
      EGUID {33333333-3333-3333-3333-333333333333}
      ACT 1 -1
      VIS 0 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 1 -1 -1
      PT 0 1 1
      PT 4 0 1
    >
    <WIDTHENV
      EGUID {44444444-4444-4444-4444-444444444444}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 1 0
      PT 2 0 3
    >
    <VOLENV3
      EGUID {55555555-5555-5555-5555-555555555555}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
    >
  >
>
"#;

#[test]
fn an_import_then_export_keeps_every_point_shape_and_tension() {
    let first = read(ENVELOPES);
    assert_eq!(first.automation.envelopes().len(), 5, "the five envelopes read");
    let written = write(&first);
    assert_eq!(written.not_written, [], "every envelope is written:\n{}", written.text);
    for chunk in [
        "<VOLENV2",
        "<PANENV2",
        "<MUTEENV",
        "<WIDTHENV",
        "<VOLENV3",
        "VOLTYPE 1",
        "AUTOMODE 2",
    ] {
        assert!(written.text.contains(chunk), "{chunk} in:\n{}", written.text);
    }
    let second = read(&written.text);
    assert_eq!(second.automation, first.automation, "the same envelopes:\n{}", written.text);
    assert_eq!(second, first, "read, written and read again, the same project");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

#[test]
fn pooled_items_survive_a_round_trip() {
    let first = read(ENVELOPES);
    assert_eq!(first.automation_items.items().len(), 1);
    let written = write(&first);
    assert!(written.text.contains("<POOLEDENV"), "{}", written.text);
    assert!(written.text.contains("POOLEDENVINST 3 "), "{}", written.text);
    let second = read(&written.text);
    assert_eq!(
        second.automation_items, first.automation_items,
        "the same pool and item:\n{}",
        written.text
    );
}

#[test]
fn an_envelope_it_cannot_write_yet_is_listed() {
    let text = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <TRACK
    NAME "Vox"
  >
  <TRACK
    NAME "Bus"
    AUXRECV 0 0 1 0 0 0 0 0 0 -1:U 0 -1 ''
    <AUXVOLENV
      EGUID {33333333-3333-3333-3333-333333333333}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
    >
  >
>
"#;
    let project = read(text);
    assert_eq!(project.automation.envelopes().len(), 1, "the send's envelope read");
    let written = write(&project);
    assert!(!written.text.contains("AUXVOLENV"), "a send's envelope waits for the sends");
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(said.iter().any(|what| matches!(what, What::Envelopes { count: 1 })), "{said:?}");
}
