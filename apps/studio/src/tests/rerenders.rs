//! Moving the pointer re-renders nothing but the pointer (the plan's step
//! 3, the guide's `observability/screens.md`): every part of two windows
//! counts its renders while one person's pointer sweeps across the
//! arrangement, frames ticking as they would at 60 Hz.

use super::common;

use common::{Room, Window, engine};
use item::{Item, ItemId};
use project::{Project, ProjectState};
use track::{Track, TrackId};

/// How many pointer moves: about two seconds of a pointer moving, an
/// event a frame.
const MOVES: u32 = 120;

fn counts(window: &Window) -> Vec<(&'static str, u32)> {
    window.screen.renders.all().to_vec()
}

/// What rendered between `before` and `after`, by part.
fn rendered(before: &[(&'static str, u32)], after: &[(&'static str, u32)]) -> Vec<(&'static str, u32)> {
    before
        .iter()
        .zip(after)
        .map(|((name, then), (_, now))| (*name, now - then))
        .collect()
}

#[test]
fn moving_the_pointer_re_renders_nothing_but_the_pointer() {
    let engine = engine();
    let song = ProjectState::from_parts(
        (1..=8).map(|n| Track::new(TrackId(n), format!("Track {n}"))),
        (1..=8).map(|n| Item::new(ItemId(10 + n), TrackId(n), "audio", n as f64, 4.0)),
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut mine = Window::open(cody, Some(room.hub.clone()));
    let mut theirs = Window::open(carter, None);
    // Settle: a few frames for both, so first-frame work is behind us.
    for _ in 0..4 {
        mine.tick();
        theirs.tick();
    }
    let (mine_before, theirs_before) = (counts(&mine), counts(&theirs));

    for n in 0..MOVES {
        // What the arrangement reports as the pointer moves: time and track.
        let at = timeline_view_model::gesture::PointerAt {
            seconds: 3.0 + f64::from(n) * 0.1,
            track: Some(TrackId(1 + u64::from(n) % 8)),
            across: 0.5,
        };
        mine.does(|screen| screen.pointer_at(Some(at)));
        mine.tick();
        theirs.tick();
    }

    let mine_rendered = rendered(&mine_before, &counts(&mine));
    let theirs_rendered = rendered(&theirs_before, &counts(&theirs));
    eprintln!("over {MOVES} pointer moves and frames: the mover's window {mine_rendered:?}; the other window {theirs_rendered:?}");

    for (part, renders) in &mine_rendered {
        match *part {
            "pointer" => assert_eq!(*renders, MOVES, "our pointer's leaf draws once a move"),
            other => assert_eq!(*renders, 0, "{other} re-rendered {renders} times while only the pointer moved"),
        }
    }
    for (part, renders) in &theirs_rendered {
        match *part {
            // Presence goes out every other frame: at most one draw each.
            "others" => assert!(
                (1..=MOVES / 2 + 1).contains(renders),
                "the other window draws Cody's pointer at the presence rate: {renders}"
            ),
            other => assert_eq!(*renders, 0, "{other} re-rendered {renders} times in the other window"),
        }
    }
}

#[test]
fn an_edit_re_renders_the_panels_that_show_the_project_and_not_the_root() {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody.clone(), Some(room.hub.clone()));
    window.tick();
    let before = counts(&window);
    window.does(|screen| {
        screen.run_action(
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(5), "Keys"),
            }
            .into(),
        )
    });
    let after = rendered(&before, &counts(&window));
    eprintln!("one edit: {after:?}");
    let of = |part: &str| after.iter().find(|(name, _)| *name == part).map(|(_, n)| *n).expect("a part");
    assert_eq!(of("root"), 0, "the root reads no signal");
    assert!(of("arrangement") >= 1 && of("mixer") >= 1, "the panels showing the project draw it");
    assert_eq!((of("transport"), of("pointer")), (0, 0), "the transport and the pointer don't");
    // The track's lane drawn (a canvas paints its name: it's in what the
    // arrangement says it draws, not in the markup).
    window.tick();
    assert!(
        window.named("lane").iter().any(|name| name == "Keys"),
        "the new track's lane is drawn: {:?}",
        window.named("lane")
    );
}

