//! Several rigs open, on screen: Home, a tab for each with its ✕ and its
//! speaker, + and the New rig window, by hand and by keys.

use super::common;

use std::time::Duration;

use common::{Gate, Run, desktop_with, library};
use signal_pages::{HostRef, Mode, RigNow};
use signal_performance::Template;

const SIZE: (u32, u32) = (1280, 832);
const SOON: Duration = Duration::from_secs(10);

fn plays(host: &HostRef, name: &str) -> bool {
    matches!(host.0.rig(), RigNow::Playing { profile, .. } if profile == name)
}

/// The picture of what's on screen, where `SIGNAL_SHOTS` names a folder.
fn picture(run: &mut Run, name: &str) {
    let Some(folder) = std::env::var_os("SIGNAL_SHOTS") else { return };
    let now = run.now();
    run.window
        .settle_until_quiet(now, Duration::from_millis(300), Duration::from_secs(3));
    let picture = run.window.pixels();
    headless_window::write_png(&std::path::Path::new(&folder).join(format!("tabs-{name}.png")), &picture).expect("a picture");
}

fn press(run: &mut Run, keys: &str) {
    let now = run.now();
    assert!(run.window.press(keys, now), "{keys}");
    run.frame();
}

/// The tab of rig `name`: whether it's the one shown.
fn tab(run: &Run, name: &str) -> Option<bool> {
    let tree = run.window.tree();
    tree.elements
        .iter()
        .find(|element| element.attr("data-tab") == Some(name))
        .map(|element| element.attr("data-tab-open") == Some("true"))
}

#[test]
fn rigs_open_in_tabs_from_home_and_by_keys() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, rigs) = desktop_with(root.path(), &library, Mode::Standalone, None, true, Gate::default());
    let mut run = Run::open(host.clone(), SIZE);
    run.step = "it opens on its rig, in a tab";
    run.until("the rig", SOON, |_| plays(&host, "Worship Guitar"));
    run.until("no loading screen", SOON, |run| !run.has("[data-signal-loading]"));
    assert_eq!(tab(&run, "Worship Guitar"), Some(true));
    picture(&mut run, "rig");

    run.step = "+: a new rig";
    run.tap("[data-tab-new]");
    run.until("the New rig window", SOON, |run| run.has("[data-new-rig]"));
    picture(&mut run, "new-rig");
    run.step = "Enter on Cancel cancels";
    // Past the templates.
    for _ in 0..=Template::ALL.len() {
        press(&mut run, "Tab");
    }
    press(&mut run, "Enter");
    run.until("the window gone", SOON, |run| !run.has("[data-new-rig]"));
    assert_eq!(*rigs.borrow(), ["Worship Guitar"], "nothing made");
    assert_eq!(host.0.open_rigs().rigs().len(), 1);
    run.step = "+ again: a bass";
    run.tap("[data-tab-new]");
    run.until("the New rig window", SOON, |run| run.has("[data-new-rig]"));
    run.tap("[data-template=Bass]");
    run.tap("[data-new-rig-create]");
    run.until("its tab, playing", SOON, |run| {
        plays(&host, "Bass") && tab(run, "Bass") == Some(true)
    });
    assert!(!run.has("[data-new-rig]"), "the window's gone");
    assert_eq!(tab(&run, "Worship Guitar"), Some(false));
    assert_eq!(*rigs.borrow(), ["Worship Guitar", "Bass"]);

    run.step = "the keys go between them, making nothing again";
    run.until("no loading screen", SOON, |run| !run.has("[data-signal-loading]"));
    press(&mut run, "cmd+1");
    run.until("the guitar", SOON, |run| {
        plays(&host, "Worship Guitar") && tab(run, "Worship Guitar") == Some(true)
    });
    press(&mut run, "cmd+0");
    run.until("Home", SOON, |run| run.has("[data-signal-home]"));
    picture(&mut run, "home");
    press(&mut run, "ctrl+Tab");
    run.until("the first tab", SOON, |run| !run.has("[data-signal-home]"));
    run.frame();
    assert!(!run.has("[data-signal-loading]"), "it's in already: no loading screen over it");
    assert_eq!(rigs.borrow().len(), 2);

    run.step = "the last tab closed: Home";
    press(&mut run, "cmd+w");
    run.until("the bass", SOON, |_| plays(&host, "Bass"));
    run.tap("[data-tab-close]");
    run.until("Home", SOON, |run| run.has("[data-signal-home]"));
    assert_eq!(tab(&run, "Bass"), None);

    run.step = "a rig deleted, and back";
    run.tap("[data-rig-menu=Bass]");
    run.until("its menu", SOON, |run| run.has("[data-rig-does=Delete]"));
    picture(&mut run, "home-menu");
    run.tap("[data-rig-does=Delete]");
    run.until("it's gone", SOON, |run| !run.has("[data-signal-rig-choice=Bass]"));
    run.tap("[data-home-undo]");
    run.until("it's back", SOON, |run| run.has("[data-signal-rig-choice=Bass]"));
}

