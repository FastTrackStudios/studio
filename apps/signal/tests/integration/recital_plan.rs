//! A show's rig and patch changes set up through `signal_live.*` alone, as
//! an agent sets them up on the show machine: a plan of actions
//! (`RECITAL_PLAN`, a JSON list of `{name, args}`) run against copies of
//! Signal's home (`RECITAL_SIGNAL_HOME`) and the show's library
//! (`RECITAL_LIBRARY`: `Songs/`, `Setlists/`), then every song's changes
//! read back (`get_changes`) and written to `RECITAL_REPORT`. Skipped when
//! the copies aren't named.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use signal_assembly::Made;
use signal_assembly::{Desktop, Plan};
use signal_live::{LiveAction, LiveError};
use signal_pages::{Mode, SignalHost};
use signal_performance::Profile;

fn ask(desktop: &Desktop, action: LiveAction) -> Result<Value, LiveError> {
    let agents = desktop.agents();
    let asking = std::thread::spawn(move || agents.ask(action));
    let until = Instant::now() + Duration::from_secs(20);
    while !asking.is_finished() {
        desktop.tick();
        assert!(Instant::now() < until, "the window never answered");
        std::thread::sleep(Duration::from_millis(2));
    }
    asking.join().expect("the asking thread")
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("the folder reads").flatten() {
        let path = entry.path();
        let into = to.join(entry.file_name());
        if path.is_dir() {
            copy(&path, &into)
        } else {
            std::fs::copy(&path, &into).expect("a copy");
        }
    }
}

#[test]
fn the_recital_plan_sets_up_the_rig_and_every_songs_changes() {
    let (Some(plan), Some(home), Some(library)) = (
        std::env::var_os("RECITAL_PLAN"),
        std::env::var_os("RECITAL_SIGNAL_HOME"),
        std::env::var_os("RECITAL_LIBRARY"),
    ) else {
        return;
    };
    let root = tempfile::tempdir().expect("a folder");
    let signal_home = root.path().join("signal-home");
    copy(std::path::Path::new(&home), &signal_home);
    let library = std::path::PathBuf::from(library);
    let desktop = Desktop::open(Plan {
        mode: Mode::Standalone,
        songs: library.join("Songs"),
        setlists: library.join("Setlists"),
        home: signal_home.clone(),
        profile: "Worship".to_owned(),
        setlist: Some("recital".to_owned()),
        make_rig: Arc::new(|profile: &Profile| {
            Ok(Made {
                rig: Arc::new(signal_performance_fake::FakeRig::new(&profile.rig_patches())),
                device: "Test rig".to_owned(),
                block: 128,
            })
        }),
        session_pass: None,
        song: None,
        rig_pass_file: root.path().join("rig-link.pass"),
        rig_pass: None,
        rig_port: 0,
        load: true,
        into_rig: false,
    })
    .expect("Signal opens");
    let set = desktop.opens_on().expect("the recital set");
    desktop.order(&set).expect("its order");
    let plan: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&plan).expect("the plan")).expect("a list");
    for step in &plan {
        let name = step["name"].as_str().expect("a name").trim_start_matches("signal_live.");
        let mut args = step["args"].clone();
        args["action"] = json!(name);
        let action: LiveAction = serde_json::from_value(args).unwrap_or_else(|why| panic!("{step}: {why}"));
        ask(&desktop, action.clone()).unwrap_or_else(|why| panic!("{name}: {why}"));
        if name == "choose_rig" {
            let until = Instant::now() + Duration::from_secs(10);
            while !matches!(desktop.rig(), signal_pages::RigNow::Playing { ref profile, .. } if profile == "Gig") {
                desktop.tick();
                assert!(Instant::now() < until, "the Gig rig never loaded");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    let state = ask(&desktop, LiveAction::GetState).expect("the state");
    let mut report = json!({ "profile": ask(&desktop, LiveAction::GetProfile { profile: None }).expect("the profile"), "songs": [] });
    for song in state["songs"].as_array().expect("songs") {
        let title = song["title"].as_str().expect("a title");
        let changes = ask(
            &desktop,
            LiveAction::GetChanges {
                song: Some(signal_live::Pick::Name(title.to_owned())),
            },
        )
        .expect("changes");
        report["songs"].as_array_mut().expect("a list").push(changes);
    }
    assert_eq!(report["profile"]["profile"], "Gig");
    if let Some(out) = std::env::var_os("RECITAL_REPORT") {
        std::fs::write(out, serde_json::to_string_pretty(&report).expect("json")).expect("the report");
    }
}
