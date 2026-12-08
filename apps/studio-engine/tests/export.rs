//! `project_export.export_project`, served: the song written as a REAPER
//! project beside its session's own file, the file read back by the REAPER
//! import being the same project; a name that's a path refused.

use std::path::Path;

use project::{Project as _, ProjectState};
use studio_engine::{Config, Output};

fn run(engine: &studio_engine::Engine, body: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let body: action_call::Value = serde_json::from_value(body).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request"))
}

#[test]
fn the_song_is_written_as_a_reaper_project_beside_its_file_and_reads_back_the_same() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("Song");
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    engine.new_session(&song).expect("a session");
    let r1 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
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