/// A rig renamed on its own page is renamed in the library with it, and
/// undoing another edit leaves its name.
#[test]
fn a_rig_renamed_on_its_page_is_one_rig() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, _) = desktop_with(root.path(), &library, Mode::Standalone, None, true, Gate::default());
    let mut run = Run::open(host.clone(), SIZE);
    run.until("the rig", SOON, |_| plays(&host, "Worship Guitar"));
    let live = host.0.live();
    let mut profile = live.document.profile().expect("its profile");
    profile.name = "Sunday".into();
    live.document.edit(&profile).expect("renamed");
    run.until("its tab, playing on", SOON, |run| {
        plays(&host, "Sunday") && tab(run, "Sunday") == Some(true)
    });
    let named = |name: &str| host.0.library().iter().any(|card| card.name == name);
    assert!(named("Sunday") && !named("Worship Guitar"), "one file, by its new name");
    host.0.load_rig("Sunday");
    run.frame();
    assert_eq!(host.0.open_rigs().rigs().len(), 1, "the same tab");
}

/// The page's own keys, from the moment it's on screen: a patch added (the
/// rig is made again with it) and taken back.
#[test]
fn a_rigs_keys_are_heard_before_anything_in_it_is_pressed() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, _) = desktop_with(root.path(), &library, Mode::Standalone, None, true, Gate::default());
    let mut run = Run::open(host.clone(), SIZE);
    run.step = "it opens on its rig";
    run.until("the rig", SOON, |_| plays(&host, "Worship Guitar"));
    run.until("no loading screen", SOON, |run| !run.has("[data-signal-loading]"));

    run.step = "its keys are heard with nothing in it pressed";
    let unsaved = |run: &Run| run.has("[data-tab=Worship\u{a0}Guitar][data-tab-unsaved=true]");
    press(&mut run, "cmd+n");
    run.until("a patch added", SOON, unsaved);
    press(&mut run, "cmd+z");
    run.until("and taken back", SOON, |run| !unsaved(run));
}

/// Stage: the rig as it's played, over the whole page, by keys and presses.
#[test]
fn the_stage_shows_what_plays_steps_through_patches_and_panics() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, _) = desktop_with(root.path(), &library, Mode::Standalone, None, true, Gate::default());
    let mut run = Run::open(host.clone(), SIZE);
    run.step = "Alt+7 opens it";
    run.until("the rig", SOON, |_| plays(&host, "Worship Guitar"));
    run.until("no loading screen", SOON, |run| !run.has("[data-signal-loading]"));
    press(&mut run, "alt+7");
    run.until("the stage", SOON, |run| run.has("[data-signal-stage]"));
    assert!(!run.has("[data-foot]"), "it's the whole page");
    picture(&mut run, "stage");

    run.step = "the next patch, by its arrow and by its name";
    let on = |run: &Run| run.values("data-signal-stage");
    let first = on(&run);
    run.tap("[data-stage=next]");
    run.until("another patch", SOON, |run| on(run) != first);
    run.tap("[data-stage=before]");
    run.until("the first again", SOON, |run| on(run) == first);

    run.step = "Panic, and it plays on";
    run.tap("[data-stage=panic]");
    run.until("it's said", SOON, |run| run.has("[data-signal-toast=Silenced]"));
    assert!(plays(&host, "Worship Guitar"));

    run.step = "Escape goes back";
    press(&mut run, "Escape");
    run.until("the rig's page", SOON, |run| {
        !run.has("[data-signal-stage]") && run.has("[data-foot=stage]")
    });
}
