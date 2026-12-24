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
/// it [`watch`](reads::watch)es: a subscriber of its own, the process's
/// default, counting only the threads that ask.
mod reads {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    thread_local! {
        static READS: Cell<Option<u32>> = const { Cell::new(None) };
    }

    struct Counting(AtomicU64);

    impl Subscriber for Counting {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, span: &Attributes<'_>) -> Id {
            if span.metadata().name() == "project.latest" {
                READS.with(|reads| reads.set(reads.get().map(|n| n + 1)));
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