/// The project's reads (`project.latest`) that start on this thread, once
/// it [`watch`](reads::watch)es, and the looks at the plug-in panels'
/// folders (`faces.look`) on any: a subscriber of its own, the process's
/// default, counting only the threads that ask.
mod reads {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    thread_local! {
        static READS: Cell<Option<u32>> = const { Cell::new(None) };
        static LOOKS: Cell<u32> = const { Cell::new(0) };
    }
    static LOOKS_ANYWHERE: AtomicU64 = AtomicU64::new(0);

    struct Counting(AtomicU64);

    impl Subscriber for Counting {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, span: &Attributes<'_>) -> Id {
            if span.metadata().name() == "project.latest" {
                READS.with(|reads| reads.set(reads.get().map(|n| n + 1)));
            }
            if span.metadata().name() == "faces.look" {
                LOOKS.with(|looks| looks.set(looks.get() + 1));
                LOOKS_ANYWHERE.fetch_add(1, Ordering::Relaxed);
            }
            Id::from_u64(self.0.fetch_add(1, Ordering::Relaxed))
        }
        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, _: &Event<'_>) {}
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    /// Count this thread's reads from now, from none.
    pub fn watch() {
        let _ = tracing::subscriber::set_global_default(Counting(AtomicU64::new(1)));
        READS.with(|reads| reads.set(Some(0)));
    }

    /// This thread's reads since the last take.
    pub fn take() -> u32 {
        READS.with(|reads| reads.replace(Some(0)).unwrap_or(0))
    }

    /// Looks at the folders so far: on this thread, and on every one.
    pub fn looks() -> (u32, u64) {
        (LOOKS.with(Cell::get), LOOKS_ANYWHERE.load(Ordering::Relaxed))
    }
}

/// A window with nothing changing never reads the project: it took it
/// once, and takes it again only when its version moves. The song view's
/// span read it every frame, a clone of the whole project a frame (60%
/// of a stage desk's idle thread).
#[test]
fn an_idle_window_never_reads_the_project_and_an_edit_reads_it_again() {
    reads::watch();
    let engine = engine();
    let song = ProjectState::from_parts(
        (1..=8).map(|n| Track::new(TrackId(n), format!("Track {n}"))),
        (1..=8).map(|n| Item::new(ItemId(10 + n), TrackId(n), "audio", n as f64, 4.0)),
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody, Some(room.hub.clone()));
    for _ in 0..4 {
        window.tick();
    }
    reads::take();
    for _ in 0..60 {
        window.tick();
    }
    assert_eq!(reads::take(), 0, "a second of idle frames reads nothing");
    window.does(|screen| {
        screen.run_action(
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(9), "Keys"),
            }
            .into(),
        )
    });
    window.tick();
    assert!(reads::take() >= 1, "an edit is read");
    window.tick();
    assert!(
        window.named("lane").iter().any(|name| name == "Keys"),
        "and drawn: {:?}",
        window.named("lane")
    );
}

/// The plug-in panels' folders are looked at for a saved file off the
/// window's thread: every file in them asked about, twice a second, held a
/// frame for 100 to 800 ms when the disk was busy.
#[test]
fn the_window_never_looks_through_the_panels_folders_itself() {
    reads::watch();
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody, Some(room.hub.clone()));
    let (here, anywhere) = reads::looks();
    // Until they've been looked at twice, by whoever does.
    let given_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while reads::looks().1 < anywhere + 2 {
        assert!(std::time::Instant::now() < given_up, "the folders are looked at");
        window.tick();
        std::thread::yield_now();
    }
    assert_eq!(reads::looks().0, here, "never on the window's thread");
}

