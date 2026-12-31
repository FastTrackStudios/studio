//! `project_export.export_project`, served: the song written as a REAPER
//! project beside its session's own file, the file read back by the REAPER
//! import being the same project; a name that's a path refused.

use super::studio_parts;
use std::path::Path;

use crate::{Config, Output};
use project::{Project as _, ProjectState};

fn run(engine: &crate::Engine, body: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let body: action_call::Value = serde_json::from_value(body).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request"))
}

#[test]
fn the_song_is_written_as_a_reaper_project_beside_its_file_and_reads_back_the_same() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("Song");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.new_session(&song).expect("a session");
    let r1 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
    engine.open(&r1).expect("R1 imports");
    engine.save().expect("saved");

    let exported = run(&engine, serde_json::json!({"action": "project_export.export_project"}))
        .expect("exported")
        .expect("an answer");
    let file = song.join("Song (Studio).RPP");
    assert_eq!(exported["file"], file.display().to_string());
    assert_eq!(exported["tracks"], 3);
    assert_eq!(exported["not_written"], serde_json::json!([]), "everything in R1 is written");
    let text = std::fs::read_to_string(&file).expect("the file is there");
    let file = rpp::parse_project_text(&text).expect("it parses");
    let read = ProjectState::default()
        .apply_all(&rpp_to_project::open(&file).actions)
        .expect("it builds");
    assert_eq!(read, engine.project.state(), "the REAPER project reads back as the song");

    let refused = run(
        &engine,
        serde_json::json!({"action": "project_export.export_project", "name": "../elsewhere"}),
    );
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::ProjectExport(project_export::ExportError::NotAFileName { .. }))
        ),
        "{refused:?}"
    );
}

/// Asked as a DAWproject: beside the song too, over its own last export,
/// and read back with the song's tracks, items and markers.
#[test]
fn the_song_is_written_as_a_dawproject_and_reads_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("Song");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.new_session(&song).expect("a session");
    let r1 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
    engine.open(&r1).expect("R1 imports");
    engine.save().expect("saved");
    let export = || {
        let exported = run(
            &engine,
            serde_json::json!({"action": "project_export.export_project", "format": "dawproject"}),
        )
        .expect("exported")
        .expect("an answer");
        std::path::PathBuf::from(exported["file"].as_str().expect("a file"))
    };
    let file = export();
    assert_eq!(file, song.join("Song (Studio).dawproject"));
    let read = interchange::dawproject::read_project(&file).expect("it parses");
    let opened = dawproject_to_project::open(&read, dawproject_to_project::Files::AS_NAMED);
    let state = engine.project.state();
    let names = |state: &ProjectState| state.tracks.all().iter().map(|track| track.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&opened.project), names(&state));
    assert_eq!(opened.project.items.all().len(), state.items.all().len());
    assert_eq!(
        opened.project.marks.markers().len(),
        state.marks.markers().len() + state.marks.regions().len()
    );

    add_track(&engine, 90);
    assert_eq!(export(), file, "as we left it: written over");
    let mut changed = std::fs::read(&file).expect("reads");
    changed.push(0);
    std::fs::write(&file, &changed).expect("saved elsewhere");
    add_track(&engine, 91);
    assert_eq!(export(), song.join("Song (Studio) 2.dawproject"), "somebody's now: beside it");
    assert_eq!(std::fs::read(&file).expect("still there"), changed);
}

