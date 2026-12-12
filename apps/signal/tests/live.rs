//! Agents drive Signal's window (`signal_live.*`): each action asked from
//! another thread is answered on the window's tick, against a rig with no
//! sound card (`FakeRig`), and its refusals.

mod common;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use signal_live::{CueEdit, LiveAction, LiveError, Pick};
use signal_pages::{Mode, SignalHost};

/// `action` asked from another thread while the window ticks, as a control
/// socket's client thread asks it.
fn ask(desktop: &signal_assembly::Desktop, action: LiveAction) -> Result<Value, LiveError> {
    let agents = desktop.agents();
    let asking = std::thread::spawn(move || agents.ask(action));
    let until = Instant::now() + Duration::from_secs(5);
    while !asking.is_finished() {
        desktop.tick();
        assert!(Instant::now() < until, "the window never answered");
        std::thread::sleep(Duration::from_millis(2));
    }
    asking.join().expect("the asking thread")
}

fn must(desktop: &signal_assembly::Desktop, action: LiveAction) -> Value {
    ask(desktop, action.clone()).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

fn name(text: &str) -> Pick {
    Pick::Name(text.to_owned())
}

#[test]
fn an_agent_drives_the_window_and_every_refusal_says_why() {
    let root = tempfile::tempdir().expect("a folder");
    let library = common::library(root.path());
    // Signal's cue sheet already has another song's cues: they're kept.
    let home = root.path().join("signal-home");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::write(home.join("cues.json"), r#"{"songs": {"Elsewhere": [{"section": "Intro", "patch": "Swells"}]}}"#).expect("a sheet");
    let (desktop, rigs) = common::open_desktop(root.path(), &library, Mode::Standalone, None);
    let set = desktop.opens_on().expect("a set to open on");
    desktop.order(&set).expect("the set's order");
    let first = library.entries[0].1.clone();

    // The window, read.
    let state = must(&desktop, LiveAction::GetState);
    assert_eq!(state["songs"].as_array().map(Vec::len), Some(library.entries.len()), "{state}");
    assert_eq!(state["songs"][0]["title"], json!(first));
    assert_eq!(state["at"]["song"]["number"], 1, "{state}");
    assert_eq!(state["rig"]["rig"], "unloaded", "{state}");
    assert_eq!(state["playing"], Value::Null);
    let profile = must(&desktop, LiveAction::GetProfile { profile: None });
    let patches: Vec<(String, String)> = profile["stacks"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|stack| stack["patches"].as_array().cloned().unwrap_or_default())
        .map(|patch| (patch["id"].as_str().unwrap_or_default().to_owned(), patch["name"].as_str().unwrap_or_default().to_owned()))
        .collect();
    assert!(patches.len() >= 2, "{profile}");
    let ((first_id, first_name), (second_id, second_name)) = (patches[0].clone(), patches[1].clone());

    // Nothing to play until Load.
    assert_eq!(ask(&desktop, LiveAction::PlayPatch { patch: first_name.clone() }), Err(LiveError::NoRig));
    assert_eq!(ask(&desktop, LiveAction::UnloadRig), Err(LiveError::NoRig));
    assert!(matches!(ask(&desktop, LiveAction::GoToSection { song: None, section: Pick::Number(1), nth: None }), Err(LiveError::NoSections { .. })));

    // Song one's cues, written whole, then edited; the other song's kept, the file before backed up.
    let cues = must(
        &desktop,
        LiveAction::SetSongCues {
            song: Pick::Number(1),
            cues: vec![
                signal_live::Cue { section: "Intro".into(), patch: first_name.clone(), alternate: None },
                signal_live::Cue { section: "Verse".into(), patch: second_name.clone(), alternate: None },
            ],
        },
    );
    assert_eq!(cues["cues"].as_array().map(Vec::len), Some(2), "{cues}");
    let cues = must(&desktop, LiveAction::EditCues { song: name(&first), edit: CueEdit::Add { at: None, section: "Chorus".into(), patch: first_name.clone() } });
    assert_eq!(cues["cues"][2]["section"], "Chorus", "{cues}");
    let sheet: Value = serde_json::from_str(&std::fs::read_to_string(home.join("cues.json")).expect("the sheet")).expect("JSON");
    assert_eq!(sheet["songs"]["Elsewhere"][0]["patch"], "Swells", "{sheet}");
    assert_eq!(sheet["songs"][&first].as_array().map(Vec::len), Some(3), "{sheet}");
    let backups = std::fs::read_dir(&home).expect("home").filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().starts_with("cues.json.bak-")).count();
    assert!(backups >= 1, "the sheet before is kept");
    assert!(matches!(
        ask(&desktop, LiveAction::EditCues { song: Pick::Number(1), edit: CueEdit::SetPatch { section: 1, patch: "No Such".into() } }),
        Err(LiveError::NoSuchPatch { .. })
    ));
    assert!(matches!(ask(&desktop, LiveAction::EditCues { song: Pick::Number(1), edit: CueEdit::Delete { section: 9 } }), Err(LiveError::NoSuchSection { .. })));
    let read = must(&desktop, LiveAction::GetCues { song: None });
    assert_eq!(read["song"]["title"], json!(first), "{read}");

    // Load: the rig plays, once.
    // The rig is made on a worker thread (the loading screen's): it plays
    // once a tick takes it in.
    let loaded = must(&desktop, LiveAction::LoadRig);
    assert!(loaded["rig"]["rig"] == "playing" || loaded["rig"]["rig"] == "asked", "{loaded}");
    let started = std::time::Instant::now();
    loop {
        signal_pages::SignalHost::tick(&*desktop);
        let state = must(&desktop, LiveAction::GetState);
        if state["rig"]["rig"] == "playing" {
            break;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "the rig never played: {state}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(rigs.borrow().len(), 1);
    assert!(matches!(ask(&desktop, LiveAction::LoadRig), Err(LiveError::AlreadyLoaded { .. })));

    // Through the set: choose, step on and back, go to a section; each plays its patch at once.
    let chosen = must(&desktop, LiveAction::ChooseSong { song: Pick::Number(1) });
    assert_eq!(chosen["at"]["section"]["name"], "Intro", "{chosen}");
    assert_eq!(chosen["playing"]["id"], json!(first_id), "{chosen}");
    let on = must(&desktop, LiveAction::StepSection { back: false });
    assert_eq!(on["at"]["section"]["number"], 2, "{on}");
    assert_eq!(on["playing"]["id"], json!(second_id), "{on}");
    let back = must(&desktop, LiveAction::StepSection { back: true });
    assert_eq!(back["at"]["section"]["name"], "Intro", "{back}");
    let chorus = must(&desktop, LiveAction::GoToSection { song: Some(name(&first)), section: name("chorus"), nth: None });
    assert_eq!(chorus["at"]["section"]["number"], 3, "{chorus}");
    assert!(matches!(ask(&desktop, LiveAction::GoToSection { song: None, section: name("Bridge"), nth: None }), Err(LiveError::NoSuchSection { .. })));
    assert!(matches!(ask(&desktop, LiveAction::ChooseSong { song: Pick::Number(99) }), Err(LiveError::NoSuchSong { .. })));
    assert!(matches!(ask(&desktop, LiveAction::GoToSection { song: Some(Pick::Number(2)), section: Pick::Number(1), nth: None }), Err(LiveError::NoSections { .. })));

    // A patch by name, and one the profile lacks.
    let played = must(&desktop, LiveAction::PlayPatch { patch: second_name.clone() });
    assert_eq!(played["playing"]["id"], json!(second_id), "{played}");
    assert!(matches!(ask(&desktop, LiveAction::PlayPatch { patch: "No Such".into() }), Err(LiveError::NoSuchPatch { .. })));

    // Unload: the sound stops.
    let unloaded = must(&desktop, LiveAction::UnloadRig);
    assert_eq!(unloaded["rig"]["rig"], "unloaded", "{unloaded}");
    assert_eq!(unloaded["playing"], Value::Null);
}

#[test]
fn an_agent_reads_and_turns_old_signals_macros_and_the_profile_keeps_them() {
    let root = tempfile::tempdir().expect("a folder");
    let library = common::library(root.path());
    let (desktop, _) = common::open_desktop(root.path(), &library, Mode::Standalone, None);

    // The bar's sixteen knobs, in old Signal's order, each with what it moves.
    let read = must(&desktop, LiveAction::GetMacros);
    let names: Vec<&str> = read["macros"].as_array().into_iter().flatten().filter_map(|knob| knob["name"].as_str()).collect();
    assert_eq!(names, signal_performance::macros::NAMES, "{read}");
    let knob = |answer: &Value, name: &str| answer["macros"].as_array().into_iter().flatten().find(|knob| knob["name"] == name).cloned().unwrap_or(Value::Null);
    let delay = knob(&read, "Delay");
    let moves = delay["moves"].as_array().cloned().unwrap_or_default();
    let mix = moves.iter().find(|m| m["block"] == "delay" && m["parameter"] == "mix").cloned().unwrap_or_else(|| panic!("Delay moves the delay's mix: {delay}"));
    assert_eq!(delay["value"], 0.5, "at rest: {delay}");

    // Turned all the way: the delay's mix at its top, and saved.
    let turned = must(&desktop, LiveAction::SetMacro { name: "delay".into(), value: 1.0 });
    let delay = knob(&turned, "Delay");
    assert_eq!(delay["value"], 1.0, "{turned}");
    let now = delay["moves"].as_array().into_iter().flatten().find(|m| m["block"] == "delay" && m["parameter"] == "mix").map(|m| m["now"].clone()).unwrap();
    assert_eq!(now, mix["at_1"], "{turned}");
    let file = root.path().join("signal-home/profiles/Worship Guitar.json");
    let saved: signal_performance::Profile = serde_json::from_str(&std::fs::read_to_string(&file).expect("the profile saved")).expect("a profile");
    let saved_mix = saved.blocks().into_iter().find(|b| b.id == "delay").map(|b| b.params["mix"]).unwrap();
    assert!((saved_mix - mix["at_1"].as_f64().unwrap()).abs() < 1e-4, "saved: {saved_mix}");
    assert_eq!(must(&desktop, LiveAction::GetMacros)["macros"][10]["value"], 1.0, "read again: as turned");

    // Refused, and why.
    assert!(matches!(ask(&desktop, LiveAction::SetMacro { name: "Wah".into(), value: 0.5 }), Err(LiveError::NoSuchMacro { macros, .. }) if macros.len() == 16));
    assert!(matches!(ask(&desktop, LiveAction::SetMacro { name: "Delay".into(), value: 2.0 }), Err(LiveError::MacroValue { .. })));
}
