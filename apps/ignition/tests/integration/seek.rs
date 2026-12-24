//! Ignition's transport and progress bar on the recital, in process, at a
//! phone's size (docs/apps.md, Ignition's playback): the set opened, Open
//! into Ignition's view, the song's bar over the transport on its tabs. A
//! tap on a section seeks there: the engine's playhead, the bar's section
//! and the lights follow, the lights the show's state at that point (the
//! same bytes however it's reached, not hits replayed). A drag along the
//! bar seeks where it's let go.
//!
//! The recital is the owner's library, named by `IGNITION_RECITAL` (a
//! folder with Songs/ and Setlists/) and copied; without it the test says
//! so and passes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use project::Project as _;
use setlist::SetlistStore as _;
use studio::harness::{Harness, Mode, Options};
use transport::Transport as _;

/// The phone's screen, points (an iPhone 16 Pro).
const SCREEN: (u32, u32) = (402, 874);

struct Run {
    harness: Harness,
    step: String,
}

impl Run {
    fn frame(&mut self) {
        self.harness.frames(1);
    }

    fn until(&mut self, what: &str, most: Duration, done: impl Fn(&mut Run) -> bool) {
        let until = Instant::now() + most;
        loop {
            self.frame();
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < until,
                "{}: {what} never came (playhead {:.3} s, bar on {:?})",
                self.step,
                self.playhead(),
                self.bar_now()
            );
        }
    }

    fn has(&self, selector: &str) -> bool {
        self.harness.people[0].window.find(selector).is_some()
    }

    fn tap(&mut self, selector: &str) {
        let at = self.harness.people[0]
            .window
            .middle(selector)
            .unwrap_or_else(|| panic!("{}: nothing at {selector}", self.step));
        self.harness.point_at("Phone", at).expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        self.harness.release("Phone").expect("let go");
        self.frame();
    }

    /// The engine's playhead, seconds, as sent to it.
    fn playhead(&self) -> f64 {
        let transport = &self.harness.engine.transport;
        let state = transport.sent();
        state.rate.seconds(state.position_at(transport.now())).0
    }

    /// The section the bar says the playhead is in.
    fn bar_now(&self) -> Option<usize> {
        let tree = self.harness.people[0].window.tree();
        tree.elements
            .iter()
            .find_map(|element| element.attr("data-progress-now").map(str::to_owned))
            .and_then(|now| now.parse().ok())
    }

    /// The lights as they leave the engine, once they've held still for a
    /// few frames (a seek's state built and published).
    fn settled_lights(&mut self) -> Vec<u8> {
        // Still for 20 frames and 1.5 s: on a loaded machine a seek's state
        // can take longer than 20 frames to build, and the old place's
        // lights hold still meanwhile.
        let mut last = Vec::new();
        let (mut still, mut since) = (0, Instant::now());
        let until = Instant::now() + Duration::from_secs(20);
        while still < 20 || since.elapsed() < Duration::from_millis(1500) {
            self.frame();
            let now = self
                .harness
                .engine
                .lights()
                .map(|lights| lights.levels.iter().flatten().copied().collect::<Vec<u8>>())
                .unwrap_or_default();
            if now == last {
                still += 1;
            } else {
                (still, since) = (0, Instant::now());
            }
            last = now;
            assert!(Instant::now() < until, "{}: the lights never settled", self.step);
        }
        last
    }

    /// A tap on section `index` of the song bar: the playhead at its start
    /// and the bar on it; the lights there.
    fn seek_to_section(&mut self, index: usize, start: f64) -> Vec<u8> {
        self.step = format!("section {index} at {start:.2} s");
        self.tap(&format!("[data-progress-section=\"{index}\"]"));
        self.until("the playhead there and the bar on it", Duration::from_secs(10), |run| {
            (run.playhead() - start).abs() < 0.05 && run.bar_now() == Some(index)
        });
        self.settled_lights()
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("made");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copied");
        }
    }
}

