//! The harness's promise: a script run against the real session, three
//! people joined over the network, ends with every copy the engine's, and
//! run again ends the same (state and pictures). The golden session's
//! 25,000 items make it a minute's run: ignored, run by hand,
//! `cargo test -p studio --features showcase --profile release-fast --test harness -- --ignored`.

use std::path::Path;

fn run(out: &Path) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let folder = studio::bench::stage(&root.join("features/ui/bench/golden-session/fixture"), &out.join("session")).expect("a fresh copy of the fixture");
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("harness/together.harness")).expect("the script");
    let mut harness = studio::harness::Harness::open(&folder, studio::harness::Options::default()).expect("the session opens");
    studio::harness::script(&mut harness, &script, out).expect("every step done, every expectation met");
    assert!(harness.differences().is_empty(), "every copy the engine's: {:?}", harness.differences());
    harness.state()
}

#[test]
#[ignore = "a minute's run on the golden session: by hand"]
fn a_script_run_twice_ends_the_same() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test");
    let (first, second) = (base.join("first"), base.join("second"));
    for out in [&first, &second] {
        std::fs::create_dir_all(out).expect("a folder for the run");
    }
    assert_eq!(run(&first), run(&second), "the same state");
    for shot in ["cody.png", "sam.png"] {
        assert_eq!(std::fs::read(first.join(shot)).expect("pictured"), std::fs::read(second.join(shot)).expect("pictured"), "{shot} the same");
    }
}

/// The window as the desktop mounts it (`hosted::Hosted`, the screen
/// inside app-shell's `AppShell`): a setlist opened shows its songs in the
/// shell's own title bar, and nothing that asks for the shell's context
/// above it (a hook outside `AppShell` panics the window when a setlist
/// opens: it did on the owner's desk). Two songs made up here.
#[cfg(feature = "window")]
#[test]
fn a_setlist_opened_shows_in_the_shells_title_bar() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/title-bar");
    let _ = std::fs::remove_dir_all(&base);
    let (songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    for title in ["One", "Two"] {
        let folder = songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        let track = track::TrackId(1);
        let item = audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, 0.0, 30.0);
        let project = project::ProjectState::default()
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(track, "Reference") }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item }),
            ])
            .expect("a song");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(
        setlists.join("set.setlist"),
        "version 1\nid set\nname \"Set\"\nentries (\n    {id 1, song one, title \"One\"}\n    {id 2, song two, title \"Two\"}\n)\n",
    )
    .expect("the setlist");
    let options = studio::harness::Options { size: (1600, 900), shell: true, ..studio::harness::Options::default() };
    let mut harness = studio::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    harness.join("Cody").expect("a window in the shell");
    harness.setlist(&songs.display().to_string(), &setlists.display().to_string(), "set").expect("the setlist opens");
    harness.frames(10);
    harness.shot("Cody", &base.join("shell.png")).expect("pictured");
    let window = &harness.people[0].window;
    let tab = window.find("[data-setlist-song]").expect("a song's tab is drawn");
    let bar = window.find("[data-setlist-bar]").expect("the setlist's part of the bar");
    assert!(tab.1 + tab.3 <= app_shell::ui::TOP_BAR_H as f32 + 0.5, "the tabs in the shell's title bar (its top {} px): {tab:?}", app_shell::ui::TOP_BAR_H);
    assert!(bar.1 < 1.0, "from the window's top: {bar:?}");
    assert_eq!(harness.people[0].screen.setlist_bar_height(), 0.0, "no row of its own under the title bar");
}

