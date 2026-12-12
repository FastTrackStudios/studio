//! Signal as the show's Signal device, following Session over the show
//! link (`docs/apps.md`): Session's side is a `show_link::ShowHost` on a
//! real relay on this machine; Signal dials it as `--follow-session` does.
//! The mode bar says the link and the song Session plays; with a rig
//! loaded, a song whose session holds a rig of its own plays that rig, and
//! a song with none leaves it. Nothing loads before Load.

mod common;

use std::time::Duration;

use common::{Run, SONG_RIG, desktop, library};
use show_follow::Cue;
use show_link::{HOST, ShowHost};
use show_position::ShowPosition;
use signal_assembly::ShowRelay;
use signal_pages::Mode;

const DESKTOP: (u32, u32) = (1280, 820);

/// Session's side: the show link's relay (kept: dropped, it closes) and
/// its host.
struct Session {
    _relay: ShowRelay,
    host: ShowHost,
    address: String,
    pass: String,
}

fn session() -> Session {
    let relay = ShowRelay::start_here().expect("the relay");
    let own = relay.join(HOST).expect("Session joins its relay");
    Session {
        address: relay.address(),
        pass: relay.pass(),
        host: ShowHost::new(own),
        _relay: relay,
    }
}

/// Session playing `entry` of the set, `seconds` in at `now` (ms).
fn cue(entry: setlist::EntryId, seconds: f64, now: f64) -> Cue {
    Cue {
        entry: Some(entry.0),
        position: ShowPosition {
            seconds,
            stamp: now,
            playing: true,
            ..ShowPosition::default()
        },
        section: None,
    }
}

#[test]
fn it_follows_the_song_session_plays_and_plays_that_songs_rig() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let mut session = session();
    let mode = Mode::Device {
        session: Some(session.address.clone()),
    };
    let (host, rigs) = desktop(root.path(), &library, mode, Some(session.pass.clone()));
    let mut run = Run::open(host, DESKTOP);
    // No rig remembered: Signal opens on the rig chooser; on without one.
    run.until("the rig chooser", Duration::from_secs(20), |run| run.has("[data-signal-rigs-back]"));
    run.tap("[data-signal-rigs-back]");
    let (one, two) = (library.entries[0].clone(), library.entries[1].clone());

    run.step = "joined";
    run.until("the Overview", Duration::from_secs(20), |run| run.showing("Overview"));
    assert!(run.has("[data-signal-mode=device]"), "the mode bar says Remote device");
    let mut playing = cue(one.0, 0.0, 0.0);
    let mut publish = |run: &mut Run, cue: &Cue| {
        let now = run.now();
        session.host.poll(now);
        session.host.publish(cue.clone(), now);
    };
    run.until_with(
        "the link up, on song one",
        Duration::from_secs(20),
        |run| publish(run, &playing),
        |run| run.has("[data-signal-link=up]") && run.has_value("data-signal-following", &one.1),
    );
    assert!(rigs.borrow().is_empty(), "following loads nothing: only Load does");

    run.step = "Load";
    run.tap("[data-signal-press=load]");
    run.until_with(
        "the rig playing",
        Duration::from_secs(10),
        |run| publish(run, &playing),
        |run| run.has("[data-signal-rig=playing]"),
    );
    assert_eq!(*rigs.borrow(), ["Worship Guitar"], "song one's session holds no rig: the library's");

    run.step = "Session goes to song two";
    playing = cue(two.0, 3.0, run.now());
    run.until_with(
        "song two and its rig",
        Duration::from_secs(10),
        |run| publish(run, &playing),
        |run| run.has_value("data-signal-following", &two.1) && run.text("[data-signal-rig]").contains(SONG_RIG),
    );
    assert_eq!(*rigs.borrow(), ["Worship Guitar", SONG_RIG], "song two's own rig, once");

    run.step = "Session goes back to song one";
    playing = cue(one.0, 0.0, run.now());
    run.until_with(
        "song one",
        Duration::from_secs(10),
        |run| publish(run, &playing),
        |run| run.has_value("data-signal-following", &one.1),
    );
    for _ in 0..20 {
        publish(&mut run, &playing);
        run.frame();
    }
    assert!(
        run.text("[data-signal-rig]").contains(SONG_RIG),
        "a song with no rig leaves the rig playing"
    );
    assert_eq!(rigs.borrow().len(), 2, "nothing more was made");
}

