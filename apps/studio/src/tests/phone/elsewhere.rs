//! A song on another of the person's computers, on the phone's own pages:
//! paired with, opened, heard, mixed and left as a thumb does it. It needs a
//! Session that offers its projects: `STUDIO_HOME_CODE` is the code that one
//! shows, `STUDIO_HOME_SONG` the song to open and mute a track of (one word)
//! and `STUDIO_SHOTS`, if set, the folder for its pictures.

use dioxus::prelude::ReadableExt as _;

use super::*;

/// A finger's journey there and back.
struct There {
    run: Run,
}

impl There {
    fn shot(&mut self, name: &str) {
        self.run.shot(name);
    }

    fn words(&self) -> String {
        self.run.window().tree().snapshot()
    }

    /// Where the window says the song is, seconds.
    fn playhead(&mut self) -> f32 {
        let phone = &mut self.run.harness.people[0];
        let screen = phone.screen.clone();
        phone.window.in_runtime(|| *screen.playhead.peek())
    }

    fn heard(&self) -> bool {
        self.run.has("[data-touch-line=good]")
    }
}

#[test]
#[ignore = "needs a Session that offers its projects (STUDIO_HOME_CODE)"]
fn a_song_on_another_computer_is_opened_heard_mixed_and_left() {
    let code = std::env::var("STUDIO_HOME_CODE").expect("STUDIO_HOME_CODE: the code the other computer shows");
    let song = std::env::var("STUDIO_HOME_SONG").expect("STUDIO_HOME_SONG: the song to open there");
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let run = Run::open(root.path(), &folders, &setlist);
    let engine = run.harness.engine.clone();
    let network = studio_assembly::network();
    engine.set_session_network(network.clone());
    let places = launcher_home::Places {
        songs: folders.songs.clone(),
        setlists: folders.setlists.clone(),
        recent_file: None,
        presets: root.path().join("Presets"),
        person: None,
    };
    crate::machines::start(
        &engine,
        &network,
        &carrier::Invite("127.0.0.1:1".into()),
        places,
        root.path().join("studio"),
        false,
    );
    let mut there = There { run };

    there.run.step = "Home";
    there.run.go("place=home");
    there
        .run
        .until("the computers", Duration::from_secs(10), |run| run.has("[data-pair]"));
    there.run.tap("[data-pair]");
    there
        .run
        .until("the code's field", Duration::from_secs(5), |run| run.has("[data-pair-code]"));
    there.run.tap("[data-pair-code]");
    for letter in code.trim().chars() {
        let none = blitz_traits::events::Modifiers::empty();
        there.run.harness.key("Phone", &letter.to_string(), none).expect("a key");
    }
    there.run.run_for(Duration::from_millis(300));
    there.shot("1-pairing");

    there.run.step = "pairing";
    there.run.tap("[data-pair-go]");
    there
        .run
        .until("the computer", Duration::from_secs(30), |run| run.has("[data-computer]"));
    there.run.step = "looking at what it has";
    there.run.tap("[data-computer]");
    let row = format!("[data-there-song={song}]");
    there.run.until("its songs", Duration::from_secs(30), |run| run.has(&row));
    there.run.run_for(Duration::from_millis(500));
    there.shot("2-its-songs");

    there.run.step = "opening it";
    let asked = Instant::now();
    there.run.tap(&format!("{row} [data-open]"));
    there.run.run_for(Duration::from_millis(600));
    there.shot("3-opening");
    there.run.until("the song's pages", Duration::from_secs(120), |run| {
        run.has("[data-session-touch=Play]") && run.has("[data-touch-line]")
    });
    eprintln!("on its pages after {:.1} s", asked.elapsed().as_secs_f64());
    assert!(engine.is_elsewhere());

    // Whatever was playing there before, it waits at its start.
    there.run.run_for(Duration::from_secs(1));
    assert!(!there.run.harness.engine.transport.sent().playing, "it plays by itself");
    there.run.step = "playing it";
    there.run.tap("[data-touch=play]");
    let until = Instant::now() + Duration::from_secs(20);
    while !(there.heard() && there.run.playing()) {
        there.run.frame();
        assert!(Instant::now() < until, "nothing is heard of it:\n{}", there.words());
    }
    let from = there.playhead();
    assert!(from < 10.0, "it began at {from} s, not its start");
    there.run.run_for(Duration::from_secs(5));
    let moved = there.playhead() - from;
    // Less than five: the harness renders a frame's sound a frame, and draws
    // fewer than sixty a second here.
    assert!((1.0..7.0).contains(&moved), "the playhead moves as it's heard: {moved} s in 5");
    there.shot("4-playing");

    there.run.step = "its mixer";
    let set = format!("setlist={}", elsewhere_view::SET);
    there.run.go(&format!("{set},set=session,tab=mixer,song=0"));
    there
        .run
        .until("the strips", Duration::from_secs(10), |run| run.has("[data-touch-strip]"));
    // In the engine's copy: the window's edit went by its session, home's.
    let mutes = |run: &Run| {
        let song = project::Project::state(&*run.harness.engine.project);
        let muted = song.tracks.all().iter().filter(|track| song.mixer.strip(track.id).muted);
        muted.count()
    };
    let before = mutes(&there.run);
    there.run.tap("[data-touch=mute]");
    there.run.until("the mute", Duration::from_secs(10), |run| mutes(run) != before);
    there.run.run_for(Duration::from_secs(1));
    there.shot("5-mixer");
    there.run.go(&format!("{set},set=session,tab=editor,song=0"));
    there
        .run
        .until("its recordings' shapes, from there", Duration::from_secs(30), |run| {
            arrange::drawn(run, "item%peaks").is_some()
        });
    there.run.run_for(Duration::from_secs(2));
    there.shot("6-arrangement");
    there.run.go(&format!("{set},set=session,tab=session,song=0"));

    there.run.step = "leaving it";
    there.run.tap("[data-touch=play]");
    there.run.run_for(Duration::from_secs(1));
    there.run.tap("[data-touch=line]");
    there
        .run
        .until("what the sign says", Duration::from_secs(5), |run| run.has("[data-leave]"));
    there.run.tap("[data-leave]");
    there.run.until("Home again", Duration::from_secs(30), |run| {
        run.has("[data-computers]") && !run.has("[data-session-touch]")
    });
    there.run.run_for(Duration::from_secs(2));
    assert!(!engine.is_elsewhere());
    there.shot("7-home-again");
}

