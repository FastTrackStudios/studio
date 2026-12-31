//! Another program's project opened as a song: each kind Open takes
//! (`project_import::ImportSource`), from the converters' own fixtures.

use project::Project as _;
use std::path::{Path, PathBuf};

use super::studio_parts;
use crate::{Config, Open, OpenError, Output};

fn engine() -> crate::Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine")
}

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../features/project").join(path)
}

const ABLETON: &str = "convert/daw-convert-ableton/tests/fixtures/ableton/LucidDreaming.als";
const PRO_TOOLS: &str = "convert/daw-convert-protools/tests/fixtures/protools/folder-nesting.ptx";
const LOGIC: &str = "convert/daw-convert-logic/tests/fixtures/tempo_meter_audio.logicx";
const AAF: &str = "convert/daw-convert-interchange/tests/fixtures/aaf/DR_Markers.aaf";
const DAWPROJECT: &str = "convert/daw-convert-interchange/tests/fixtures/dawproject/test-complex.dawproject";

/// By way of REAPER's project: the tracks and items the converter gives.
#[test]
fn a_project_of_each_program_opens_with_its_tracks_and_items() {
    for path in [ABLETON, PRO_TOOLS, LOGIC, AAF] {
        let path = fixture(path);
        let engine = engine();
        let opened = engine.open(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        let Open::Imported(_) = opened else {
            panic!("{}: {opened:?}", path.display());
        };
        let text = daw_convert::convert_to_rpp(&path.to_string_lossy()).expect("it converts");
        let file = rpp::parse_project_text(&text).expect("it parses");
        let state = engine.project.state();
        let names: Vec<&str> = state.tracks.all().iter().map(|track| track.name.as_str()).collect();
        let theirs: Vec<&str> = file.tracks.iter().map(|track| track.name.as_str()).collect();
        assert_eq!(names, theirs, "{}", path.display());
        assert!(!names.is_empty(), "{}", path.display());
        let items: usize = file.tracks.iter().map(|track| track.items.len()).sum();
        assert_eq!(state.items.all().len(), items, "{}", path.display());
    }
}

#[test]
fn a_dawproject_opens_from_its_folder_and_is_left_as_it_was() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("Shore.dawproject");
    std::fs::copy(fixture(DAWPROJECT), &file).expect("copied");
    let before = std::fs::read(&file).expect("reads");
    let engine = engine();
    engine.open(&file).expect("it opens");
    let read = interchange::dawproject::read_project(&file).expect("it reads");
    let theirs = dawproject_to_project::open(&read, dawproject_to_project::Files::AS_NAMED).project;
    let state = engine.project.state();
    assert_eq!(state.tracks, theirs.tracks);
    assert_eq!(state.items.all().len(), theirs.items.all().len());
    assert_eq!(std::fs::read(&file).expect("reads"), before);
}

/// A Logic project is a folder: not a session's, and a session's isn't its.
#[test]
fn a_logic_project_is_no_session_folder() {
    let dir = tempfile::tempdir().expect("a folder");
    assert!(crate::is_session_folder(dir.path()));
    assert!(!crate::is_session_folder(&fixture(LOGIC)));
    assert!(!crate::is_session_folder(&fixture(ABLETON)));
}

#[test]
fn what_isnt_the_program_it_says_is_refused_and_the_song_stays() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = engine();
    engine.open(&fixture(ABLETON)).expect("it opens");
    let before = engine.project.state();
    for ending in ["rpp", "als", "ptx", "aaf", "dawproject"] {
        let file = dir.path().join(format!("Song.{ending}"));
        std::fs::write(&file, "nothing of the kind").expect("written");
        let refused = engine.open(&file);
        assert!(matches!(refused, Err(OpenError::NotImported { .. })), "{ending}: {refused:?}");
        let gone = engine.open(&dir.path().join(format!("Gone.{ending}")));
        assert!(matches!(gone, Err(OpenError::Read { .. })), "{ending}: {gone:?}");
    }
    assert_eq!(engine.project.state(), before);
}

/// An app that imports nothing names what the file is.
#[test]
fn an_app_with_no_import_part_says_whose_it_is() {
    let engine = crate::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    let refused = engine.open(&fixture(ABLETON)).expect_err("no import part");
    assert!(
        refused
            .to_string()
            .contains("an Ableton Live set, and this app doesn't import them"),
        "{refused}"
    );
}
