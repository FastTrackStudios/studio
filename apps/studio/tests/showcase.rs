//! The showcase as a test: a short script on three real windows in one
//! session (`cargo test -p studio --features showcase --test showcase`).
//! (Every client on the built-in look: the outside theme packs are fetched.)
//! Every step finds its target and does what it says through the UI; the
//! three copies of the project converge; the clip has the frames the clock
//! says; the same script makes the same frames, bit for bit; and the
//! element a step changed looks changed.

#![cfg(feature = "showcase")]

use showcase_kit::{
    diff,
    film,
    runner::{self, Filming, Outcome, Still},
    script::Script,
};
use project::Project as _;
use studio::showcase::{ShowRoom, engine};

const SCRIPT: &str = r#"
name test
seconds 2
opens song
clients (
    {name Cody, theme studio, screenset Edit}
    {name Ana, theme studio, screenset Edit}
    {name Sam, theme studio, screenset Collaborate}
)
steps (
    {at 0.2, who Sam, does drag, on "the fader of track Bass", by "0 -40"}
    {at 0.5, who Cody, does click, on "the mute button of track Kick"}
    {at 0.5, who Ana, does click, on "the solo button of track Snare"}
    {at 1.0, who Cody, does drag, on "the item Bass Intro", by "60 0"}
)
"#;

fn filmed(stills: Vec<Still>) -> (runner::Run, ShowRoom) {
    let script = Script::parse(SCRIPT).expect("the script reads");
    let opens = view_fixtures::named("song").expect("the song fixture").project;
    let mut room = ShowRoom::open(engine(&opens).expect("an offline engine"), &script.clients).expect("three windows open");
    let run = runner::run(&script, &mut room, &Filming { stills, ..Filming::default() }).expect("the script runs");
    (run, room)
}

#[test]
fn three_people_run_a_script_and_see_the_same_project() {
    let strip = |name: &str, seconds: f64| Still { name: name.into(), client: 2, seconds, element: Some("the strip of track Bass".into()) };
    let (run, room) = filmed(vec![strip("before", 0.0), strip("after", 1.9)]);
    for report in &run.reports {
        assert!(matches!(report.outcome, Outcome::Done(ref changed) if changed.contains(&"document")), "step {} ({}): {:?}", report.step.index, report.step.says, report.outcome);
    }
    assert_eq!(run.frames.len(), 20, "2 s at 10 frames a second");
    let projects = room.projects();
    assert!(projects.windows(2).all(|pair| pair[0] == pair[1]), "the three copies converged");
    assert_eq!(projects[0], room.engine.project.state(), "and the engine has the same project");
    let bass = projects[0].tracks.all().iter().find(|t| t.name == "Bass").expect("a bass track").id;
    assert!(projects[0].mixer.strip(bass).gain > 1.0, "Sam's fader drag raised the bass for everyone");
    // The bass strip in Sam's window looks different after the drag.
    let still = |name: &str| run.stills.iter().find(|(n, _)| n == name).and_then(|(_, p)| p.clone().ok()).expect("the strip's still");
    let moved = diff::changed_share(&still("before"), &still("after"));
    assert!(moved > 0.005, "the fader moved on screen: {:.3}% of the strip changed", moved * 100.0);
}

#[test]
fn the_same_script_makes_the_same_frames() {
    let (first, _) = filmed(Vec::new());
    let (second, _) = filmed(Vec::new());
    assert_eq!(first.frames.len(), second.frames.len());
    let differing: Vec<usize> = first.frames.iter().zip(&second.frames).enumerate().filter(|(_, (a, b))| a != b).map(|(n, _)| n).collect();
    assert!(differing.is_empty(), "frames {differing:?} differ between two runs");
    assert_eq!(film::gif(&first.frames, 10), film::gif(&second.frames, 10), "and so does the GIF");
}