/// Whether the mode bar says song `title` is on, at `cue`.
/// Song `entry`'s sections as its session has them (name, start): the
/// first, then two more each the first of its name, both named apart
/// from the others: what the show says it is in.
fn three_sections(host: &signal_pages::HostRef, entry: setlist::EntryId) -> [(String, f64); 3] {
    // The set's order read first: it names each song's folder.
    let set = host.0.opens_on().expect("a set");
    host.0.order(&set).expect("its order");
    let song = host.0.song(entry).expect("the song's session reads");
    let mut seen: Vec<String> = Vec::new();
    let mut picked: Vec<(String, f64)> = Vec::new();
    for section in &song.base.sections {
        let name = section.name.trim().to_owned();
        let fresh = !seen.iter().any(|each| each.eq_ignore_ascii_case(&name));
        seen.push(name.clone());
        if fresh && (picked.is_empty() || section.end - section.start > 1.0) {
            picked.push((name, section.start));
        }
        if picked.len() == 3 {
            break;
        }
    }
    assert_eq!(picked.len(), 3, "the made-up song has three sections of their own names: {seen:?}");
    [picked[0].clone(), picked[1].clone(), picked[2].clone()]
}

fn shows(run: &common::Run, title: &str, cue: &str) -> bool {
    run.values("data-signal-following").iter().any(|(on, text)| on == title && text.contains(cue))
}

/// Following, the show's section plays its patch from the cue sheet: the
/// section said moves the sheet there, a song come with none said is its
/// first, a section not on the sheet leaves the patch, and the mode bar
/// names what's followed.
#[test]
fn it_plays_the_patch_of_the_section_the_show_is_in() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (one, two) = (library.entries[0].clone(), library.entries[1].clone());
    let home = root.path().join("signal-home");
    std::fs::create_dir_all(&home).expect("Signal's home");
    let mut session = session();
    let mode = Mode::Device {
        session: Some(session.address.clone()),
    };
    let (host, _rigs) = desktop(root.path(), &library, mode, Some(session.pass.clone()));
    let programmer = host.clone();
    let mut run = Run::open(host, DESKTOP);
    // No rig remembered: Signal opens on the rig chooser; on without one.
    run.until("the rig chooser", Duration::from_secs(20), |run| run.has("[data-signal-rigs-back]"));
    run.tap("[data-signal-rigs-back]");
    // The songs' own sections (a show's place is resolved through them).
    let [(intro, _), (chorus, chorus_at), (bridge, bridge_at)] = three_sections(&programmer, one.0);
    // Song two has no session: its cue is by the sheet's name alone.
    let verse = "Verse".to_owned();
    let sheet = serde_json::json!({
        "pedal": "",
        "songs": {
            one.1.clone(): [{"section": intro, "patch": "Clean Verb"}, {"section": chorus, "patch": "Drive"}],
            two.1.clone(): [{"section": verse, "patch": "crunch"}],
        }
    });
    std::fs::write(home.join(signal_assembly::CUE_SHEET), sheet.to_string()).expect("the sheet written");
    programmer.0.set_sections(one.0, vec![
        signal_pages::SongSection { name: intro.clone(), patch: "Clean Verb".into() },
        signal_pages::SongSection { name: chorus.clone(), patch: "Drive".into() },
    ]).expect("the sheet read");
    programmer.0.set_sections(two.0, vec![signal_pages::SongSection { name: verse.clone(), patch: "crunch".into() }]).expect("the sheet read");
    let mut publish = |run: &mut Run, cue: &Cue| {
        let now = run.now();
        session.host.poll(now);
        session.host.publish(cue.clone(), now);
    };
    let at = |entry: setlist::EntryId, seconds: f64, now: f64, section: &str| Cue {
        section: Some(section.to_owned()),
        ..cue(entry, seconds, now)
    };

    run.step = "the show in song one's chorus";
    let mut playing = at(one.0, chorus_at + 0.5, 0.0, &chorus);
    run.until_with(
        "song one's chorus patch",
        Duration::from_secs(20),
        |run| publish(run, &playing),
        |run| run.has("[data-signal-link=up]") && shows(run, &one.1, &format!("{chorus} · Drive (2/2)")),
    );
    assert!(run.text("[data-signal-link]").contains("Following Studio @ "), "the bar names what's followed: {}", run.text("[data-signal-link]"));

    run.step = "a section not on the sheet";
    playing = at(one.0, bridge_at + 0.5, run.now(), &bridge);
    // Long enough for the host to send it (no closer than 20 ms) and a tick to take it.
    let until = std::time::Instant::now() + Duration::from_millis(600);
    while std::time::Instant::now() < until {
        publish(&mut run, &playing);
        run.frame();
    }
    assert!(shows(&run, &one.1, &format!("{chorus} · Drive (2/2)")), "the patch stays");

    run.step = "program mode: a patch pressed in the bridge";
    programmer.0.program("crunch").expect("programmed");
    run.until("the bridge's new cue", Duration::from_secs(10), |run| shows(run, &one.1, &format!("{bridge} · crunch (3/3)")));
    let sheet = std::fs::read_to_string(home.join(signal_assembly::CUE_SHEET)).expect("the sheet");
    assert!(sheet.contains(&bridge), "kept in cues.json: {sheet}");
    programmer.0.program("Clean Verb").expect("programmed again");
    run.until("the bridge changed, not added", Duration::from_secs(10), |run| shows(run, &one.1, &format!("{bridge} · Clean Verb (3/3)")));

    run.step = "song two, no section said";
    playing = cue(two.0, 0.0, run.now());
    run.until_with(
        "song two's first patch",
        Duration::from_secs(10),
        |run| publish(run, &playing),
        |run| shows(run, &two.1, &format!("{verse} · crunch (1/1)")),
    );

    run.step = "back to song one's intro (three cues now, the bridge programmed)";
    playing = at(one.0, 0.0, run.now(), &intro.to_lowercase());
    run.until_with(
        "song one's intro patch",
        Duration::from_secs(10),
        |run| publish(run, &playing),
        |run| shows(run, &one.1, &format!("{intro} · Clean Verb (1/3)")),
    );
}

