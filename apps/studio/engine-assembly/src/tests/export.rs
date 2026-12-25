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
    // Saved by REAPER since: that one is kept beside the new one.
    let saved = "<REAPER_PROJECT 0.1 \"7.22/linux-x86_64\" 1766600000\n>\n";
    std::fs::write(dir.path().join("Song (Studio).RPP"), saved).expect("saved by REAPER");
    run(&engine, serde_json::json!({"action": "project_export.export_project"})).expect("exported again");
    let kept = dir.path().join("Song (Studio) changed in REAPER 1.RPP");
    assert_eq!(std::fs::read_to_string(kept).expect("kept"), saved);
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
