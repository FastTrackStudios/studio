//! The lights' link hosted by the window's root, not by the launcher's
//! lights panel: a Studio with an engine, headless, on the Session
//! screenset (no Ignition tab, no launcher), hosts it; a phone joins and
//! drives the window's busk; a song switched to keeps it up, the phone on;
//! the setting off closes it, on opens it again. One test: the host is one
//! per process. Waits are on a condition, bounded, on the wall clock (the
//! link's turns run on real timers).

use std::{
    net::SocketAddr,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::harness::Harness;
use crate::lights_link;
use dioxus::prelude::ReadableExt;
use ignition_link::{DeskLink, Status};
use launcher_model::busk::{BuskPress, Hold, SongCues};
use launcher_model::live_fx::{FxItem, Tagged};

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// Two made-up songs and a setlist of them under `base`.
fn two_songs(base: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let _ = std::fs::remove_dir_all(base);
    let (songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    let mut entries = String::new();
    for (n, (title, at)) in [("One", 2.0), ("Two", 5.0)].into_iter().enumerate() {
        let folder = songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        let track = track::TrackId(1);
        let item = audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, at, 30.0);
        let project = project::ProjectState::default()
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack {
                    track: track::Track::new(track, "Reference"),
                }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item }),
            ])
            .expect("a song");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
        entries.push_str(&format!("    {{id {}, song {}, title \"{title}\"}}\n", n + 1, title.to_lowercase()));
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(
        setlists.join("set.setlist"),
        format!("version 1\nid set\nname \"Set\"\nentries (\n{entries})\n"),
    )
    .expect("the setlist");
    (songs, setlists)
}