/// The long renders: each shipped script runs to its end on real windows
/// (`cargo test -p studio --features showcase --test showcase -- --ignored`).
#[test]
#[ignore = "the long renders: `just showcase` makes the files"]
fn the_shipped_scripts_run_to_their_end() {
    for name in ["everything", "three-clients"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../showcase/scripts/{name}.styx"));
        let mut script = Script::parse(&std::fs::read_to_string(&path).expect("the script is there")).expect("it reads");
        // The built-in look for everyone: the outside packs are fetched, not built
        // (`just themes`), and this checks what's done, not how it looks.
        for client in &mut script.clients {
            client.theme = "studio".into();
        }
        let opens = view_fixtures::named(script.opens.as_deref().unwrap_or("empty")).expect("its fixture").project;
        let mut room = ShowRoom::open(engine(&opens).expect("an engine"), &script.clients).expect("its windows");
        let run = runner::run(&script, &mut room, &Filming { frames: false, ..Filming::default() }).expect("it runs");
        assert_eq!(run.reports.len(), script.steps.len(), "{name}: every step was tried");
        let projects = room.projects();
        assert!(projects.windows(2).all(|pair| pair[0] == pair[1]), "{name}: everyone converged");
    }
}

/// A track renamed in one window takes its name's colour (the engine's
/// rule), and every window sees it.
#[test]
fn a_renamed_track_is_coloured_for_everyone() {
    use showcase_kit::runner::{Room as _, Window as _};
    let script = Script::parse(SCRIPT).expect("the script reads");
    let opens = view_fixtures::named("empty").expect("the empty fixture").project;
    let mut room = ShowRoom::open(engine(&opens).expect("an engine"), &script.clients).expect("three windows");
    let windows = &mut room.windows;
    windows[0].action("track.add_track", r#"{"track": {"id": 1, "name": "Track 1"}}"#, 0.0).expect("a track");
    room.advance(100.0);
    room.windows[1].action("track.rename_track", r#"{"id": 1, "name": "Kick"}"#, 100.0).expect("renamed");
    room.advance(200.0);
    room.advance(300.0);
    let colours: Vec<Option<u32>> = room.projects().iter().map(|project| project.mixer.look(track::TrackId(1)).color).collect();
    assert!(colours[0].is_some(), "the kick is coloured: {colours:?}");
    assert!(colours.windows(2).all(|pair| pair[0] == pair[1]), "the same for everyone: {colours:?}");
}

/// A run records into its own session folder and leaves the repository as
/// it was. (Three showcase runs once committed their takes and peaks to the
/// repository's root: a run on the `empty` fixture had no session folder,
/// and the engine's media folder is `.` until one is opened.)
#[test]
fn a_run_that_records_leaves_the_working_tree_as_it_was() {
    let status = || {
        let out = std::process::Command::new("git")
            .args(["status", "--porcelain", "--untracked-files=all"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let here: Vec<_> = std::fs::read_dir(".").expect("the working folder").filter_map(Result::ok).map(|e| e.file_name()).collect();
    let before = status();
    let script = Script::parse(
        r#"
name records
seconds 2
opens empty
clients ({name Cody, theme studio, screenset Edit})
steps (
    {at 0.2, does double_click, on "the empty track panel", says "a new track", or_action track.add_track, or_args "{\"track\": {\"id\": 1, \"name\": \"Bass\"}}"}
    {at 0.5, does click, on "the record arm of track Bass", says "arm it", or_action mixer.set_record_arm, or_args "{\"id\": 1, \"armed\": true}"}
    {at 0.7, does key, key "r", says "record"}
    {at 1.6, does key, key "space", says "stop"}
)
"#,
    )
    .expect("the script reads");
    let opens = view_fixtures::named("empty").expect("the empty fixture").project;
    let mut room = ShowRoom::open(engine(&opens).expect("an engine"), &script.clients).expect("a window");
    let folder = room.engine.session_folder().expect("every showcase engine has a session folder, an empty project's too");
    assert!(folder.is_absolute() && folder.components().any(|c| c.as_os_str() == "sessions"), "under target/showcase/sessions: {}", folder.display());
    runner::run(&script, &mut room, &Filming { frames: false, ..Filming::default() }).expect("it runs");
    let takes: Vec<_> = std::fs::read_dir(&folder).expect("the session folder").filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "wav")).collect();
    assert!(!takes.is_empty(), "the take is in the run's session folder");
    drop(room);
    let after: Vec<_> = std::fs::read_dir(".").expect("the working folder").filter_map(Result::ok).map(|e| e.file_name()).collect();
    assert_eq!(after, here, "nothing new in the working folder");
    assert_eq!(status(), before, "the repository is as it was");
}