/// Opened from a REAPER project and not saved as a session: written beside
/// that project, which itself is never written over.
#[test]
fn a_song_open_from_a_reaper_project_is_written_beside_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let r1 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
    let opened = dir.path().join("Song.RPP");
    std::fs::copy(&r1, &opened).expect("copied");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.open(&opened).expect("it imports");
    let exported = run(&engine, serde_json::json!({"action": "project_export.export_project"}))
        .expect("exported")
        .expect("an answer");
    assert_eq!(exported["file"], dir.path().join("Song (Studio).RPP").display().to_string());
    run(&engine, serde_json::json!({"action": "project_export.export_project"})).expect("written over the last export");
    let another = dir.path().join("Song v2.RPP");
    std::fs::write(&another, "somebody's").expect("another project beside it");
    let refused = run(
        &engine,
        serde_json::json!({"action": "project_export.export_project", "name": "Song v2"}),
    );
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::ProjectExport(project_export::ExportError::FileExists { .. }))
        ),
        "{refused:?}"
    );
    assert_eq!(std::fs::read_to_string(&another).expect("still there"), "somebody's");
    let refused = run(
        &engine,
        serde_json::json!({"action": "project_export.export_project", "name": "song"}),
    );
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::ProjectExport(
                project_export::ExportError::WouldOverwriteSong { .. }
            ))
        ),
        "{refused:?}"
    );
}

/// A track added to the song, so its next export is another text.
fn add_track(engine: &crate::Engine, id: u64) {
    let track = track::Track::new(track::TrackId(id), format!("Track {id}"));
    engine
        .project
        .execute_all(vec![track::TrackAction::AddTrack { track }.into()])
        .expect("a track");
}

fn a_song(folder: &Path) -> crate::Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.new_session(folder).expect("a session");
    add_track(&engine, 1);
    engine
}

/// The export mixed in REAPER since is somebody's work: the next one goes
/// beside it, and then over itself.
#[test]
fn an_export_changed_since_is_kept_and_the_next_goes_beside_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("Song");
    let engine = a_song(&song);
    let export = || {
        let exported = run(&engine, serde_json::json!({"action": "project_export.export_project"}))
            .expect("exported")
            .expect("an answer");
        std::path::PathBuf::from(exported["file"].as_str().expect("a file"))
    };
    let first = song.join("Song (Studio).RPP");
    assert_eq!(export(), first);
    add_track(&engine, 2);
    assert_eq!(export(), first, "as we left it: written over");
    assert!(std::fs::read_to_string(&first).expect("reads").contains("Track 2"));

    let mixed = std::fs::read_to_string(&first).expect("reads").replace("Track 2", "Mixed");
    std::fs::write(&first, &mixed).expect("saved in REAPER");
    add_track(&engine, 3);
    let second = song.join("Song (Studio) 2.RPP");
    assert_eq!(export(), second, "and the answer says which");
    add_track(&engine, 4);
    assert_eq!(export(), second);
    assert!(std::fs::read_to_string(&second).expect("reads").contains("Track 4"));
    assert_eq!(std::fs::read_to_string(&first).expect("still there"), mixed);
}

#[test]
fn an_export_that_cant_be_written_leaves_the_last_one_whole() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("Song");
    let engine = a_song(&song);
    let export = || run(&engine, serde_json::json!({"action": "project_export.export_project"}));
    export().expect("exported");
    let file = song.join("Song (Studio).RPP");
    let last = std::fs::read_to_string(&file).expect("reads");
    // Where it's written first can't be: as a full disk would refuse it.
    std::fs::create_dir(song.join(".Song (Studio).RPP.partial")).expect("in its way");
    add_track(&engine, 2);
    let refused = export();
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::ProjectExport(project_export::ExportError::Unwritable { .. }))
        ),
        "{refused:?}"
    );
    assert_eq!(std::fs::read_to_string(&file).expect("still there"), last);
}

/// An app without the import part (Ignition) refuses the export and the
/// old-song import by name, and doesn't open a REAPER project.
#[test]
fn without_the_import_part_reaper_projects_and_old_songs_are_refused_by_name() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = crate::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.new_session(&dir.path().join("Song")).expect("a session");
    for body in [
        serde_json::json!({"action": "project_export.export_project"}),
        serde_json::json!({"action": "project_file.import_old_session", "from": "/old", "to": "/new"}),
    ] {
        let why = run(&engine, body.clone()).expect_err("no import part here").to_string();
        assert!(why.contains("import") && why.contains("this app doesn't have"), "{body}: {why}");
    }
    let r1 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
    let why = engine.open(&r1).expect_err("not opened").to_string();
    assert!(why.contains("doesn't import"), "{why}");
}