/// The stage desk's right-hand window ("Stage right"): the mixer, and
/// Ignition while the song loaded has lighting; it switches itself when
/// the song does. Two songs made up, the second lit.
#[test]
fn the_stage_desks_right_window_shows_ignition_for_a_lit_song() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/stage-right");
    let _ = std::fs::remove_dir_all(&base);
    let (songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    for (title, lit) in [("One", false), ("Two", true)] {
        let folder = songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        let track = track::TrackId(1);
        let item = if lit {
            lighting_item::LightingItem::default().item(item::ItemId(1), track, 0.0, 30.0)
        } else {
            audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, 0.0, 30.0)
        };
        let project = project::ProjectState::default()
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(track, "Lights") }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item }),
            ])
            .expect("a song");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(
        setlists.join("set.setlist"),
        "version 1\nid set\nname \"Set\"\nentries (\n    {id 1, song one, title \"One\"}\n    {id 2, song two, title \"Two\"}\n)\n",
    )
    .expect("the setlist");
    let options = studio::harness::Options { size: (1600, 900), screenset: studio::studio::STAGE_RIGHT.into(), ..studio::harness::Options::default() };
    let mut harness = studio::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    harness.join("Cody").expect("a window");
    harness.setlist(&songs.display().to_string(), &setlists.display().to_string(), "set").expect("the setlist opens");
    harness.frames(10);
    let shown = |harness: &studio::harness::Harness| harness.people[0].screen.screenset();
    assert_eq!(shown(&harness).as_deref(), Some(studio::studio::STAGE_RIGHT), "an unlit song: the mixer");
    let script = r#"Cody: do {"action": "perform.next_song"}"#;
    studio::harness::script(&mut harness, script, &base).expect("the next song");
    harness.settle_on_the_engines().expect("the windows follow");
    harness.frames(10);
    assert_eq!(shown(&harness).as_deref(), Some(studio::studio::IGNITION), "a lit song: Ignition");
    studio::harness::script(&mut harness, r#"Cody: do {"action": "perform.previous_song"}"#, &base).expect("back");
    harness.settle_on_the_engines().expect("the windows follow");
    harness.frames(10);
    assert_eq!(shown(&harness).as_deref(), Some(studio::studio::STAGE_RIGHT), "back to the mixer");
}

/// Two made-up songs (`One` with an item, `Two` with an item) and a setlist
/// of them, under `base`: (the songs' folder, the setlists' folder).
fn two_songs(base: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let _ = std::fs::remove_dir_all(base);
    let (songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    for (title, at) in [("One", 2.0), ("Two", 5.0)] {
        let folder = songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        let track = track::TrackId(1);
        let item = audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, at, 30.0);
        let project = project::ProjectState::default()
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(track, "Reference") }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item }),
            ])
            .expect("a song");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(
        setlists.join("set.setlist"),
        "version 1\nid set\nname \"Set\"\nentries (\n    {id 1, song one, title \"One\"}\n    {id 2, song two, title \"Two\"}\n)\n",
    )
    .expect("the setlist");
    (songs, setlists)
}

/// The arrangement as the desktop draws it (its items built apart, the
/// window's copy read apart: `Mode::Live`), `shell` inside app-shell's
/// window or not: a setlist opened, its first song's item is drawn, and
/// after a switch, the next song's: what's built and published follows the
/// song. (What's painted is the canvas's: the desk's empty arrangement was
/// its kept frame, `arrangement_canvas::widget`'s test.)
fn the_arrangement_draws_the_songs(shell: bool, before: bool, name: &str) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test").join(name);
    let (songs, setlists) = two_songs(&base);
    let options = studio::harness::Options { mode: studio::harness::Mode::Live, shell, ..studio::harness::Options::default() };
    let mut harness = studio::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    // The app opens the setlist before it makes its windows (`main`); a
    // setlist can also be opened with a window there.
    if before {
        harness.setlist(&songs.display().to_string(), &setlists.display().to_string(), "set").expect("the setlist opens");
        harness.join("Cody").expect("a window");
    } else {
        harness.join("Cody").expect("a window");
        harness.setlist(&songs.display().to_string(), &setlists.display().to_string(), "set").expect("the setlist opens");
    }
    let drawn = |harness: &mut studio::harness::Harness| {
        for _ in 0..600 {
            harness.frames(1);
            let geometry = harness.people[0].screen.geometry.borrow().clone();
            if geometry.is_some_and(|geometry| geometry.of_kind("item").count() > 0) {
                return true;
            }
        }
        false
    };
    assert!(drawn(&mut harness), "the first song's item is drawn in the arrangement");
    studio::harness::script(&mut harness, r#"Cody: do {"action": "perform.next_song"}"#, &base).expect("the next song");
    harness.settle_on_the_engines().expect("the windows follow");
    assert!(drawn(&mut harness), "the next song's item is drawn");
}

#[cfg(feature = "window")]
#[test]
fn the_arrangement_draws_the_setlists_song_in_the_shell() {
    the_arrangement_draws_the_songs(true, false, "arrangement-shell");
}

/// As the app starts on a setlist: the setlist opened, then the window.
#[cfg(feature = "window")]
#[test]
fn the_arrangement_draws_the_first_song_of_a_setlist_opened_before_the_window() {
    the_arrangement_draws_the_songs(true, true, "arrangement-shell-first");
}

#[test]
fn the_arrangement_draws_the_setlists_song() {
    the_arrangement_draws_the_songs(false, false, "arrangement-plain");
}