/// One file's peaks landing draws that file's items again and no others:
/// a song cut into 25,000 slices of 1,000 files drew every one of them
/// again for each file, for as long as they took to load.
#[test]
fn a_files_peaks_landing_draws_no_other_files_items_again() {
    const SLICES: u64 = 40;
    let folder = tempfile::tempdir().expect("a folder");
    let engine = engine();
    engine.new_session(folder.path()).expect("a new session");
    std::fs::create_dir_all(folder.path().join("Media")).expect("its media folder");
    for name in ["Kick", "Bass"] {
        a_wav(&folder.path().join(format!("Media/{name}.wav")));
    }
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Kick")],
        (0..SLICES).map(|n| {
            let mut slice = Item::new(ItemId(10 + n), TrackId(1), audio_item::KIND, n as f64 * 0.1, 0.1);
            slice.data = audio_item::AudioItem::new("Media/Kick.wav").to_data();
            slice
        }),
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let peaks = engine.peaks.clone();
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody, Some(room.hub.clone()));
    // Its own peaks, landed and drawn (told at most every 150 ms).
    let given_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while window.screen.renders.lanes.waveforms.get() < SLICES as u32 {
        assert!(std::time::Instant::now() < given_up, "the slices' waveforms are drawn");
        window.tick();
        std::thread::yield_now();
    }
    for _ in 0..12 {
        window.tick();
    }
    let drawn = |window: &Window| {
        (
            window.screen.renders.lanes.arrangement.get(),
            window.screen.renders.lanes.waveforms.get(),
        )
    };
    let (renders, waveforms) = drawn(&window);
    media::PeakStore::build(&*peaks, media::MediaId("Media/Bass.wav".into())).expect("another file's peaks");
    for _ in 0..12 {
        window.tick();
    }
    let (renders_now, waveforms_now) = drawn(&window);
    assert!(renders_now > renders, "the arrangement was told of the new peaks");
    assert_eq!(waveforms_now, waveforms, "and drew none of the slices again");
}

/// A tenth of a second of a quiet square wave at `path`.
fn a_wav(path: &std::path::Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("the wav made");
    for n in 0..4_800 {
        writer
            .write_sample(if n % 100 < 50 { 4_000_i16 } else { -4_000 })
            .expect("a sample");
    }
    writer.finalize().expect("the wav written");
}

/// Ignition's Macros page, under the launcher's Ignition state, AUTO on
/// (as the page before it in the gallery leaves it): its clock ticking.
mod ignition_page {
    use crate::screen::{Platform, Screen};
    use dioxus::prelude::*;
    use launcher_model::navigation::Tab;

    #[component]
    pub fn Macros() -> Element {
        let platform: Platform = use_context();
        let screen = use_hook(|| Screen::of(&platform));
        use_context_provider(|| screen.clone());
        let shown = use_memo(|| true);
        let mut busk = crate::lights_busk::use_ignition(screen, shown);
        use_hook(move || busk.write().auto = true);
        rsx! {
            crate::launcher::IgnitionHere { tab: Tab::LightMacros, shows: Default::default(), feed: rsx! {} }
        }
    }
}

/// How long the page is watched for, still, with no input: AUTO's clock
/// ticks every 40 ms and thinks every 200.
const STILL_FOR: std::time::Duration = std::time::Duration::from_millis(800);

