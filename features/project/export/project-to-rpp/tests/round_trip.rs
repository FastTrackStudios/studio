//! A REAPER project read, written and read again is the same project, for
//! every session fixture in the tree (`rpp`'s `tests/fixtures/sessions`);
//! writing it again gives the same text; and what the writer can't hold is
//! listed, never dropped.

use std::path::Path;

use project::ProjectState;
use project_to_rpp::{What, write};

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
