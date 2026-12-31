//! A set that plays writes its show down by itself (#1044).

use show_log::{Kind, ShowLogError, report::ShowReport};

use super::{
    within::{hear, playing},
    *,
};

/// `seconds` of the set heard, looked at every 50 ms as a window does.
fn on(engine: &Engine, seconds: f64) {
    for _ in 0..(seconds * 20.0).round() as usize {
        engine.link_tick(0);
        hear(engine, 0.05);
    }
    engine.link_tick(0);
}

fn read(engine: &Engine, name: &str) -> serde_json::Value {
    by_name(engine, serde_json::json!({ "action": name })).unwrap().unwrap()
}

#[test]
fn a_scripted_show_is_in_its_log_as_it_was_played() {
    let (engine, root) = playing(None, false);
    let run = |json| by_name(&engine, json);
    on(&engine, 2.6);
    run(serde_json::json!({"action": "vamp_section"})).unwrap();
    on(&engine, 4.5);
    run(serde_json::json!({"action": "release_vamp"})).unwrap();
    run(serde_json::json!({"action": "jump_to_section", "section": 4, "when": "end_of_section"})).unwrap();
    run(serde_json::json!({"action": "set_live", "on": true})).unwrap();
    run(serde_json::json!({"action": "go_to_song", "entry": 99})).unwrap_err();
    on(&engine, 2.9);
    run(serde_json::json!({"action": "close_setlist"})).unwrap();
    engine.link_tick(0);

    let report: ShowReport = serde_json::from_value(read(&engine, "get_show_report")).unwrap();
    assert_eq!((report.set.as_str(), report.ended, report.refused), ("Gig", true, 1));
    assert_eq!((report.gaps.as_slice(), report.lost_lines), (&[][..], 0));
    let songs: Vec<_> = report
        .songs
        .iter()
        .map(|song| (song.title.as_str(), song.sections.clone()))
        .collect();
    let section = |name: &str, times| (name.to_owned(), times);
    assert_eq!(
        songs,
        [
            ("One", vec![section("Intro", 1), section("Verse", 3), section("Outro", 1)]),
            ("Two", vec![section("Intro", 1)]),
        ]
    );

    let log = engine.show_log(0).unwrap();
    assert!(!log.on);
    assert!(Path::new(&log.file).starts_with(root.path().join("Show Logs")), "{}", log.file);
    let done: Vec<&str> = log
        .lines
        .iter()
        .filter_map(|line| match &line.kind {
            Kind::Action { name, refused: None, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        done,
        [
            "perform.vamp_section",
            "perform.release_vamp",
            "perform.jump_to_section",
            "perform.set_live",
            "perform.close_setlist"
        ]
    );
    // Each frame of the show is somewhere in a song: from where it was put,
    // at the speed it went.
    let frames: Vec<u64> = log.lines.iter().map(|line| line.frame).collect();
    assert!(frames.is_sorted(), "{frames:?}");
    let bars = log.lines.iter().filter(|line| matches!(line.kind, Kind::Bar(_))).count();
    assert!((9..=12).contains(&bars), "one a second for ten seconds: {bars}");
    let from = engine.show_log(log.next - 1).unwrap();
    assert_eq!(from.lines.last().map(|line| &line.kind), Some(&Kind::End));
    assert_eq!(from.lines.len(), 1);
}

#[test]
fn a_show_the_app_ended_in_reads_back_up_to_then() {
    let (engine, root) = playing(None, false);
    on(&engine, 2.5);
    // It goes with the set still open.
    drop(engine);
    let folder = std::fs::read_dir(root.path().join("Show Logs")).unwrap();
    let files: Vec<PathBuf> = folder.map(|file| file.unwrap().path()).collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let again = super::engine();
    again.open_setlists(Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    });
    let report = again.show_report().unwrap();
    assert!(!report.ended, "it was cut off");
    assert_eq!(report.songs[0].sections, [("Intro".to_owned(), 1), ("Verse".to_owned(), 1)]);
}

#[test]
fn a_log_stopped_by_hand_stays_so_till_the_next_set() {
    let (engine, root) = playing(None, false);
    let refused = |json| match by_name(&engine, json) {
        Err(actions::Refusal::ShowLog(why)) => why,
        other => panic!("{other:?}"),
    };
    let logs = || std::fs::read_dir(root.path().join("Show Logs")).map_or(0, Iterator::count);
    assert_eq!(
        refused(serde_json::json!({"action": "show_log.stop_log"})),
        ShowLogError::NotLogging
    );
    assert_eq!(refused(serde_json::json!({"action": "get_show_report"})), ShowLogError::NotLogging);
    on(&engine, 0.5);
    assert_eq!(logs(), 1);
    assert!(matches!(
        refused(serde_json::json!({"action": "show_log.start_log"})),
        ShowLogError::AlreadyLogging { .. }
    ));
    by_name(&engine, serde_json::json!({"action": "show_log.stop_log"})).unwrap();
    on(&engine, 0.5);
    assert_eq!(logs(), 1, "nobody asked for another");
    let elsewhere = root.path().join("Mine");
    let folder = elsewhere.display().to_string();
    by_name(&engine, serde_json::json!({"action": "show_log.start_log", "folder": folder})).unwrap();
    on(&engine, 0.5);
    let log = engine.show_log(0).unwrap();
    assert!(log.on && Path::new(&log.file).starts_with(&elsewhere));
}