#[test]
fn ignitions_macros_page_with_auto_on_renders_nothing_more_while_nothing_changes() {
    use playback::{Column, ColumnId, Content, DeskAction, Entry, EntryId, Family, Mode};
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut wash = Column::new(
        ColumnId(1),
        "Wash colour",
        Some(palette::Target::Group("Wash".into())),
        Family::Colour,
    );
    wash.entries = vec![Entry {
        id: EntryId(1),
        name: "Off".into(),
        content: Content::Off,
        mode: Mode::default(),
        releases_all: false,
        tags: Vec::new(),
    }];
    common::run(&cody, actions::Action::Desk(DeskAction::AddColumn { column: wash, index: 0 })).expect("the desk takes a column");
    let platform = crate::screen::Platform {
        kind: "headless",
        studio: cody,
        hub: None,
        now_ms: || 0.0,
        next_frame: || Box::pin(std::future::pending()),
        screen: std::rc::Rc::new(std::cell::RefCell::new(None)),
        screenset: "Edit".to_owned(),
        presents: false,
        keeps_time: true,
        themes: None,
        keymaps: None,
        control: None,
        home: None,
    };
    let vdom = dioxus::prelude::VirtualDom::new(ignition_page::Macros).with_root_context(platform);
    let mut page = headless_window::Headless::new(vdom, (402, 874), 0.0);
    // Drawn, and drawn again: what the first frame starts (AUTO's first
    // pick, the desk read) settles.
    page.settle_until_quiet(0.0, std::time::Duration::from_millis(300), std::time::Duration::from_secs(5));
    assert!(
        page.tree()
            .elements
            .iter()
            .any(|element| element.attrs.iter().any(|(name, _)| name == "data-desk-group")),
        "the Groups page is drawn"
    );
    // Still: nothing re-renders, however long the clock runs.
    let watching = std::time::Instant::now();
    let mut updates = 0;
    while watching.elapsed() < STILL_FOR {
        if page.settle(0.0) {
            updates += 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        updates, 0,
        "the page re-rendered {updates} times in {STILL_FOR:?} with nothing changing"
    );
}

#[test]
fn a_measurement_stays_visible_and_cancellable_during_other_jobs() {
    use jobs::Jobs as _;
    let mut room = Room::new(engine(), 0);
    let person = room.join(1, "Editor");
    room.pump();
    let mut window = Window::open(person, Some(room.hub.clone()));
    let board = room.engine.jobs.clone();
    for label in ["Analysing audio", "Measuring loudness"] {
        let id = board.start(label.into(), 100, true);
        board.progress(id, 37, 100).unwrap();
        let other = board.start("Loading waveforms".into(), 12, false);
        window.does(|s| s.status.sample(s, false));
        window.settle();
        let html = window.html();
        assert!(html.contains("cancel-measurement"));
        assert!(html.contains(&format!("{label}  37%")));
        window.does(|s| s.run_action(actions::Action::Jobs(jobs::JobsAction::CancelJob { id })));
        assert!(board.is_cancelled(id));
        window.does(|s| s.status.sample(s, false));
        window.settle();
        assert!(!window.html().contains("cancel-measurement"));
        board.finish(id);
        board.finish(other);
    }
}

#[test]
fn status_keeps_the_page_still_as_a_job_advances() {
    use jobs::Jobs as _;
    let mut room = Room::new(engine(), 0);
    let person = room.join(1, "Editor");
    room.pump();
    let mut window = Window::open(person, Some(room.hub.clone()));
    let board = room.engine.jobs.clone();
    let id = board.start("Exporting mix".into(), 100, true);
    window.does(|s| s.status.sample(s, false));
    window.settle();
    let before = counts(&window);
    for done in 1..=100 {
        board.progress(id, done, 100).unwrap();
        window.does(|s| s.status.sample(s, false));
    }
    window.settle();
    assert_eq!(before, counts(&window));
    assert!(window.html().contains("100%"));
    let shown = window.does(crate::status::describe);
    assert_eq!(shown["jobs"][0]["done"], 100);
    window.does(|s| s.run_action(actions::Action::Jobs(jobs::JobsAction::CancelJob { id })));
    assert!(board.is_cancelled(id));
    board.finish(id);
}

#[test]
fn sound_standstill_replaces_activity_in_the_footer_only_until_recovery() {
    use dioxus::prelude::*;
    let mut room = Room::new(engine(), 0);
    let person = room.join(1, "Editor");
    room.pump();
    let mut window = Window::open(person, Some(room.hub.clone()));
    let line = "Sound is standing still: waiting for Compressor on Snare";
    window.does(|s| {
        let mut warning = s.status.standstill;
        warning.set(Some(line.into()));
    });
    window.settle();
    assert!(window.html().contains(line));
    window.does(|s| {
        let mut warning = s.status.standstill;
        warning.set(None);
    });
    window.settle();
    assert!(!window.html().contains("sound-standstill"));
}