/// What can be followed is Session's show link and Signal's own; choosing
/// Signal's own stops following (the link says none), choosing Session
/// again follows it.
#[test]
fn signals_own_stops_following_and_session_follows_again() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let session = session();
    let mode = Mode::Device {
        session: Some(session.address.clone()),
    };
    let (host, _rigs) = desktop(root.path(), &library, mode, Some(session.pass.clone()));
    let sources = host.0.sources();
    assert_eq!(sources.len(), 2, "{sources:?}");
    assert!(sources[0].starts_with("Studio @ "), "Session's show link: {sources:?}");
    assert_eq!(sources[1], signal_live_view::status::OWN);
    assert!(host.0.tick().link != signal_pages::Link::None, "following from the start");
    host.0.follow(None);
    assert_eq!(host.0.tick().link, signal_pages::Link::None, "Signal's own: no link");
    host.0.follow(Some(sources[0].clone()));
    assert!(host.0.tick().link != signal_pages::Link::None, "following again");
    let standalone = desktop(root.path(), &library, Mode::Standalone, None).0;
    assert_eq!(standalone.0.sources(), [signal_live_view::status::OWN], "standalone: its own alone");
}

/// Song `title` on at `cue`, as the window's root says it (the rig
/// screen's top bar names no song).
fn on_root(run: &Run, title: &str, cue: &str) -> bool {
    run.values("data-signal-on").iter().any(|(on, _)| on.starts_with(title) && on.contains(cue))
}