#[test]
fn a_seek_on_ignitions_bar_moves_the_playhead_the_section_and_the_lights_to_that_point() {
    let _turn = super::one_launch_at_a_time();
    let Some(recital) = std::env::var_os("IGNITION_RECITAL").map(PathBuf::from) else {
        eprintln!("IGNITION_RECITAL isn't set: the recital isn't played");
        return;
    };
    let root = tempfile::tempdir().expect("a folder");
    let library = root.path().join("library");
    copy_tree(&recital, &library);
    let folders = library_bundle::Folders::in_root(&library);
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let set = store
        .setlists()
        .setlists()
        .next()
        .map(|set| set.id.clone())
        .expect("the recital's set");
    let follow = root.path().join("home-at");
    std::fs::write(&follow, format!("setlist={}", set.0)).expect("the place to start");
    // SAFETY of the call: the in-process launches take turns
    // (`super::one_launch_at_a_time`), and it is set before the launch that reads it.
    unsafe { std::env::set_var("STUDIO_LAUNCHER_FOLLOW", &follow) };
    studio::launch::act_as(studio::launch::Product::Ignition);
    let env = |name: &str| match name {
        studio_config::ENV_SONGS => Some(folders.songs.display().to_string()),
        studio_config::ENV_SETLISTS => Some(folders.setlists.display().to_string()),
        _ => None,
    };
    let platform = studio_config::Platform {
        config_dir: None,
        data_dir: Some(library.clone()),
        home_dir: None,
    };
    let config = studio_config::load(&env, &platform, &|_| Ok(None)).expect("the configuration");
    let places = Rc::new(studio::launcher::Places::of(&config, Some(&library), &|_| None));
    let first = std::fs::read_dir(&folders.songs)
        .expect("the songs")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| library_bundle::session_file(path).is_some_and(|file| file.exists()))
        .expect("a song with a session");
    let options = Options {
        size: SCREEN,
        hz: 60.0,
        mode: Mode::Live,
        screenset: studio::launcher::LAUNCHER.to_owned(),
        shell: true,
        home: Some(places),
        ..Options::default()
    };
    let mut harness = Harness::open(&first, options).expect("the engine opens a song");
    harness.engine.open_library(&config);
    harness.join("Phone").expect("the phone's window");
    harness
        .setlist(
            &folders.songs.display().to_string(),
            &folders.setlists.display().to_string(),
            &set.0,
        )
        .expect("the recital opened");
    let mut run = Run {
        harness,
        step: "Open Ignition".to_owned(),
    };

    run.until("the bar over the transport", Duration::from_secs(30), |run| {
        run.has("[data-home-progress=app] [data-progress-song]") && run.has("[data-home-transport]")
    });

    // The song the engine has, by the same model the bar draws.
    let song = progress_view_model::song(&run.harness.engine.project.state());
    assert!(
        song.sections.len() >= 2,
        "the recital's first song has sections: {:?}",
        song.sections.iter().map(|section| &section.name).collect::<Vec<_>>()
    );
    let start_of = |index: usize| song.sections[index].start;

    let first_lights = run.seek_to_section(0, start_of(0));
    // The first section whose lights aren't the first's: a look of its own.
    let mut there = None;
    for index in 1..song.sections.len() {
        let lights = run.seek_to_section(index, start_of(index));
        if lights != first_lights {
            there = Some((index, lights));
            break;
        }
    }
    let (index, lights) = there.expect("some section of the song lights differently from its first");
    // Reached again from elsewhere (back at the start, then the last
    // section): the same bytes, the show's state there.
    run.seek_to_section(0, start_of(0));
    let last = song.sections.len() - 1;
    run.seek_to_section(last, start_of(last));
    assert_eq!(
        run.seek_to_section(index, start_of(index)),
        lights,
        "section {index} lights the same however it's reached"
    );

    // A drag along the bar, let go three quarters across: there.
    run.step = "a drag along the bar".to_owned();
    let (left, top, width, height) = run.harness.people[0]
        .window
        .find("[data-home-progress=app] [data-progress-song]")
        .expect("the song bar");
    let y = top + height / 2.0;
    run.harness.point_at("Phone", (left + width * 0.2, y)).expect("the phone's window");
    run.harness.press("Phone").expect("pressed");
    for step in 1..=10 {
        let x = left + width * (0.2 + 0.055 * step as f32);
        run.harness.point_at("Phone", (x, y)).expect("the phone's window");
        run.frame();
    }
    run.harness.release("Phone").expect("let go");
    let wanted = progress_view_model::seek_to_fraction(&song, 0.75).expect("the song has a length");
    run.until("the playhead where the drag let go", Duration::from_secs(10), |run| {
        (run.playhead() - wanted).abs() < song.length() * 0.02
    });
}