/// Frames, and the phone's side read, until `done`, for at most ten seconds.
fn until(what: &str, harness: &mut Harness, mut phone: Option<&mut DeskLink>, mut done: impl FnMut(&Harness, Option<&DeskLink>) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        harness.frames(1);
        if let Some(phone) = phone.as_deref_mut() {
            phone.poll(now());
        }
        if done(harness, phone.as_deref()) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

/// The phone: joined to the link at `port` with `pass` as peer 42.
fn phone(port: u16, pass: &str) -> DeskLink {
    let pass = lan_carrier::Pass::parse(pass).expect("the pass");
    let carrier = lan_carrier::join(SocketAddr::from(([127, 0, 0, 1], port)), carrier::PeerId(42), &pass).expect("the phone joins");
    DeskLink::new(Arc::new(carrier))
}

fn chip(harness: &Harness) -> String {
    harness.people[0]
        .screen
        .lights_chip
        .peek()
        .clone()
        .map(|(words, _)| words)
        .unwrap_or_default()
}

#[test]
fn the_window_hosts_the_lights_link_with_no_lights_panel_across_song_changes_and_the_setting_turns_it_off() {
    // A program has one link, served by whichever window asks first: the
    // windows of the tests beside this one ask too.
    super::common::by_itself(
        "lights_link::the_window_hosts_the_lights_link_with_no_lights_panel_across_song_changes_and_the_setting_turns_it_off",
        hosts_the_link,
    );
}

fn hosts_the_link() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/lights-link");
    let (songs, setlists) = two_songs(&base);
    let settings = lights_link::LinkSettings {
        pass_file: base.join("lights-link.pass"),
        off_file: base.join("lights-link.off"),
        port: 0,
        forced_off: false,
    };
    lights_link::configure(settings);
    let (port, pass) = lights_link::hosted().expect("open at launch, before any window");

    let mut harness = Harness::open(&songs.join("One"), crate::harness::Options::default()).expect("the session opens");
    harness
        .join("Cody")
        .expect("a window on the Session screenset: no launcher, no Ignition tab");
    // The window's engine-served presses (`playback.*`), as the desktop's
    // windows have them (main.rs).
    let engine = harness.engine.clone();
    harness.people[0].studio.borrow_mut().set_recorder(engine);
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    until("the window serves the link", &mut harness, None, |h, _| {
        chip(h) == format!("Phone pass {pass}")
    });

    // A phone joins and drives the window's busk.
    let mut link = phone(port, &pass);
    until("the phone has the busk and a round trip", &mut harness, Some(&mut link), |h, p| {
        p.is_some_and(|p| p.busk().is_some() && matches!(p.status(now()), Status::Up { .. })) && chip(h).ends_with("1 phone")
    });
    link.press(BuskPress::Hold(Hold::BlueOut)).expect("sent");
    until(
        "blue out came back from the window's busk",
        &mut harness,
        Some(&mut link),
        |_, p| p.is_some_and(|p| p.busk().is_some_and(|b| b.hold == Some(Hold::BlueOut))),
    );

    // A song switched to: the link the same, the phone still on.
    harness.people[0].screen.perform(setlist::PerformAction::GoToSong {
        entry: setlist::EntryId(2),
    });
    // It opens on a thread of its own.
    until("Two is the song now", &mut harness, Some(&mut link), |h, _| {
        h.people[0].screen.set.peek().current == Some(setlist::EntryId(2))
    });
    harness.settle_on_the_engines().expect("the window follows to Two");
    assert_eq!(
        lights_link::hosted(),
        Some((port, pass.clone())),
        "the same link after the song change"
    );
    link.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
    until(
        "black out came back after the song change",
        &mut harness,
        Some(&mut link),
        |h, p| p.is_some_and(|p| p.busk().is_some_and(|b| b.hold == Some(Hold::BlackOut))) && chip(h).ends_with("1 phone"),
    );

    // Song cues from the phone reach the engine: a column the busk holds
    // locked against the song's next press under Off, let be under All.
    let wash = playback::ColumnId(1);
    let mut column = playback::Column::new(
        wash,
        "Wash colour",
        Some(palette::Target::Group("Wash".into())),
        playback::Family::Colour,
    );
    column.entries = vec![playback::Entry {
        id: playback::EntryId(1),
        name: "Red".into(),
        content: playback::Content::Off,
        mode: playback::Mode::default(),
        releases_all: false,
        tags: Vec::new(),
    }];
    harness.people[0]
        .screen
        .run_action(actions::Action::Desk(playback::DeskAction::AddColumn { column, index: 0 }));
    harness.frames(10);
    harness.people[0]
        .screen
        .run_playback(playback::PlaybackAction::SelectEntry {
            column: wash,
            entry: playback::EntryId(1),
        })
        .expect("the busk takes the wash");
    // The window hears of its own lights: what the strip says of a strobe.
    // (Not of its output: this engine has none, which it says as a refusal.)
    let safety = harness.people[0]
        .screen
        .read_action(actions::Action::LightsRead(lights::LightsRead::Safety));
    assert!(safety.is_some());
    let locked = |h: &Harness| h.people[0].screen.desk_live().columns.get(&wash).map(|state| state.locked);
    assert_eq!(locked(&harness), Some(false), "held, not locked, under All");
    link.press(BuskPress::SongCues(SongCues::Off)).expect("sent");
    until("Off locked the wash in the engine", &mut harness, Some(&mut link), |h, p| {
        locked(h) == Some(true) && p.is_some_and(|p| p.busk().is_some_and(|b| b.cues == SongCues::Off))
    });
    link.press(BuskPress::SongCues(SongCues::All)).expect("sent");
    until("All let it be again", &mut harness, Some(&mut link), |h, _| {
        locked(h) == Some(false)
    });

    // STOP from the phone, then Play: the engine lets go of the freeze and
    // the busk with it, the STOP button shown released on the phone too.
    let halt = Tagged {
        item: FxItem::Entry("Halt".into()),
        tags: vec!["stop".into()],
    };
    link.press(BuskPress::Stop {
        item: Some(halt),
        at: now(),
    })
    .expect("sent");
    until("STOP held, on the phone", &mut harness, Some(&mut link), |_, p| {
        p.is_some_and(|p| p.busk().is_some_and(|b| b.stop.is_some()))
    });
    harness.transport(transport::TransportAction::Play).expect("plays");
    until("Play let go of STOP, on the phone", &mut harness, Some(&mut link), |_, p| {
        p.is_some_and(|p| p.busk().is_some_and(|b| b.stop.is_none()))
    });
    harness.transport(transport::TransportAction::Stop).expect("stops");
    drop(link);

    // The setting off: no host, the chip says so, the port shut; kept.
    lights_link::set_on(false).expect("kept");
    assert!(base.join("lights-link.off").exists(), "kept for the next launch");
    assert!(lights_link::hosted().is_none(), "closed at once");
    until("the chip says off", &mut harness, None, |h, _| chip(h) == "Phone link off");
    harness.frames(30);
    assert!(lights_link::hosted().is_none(), "no window opens it again while off");
    assert!(
        std::net::TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(500)).is_err(),
        "nothing listens"
    );

    // On again: the window serves it again, with the pass kept.
    lights_link::set_on(true).expect("kept");
    until("hosted again", &mut harness, None, |h, _| {
        lights_link::hosted().is_some() && chip(h).starts_with("Phone pass")
    });
    assert_eq!(lights_link::hosted().map(|(_, again)| again), Some(pass), "the same pass");
    lights_link::unconfigure();
    assert!(lights_link::hosted().is_none(), "stopped on quit");
}

/// Hosting is the launch's to ask for: a Studio that didn't (the harness,
/// a headless look, a joined window) opens no port.
#[test]
fn settings_off_from_the_environment_host_nothing() {
    let off = lights_link::LinkSettings::of_this_machine(Some("/nonexistent".into()), &|name| {
        (name == "STUDIO_LIGHTS_LINK").then(|| "0".to_owned())
    })
    .expect("settings");
    assert!(!off.on());
    let on = lights_link::LinkSettings::of_this_machine(Some("/nonexistent".into()), &|_| None).expect("settings");
    assert!(on.on());
    assert_eq!(on.port, studio_assembly::LIGHTS_PORT);
}
