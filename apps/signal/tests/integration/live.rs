//! Agents drive Signal's window (`signal_live.*`): each action asked from
//! another thread is answered on the window's tick, against a rig with no
//! sound card (`FakeRig`), and its refusals.

use super::common;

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
    std::fs::write(
        home.join("cues.json"),
        r#"{"songs": {"Elsewhere": [{"section": "Intro", "patch": "Swells"}]}}"#,
    )
    .expect("a sheet");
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
        .map(|patch| {
            (
                patch["id"].as_str().unwrap_or_default().to_owned(),
                patch["name"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert!(patches.len() >= 2, "{profile}");
    let ((first_id, first_name), (second_id, second_name)) = (patches[0].clone(), patches[1].clone());

    // Nothing to play until Load.
    assert_eq!(
        ask(&desktop, LiveAction::PlayPatch { patch: first_name.clone() }),
        Err(LiveError::NoRig)
    );
    assert_eq!(ask(&desktop, LiveAction::UnloadRig), Err(LiveError::NoRig));
    assert!(matches!(
        ask(
            &desktop,
            LiveAction::GoToSection {
                song: None,
                section: Pick::Number(1),
                nth: None
            }
        ),
        Err(LiveError::NoSections { .. })
    ));

    // Song one's cues, written whole, then edited; the other song's kept, the file before backed up.
    let cues = must(
        &desktop,
        LiveAction::SetSongCues {
            song: Pick::Number(1),
            cues: vec![
                signal_live::Cue {
                    section: "Intro".into(),
                    patch: first_name.clone(),
                    alternate: None,
                },
                signal_live::Cue {
                    section: "Verse".into(),
                    patch: second_name.clone(),
                    alternate: None,
                },
            ],
        },
    );
    assert_eq!(cues["cues"].as_array().map(Vec::len), Some(2), "{cues}");
    let cues = must(
        &desktop,
        LiveAction::EditCues {
            song: name(&first),
            edit: CueEdit::Add {
                at: None,
                section: "Chorus".into(),
                patch: first_name.clone(),
            },
        },
    );
    assert_eq!(cues["cues"][2]["section"], "Chorus", "{cues}");
    let sheet: Value = serde_json::from_str(&std::fs::read_to_string(home.join("cues.json")).expect("the sheet")).expect("JSON");
    assert_eq!(sheet["songs"]["Elsewhere"][0]["patch"], "Swells", "{sheet}");
    assert_eq!(sheet["songs"][&first].as_array().map(Vec::len), Some(3), "{sheet}");
    let backups = std::fs::read_dir(&home)
        .expect("home")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("cues.json.bak-"))
        .count();
    assert!(backups >= 1, "the sheet before is kept");
    assert!(matches!(
        ask(
            &desktop,
            LiveAction::EditCues {
                song: Pick::Number(1),
                edit: CueEdit::SetPatch {
                    section: 1,
                    patch: "No Such".into()
                }
            }
        ),
        Err(LiveError::NoSuchPatch { .. })
    ));
    assert!(matches!(
        ask(
            &desktop,
            LiveAction::EditCues {
                song: Pick::Number(1),
                edit: CueEdit::Delete { section: 9 }
            }
        ),
        Err(LiveError::NoSuchSection { .. })
    ));
    let read = must(&desktop, LiveAction::GetCues { song: None });
    assert_eq!(read["song"]["title"], json!(first), "{read}");

    // Load: the rig plays, once.
    // The rig is made on a worker thread: asked at once, playing a tick or so later.
    let loaded = must(&desktop, LiveAction::LoadRig);
    assert!(matches!(loaded["rig"]["rig"].as_str(), Some("asked" | "playing")), "{loaded}");
    let until = Instant::now() + Duration::from_secs(5);
    while must(&desktop, LiveAction::GetState)["rig"]["rig"] != "playing" {
        assert!(Instant::now() < until, "the rig never played");
        std::thread::sleep(Duration::from_millis(5));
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
    let chorus = must(
        &desktop,
        LiveAction::GoToSection {
            song: Some(name(&first)),
            section: name("chorus"),
            nth: None,
        },
    );
    assert_eq!(chorus["at"]["section"]["number"], 3, "{chorus}");
    assert!(matches!(
        ask(
            &desktop,
            LiveAction::GoToSection {
                song: None,
                section: name("Bridge"),
                nth: None
            }
        ),
        Err(LiveError::NoSuchSection { .. })
    ));
    assert!(matches!(
        ask(&desktop, LiveAction::ChooseSong { song: Pick::Number(99) }),
        Err(LiveError::NoSuchSong { .. })
    ));
    assert!(matches!(
        ask(
            &desktop,
            LiveAction::GoToSection {
                song: Some(Pick::Number(2)),
                section: Pick::Number(1),
                nth: None
            }
        ),
        Err(LiveError::NoSections { .. })
    ));

    // A patch by name, and one the profile lacks.
    let played = must(
        &desktop,
        LiveAction::PlayPatch {
            patch: second_name.clone(),
        },
    );
    assert_eq!(played["playing"]["id"], json!(second_id), "{played}");
    assert!(matches!(
        ask(&desktop, LiveAction::PlayPatch { patch: "No Such".into() }),
        Err(LiveError::NoSuchPatch { .. })
    ));

    // A MIDI input switched on, and one that isn't there.
    let play_from = |port: &str| LiveAction::PlayFrom {
        port: port.into(),
        on: true,
    };
    let state = must(&desktop, play_from("faders"));
    let on = [json!({ "port": "Keys", "on": true }), json!({ "port": "Faders", "on": true })];
    assert_eq!(state["keyboards"], json!(on));
    assert!(matches!(ask(&desktop, play_from("Organ")), Err(LiveError::NoSuchPort { .. })));

    // No interface is chosen in this window.
    assert_eq!(must(&desktop, LiveAction::GetInterfaces)["interfaces"], json!([]));
    let through = LiveAction::PlayThrough { interface: "Desk".into() };
    assert!(matches!(ask(&desktop, through), Err(LiveError::NoSuchInterface { .. })));

    // Unload: the sound stops.
    let unloaded = must(&desktop, LiveAction::UnloadRig);
    assert_eq!(unloaded["rig"]["rig"], "unloaded", "{unloaded}");
    assert_eq!(unloaded["playing"], Value::Null);
}