/// Program mode on the rig screen: off (or not following, when it can't be
/// pressed) a patch pressed only plays; on while following, the patch
/// pressed goes into the section the show is in (`host.program`), kept in
/// cues.json.
#[test]
fn program_mode_writes_a_pressed_patch_into_the_section_the_show_is_in() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let one = library.entries[0].clone();
    let home = root.path().join("signal-home");
    std::fs::create_dir_all(&home).expect("Signal's home");
    let mut session = session();
    let mode = Mode::Device {
        session: Some(session.address.clone()),
    };
    let (host, _rigs) = desktop(root.path(), &library, mode, Some(session.pass.clone()));
    let editor = host.clone();
    let mut run = Run::open(host, DESKTOP);
    run.until("the rig chooser", Duration::from_secs(20), |run| run.has("[data-signal-rigs-back]"));
    run.tap("[data-signal-rigs-back]");
    let [(intro, _), (chorus, chorus_at), (bridge, bridge_at)] = three_sections(&editor, one.0);
    editor.0.set_sections(one.0, vec![
        signal_pages::SongSection { name: intro.clone(), patch: "Clean Verb".into() },
        signal_pages::SongSection { name: chorus.clone(), patch: "Drive".into() },
    ]).expect("the sheet written");
    run.until("the Overview", Duration::from_secs(20), |run| run.showing("Overview"));
    run.tap("[data-home-press=open-view]");
    run.until("the rig's screen", Duration::from_secs(10), |run| run.has("[data-signal-program]"));
    run.tap("[data-side-tab=Setlist]");
    let mut publish = |run: &mut Run, cue: &Cue| {
        let now = run.now();
        session.host.poll(now);
        session.host.publish(cue.clone(), now);
    };
    let at = |seconds: f64, now: f64, section: &str| Cue {
        section: Some(section.to_owned()),
        ..cue(one.0, seconds, now)
    };

    run.step = "following, in a section not on the sheet";
    let mut playing = at(chorus_at + 0.5, 0.0, &chorus);
    run.until_with("the chorus", Duration::from_secs(20), |run| publish(run, &playing), |run| on_root(run, &one.1, &format!("{chorus} · Drive (2/2)")));
    playing = at(bridge_at + 0.5, run.now(), &bridge);
    let until = std::time::Instant::now() + Duration::from_millis(600);
    while std::time::Instant::now() < until {
        publish(&mut run, &playing);
        run.frame();
    }
    run.until("Program can be pressed", Duration::from_secs(10), |run| run.has("[data-signal-program=off]"));
    run.until("the stacks", Duration::from_secs(10), |run| run.has("[data-signal-stacks] [data-signal-stack]"));
    let stacks = run.values("data-signal-stack");
    let off = run.values("data-signal-stack-on").into_iter().position(|(on, _)| on == "off").expect("a stack not playing");
    let name = stacks[off].0.clone();

    run.step = "Program off: a patch pressed only plays";
    let before = std::fs::read_to_string(home.join(signal_assembly::CUE_SHEET)).expect("the sheet");
    run.tap(&format!("[data-signal-stack={name}]"));
    run.until("it plays", Duration::from_secs(10), |run| run.values("data-signal-stack-on").get(off).is_some_and(|(on, _)| on == "on"));
    assert_eq!(std::fs::read_to_string(home.join(signal_assembly::CUE_SHEET)).expect("the sheet"), before, "nothing written");
    assert!(on_root(&run, &one.1, &format!("{chorus} · Drive (2/2)")), "the cue stays");

    run.step = "Program on: the patch pressed goes into the bridge";
    run.tap("[data-signal-program=off]");
    run.until("lit", Duration::from_secs(10), |run| run.has("[data-signal-program=on]"));
    let other = run.values("data-signal-stack-on").into_iter().position(|(on, _)| on == "off").expect("another stack");
    let name = run.values("data-signal-stack")[other].0.clone();
    run.tap(&format!("[data-signal-stack={name}]"));
    run.until("the bridge's cue", Duration::from_secs(10), |run| on_root(run, &one.1, &format!("{bridge} · ")));
    let sheet = std::fs::read_to_string(home.join(signal_assembly::CUE_SHEET)).expect("the sheet");
    assert!(sheet.contains(&bridge), "kept in cues.json: {sheet}");

    run.step = "Program off again";
    run.tap("[data-signal-program=on]");
    run.until("off", Duration::from_secs(10), |run| run.has("[data-signal-program=off]"));
}