/// Home, measuring whatever channel it's asked to: a drum bus through a
/// compressor.
struct Measures(std::sync::Weak<studio_engine::Engine>);

impl studio_engine::Away for Measures {
    fn say(&self, say: home_machine::desk::Say) -> bool {
        use home_machine::{
            desk::{News, Say},
            strips::{StripFigures, StripReading},
        };
        if let Say::Strip { point: Some(point) } = say {
            let engine = self.0.clone();
            let figures = StripFigures {
                integrated_lufs: -19.4,
                true_peak_dbtp: -6.2,
                rms_dbfs: -21.7,
                crest_db: 15.5,
            };
            let reading = StripReading {
                figures: Ok(Some(figures)),
                reduction_db: Some(3.4),
            };
            // As it comes over the line: later, and on another thread.
            std::thread::spawn(move || engine.upgrade().map(|engine| engine.home_says(News::Strip { point, reading })));
        }
        true
    }
    fn look_at(&self, _: &media::MediaId) {}
    fn look_into(&self, _: home_machine::effects::Question) {}
}

#[test]
#[ignore = "uses the phone window's process environment, run alone"]
fn a_joined_phones_meter_card_shows_what_home_measures() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=mixer,song=0"));
    run.until("the mixer", Duration::from_secs(20), |run| run.has("[data-touch-master]"));
    let engine = run.harness.engine.clone();
    engine.go_elsewhere(std::sync::Arc::new(Measures(std::sync::Arc::downgrade(&engine))));
    run.run_for(Duration::from_millis(300));
    let names: Vec<String> = project::Project::state(&*engine.project)
        .tracks
        .all()
        .iter()
        .map(|track| track.name.replace(' ', "\u{a0}"))
        .collect();
    // A folder's name folds it; held, it opens its meter.
    let folder = format!("[data-touch-strip={}] [data-touch-into]", names[0]);
    let at = run.window().middle(&folder).expect("a folder");
    run.harness.point_at("Phone", at).expect("the phone's window");
    run.harness.press("Phone").expect("pressed");
    run.run_for(Duration::from_millis(600));
    run.harness.release("Phone").expect("let go");
    run.until("the folder's meter", Duration::from_secs(10), |run| run.has("[data-meter-gr]"));
    run.tap("[data-meter-close]");
    run.run_for(Duration::from_millis(300));
    assert!(!run.has("[data-meter-showing]"));
    run.tap(&folder);
    // Another strip's opens and closes by its name.
    let name = |name: &String| format!("[data-touch-strip={name}] [data-touch=meter]");
    let has = |run: &Run| names.iter().map(name).find(|name| run.has(name));
    run.until("a strip that's no folder", Duration::from_secs(5), |run| has(run).is_some());
    let name = has(&run).expect("just seen");
    run.tap(&name);
    run.until("home's reading", Duration::from_secs(10), |run| run.has("[data-meter-gr]"));
    for figure in ["-19.4", "-6.2", "-21.7", "15.5", "3.4 dB"] {
        assert!(run.window().tree().snapshot().contains(figure), "{figure} isn't shown");
    }
    run.run_for(Duration::from_millis(300));
    run.shot("a59-meter-joined-phone");
    run.tap("[data-meter-point=input]");
    run.until("another point's", Duration::from_secs(10), |run| {
        run.has("[data-meter-showing=input]") && run.has("[data-meter-gr]")
    });
    run.tap("[data-meter-close]");
    run.run_for(Duration::from_millis(300));
    assert!(!run.has("[data-meter-showing]"), "put away");
    engine.come_home();
}
