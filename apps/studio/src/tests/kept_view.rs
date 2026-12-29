//! A song opened again looks as it was left on this computer
//! (`crate::kept_view`): in a new start of the app and in the same one,
//! edited meanwhile or not. One never opened here, another song in its
//! place and a file that doesn't read look as they always did.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use dock_model::dockspace::{Rect, Shown, Side};
use item::{Item, ItemAction, ItemId};
use project::Project as _;
use sync::SharedDocument as _;
use timeline::{Pick, TimelineAction, View};
use track::{Track, TrackAction, TrackId};

use super::common::{self, Window};
use super::two_studios::Running;
use crate::hub::Hub;
use crate::launcher::{self as home, Places};
use crate::screen::Screen;
use crate::studio::Studio;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const KEYS: TrackId = TrackId(3);
const PIANO: TrackId = TrackId(4);

/// Session started on this computer, its window drawn.
struct App {
    engine: Arc<studio_engine::Engine>,
    hub: Rc<RefCell<Hub>>,
    person: Rc<RefCell<Studio>>,
    places: Rc<Places>,
    window: Window,
}

fn views(computer: &Path) -> PathBuf {
    computer.join("state/Views")
}

impl App {
    /// Started on nothing, or on `song` as a double-click on it does: its
    /// window comes once it's read.
    fn start(computer: &Path, song: Option<&Path>) -> App {
        let places = Rc::new(super::launcher::places(computer));
        let network = Arc::new(carrier_fake::FakeNetwork::new());
        let mut running = Running::on(network, common::engine(), 1, carrier::ConnectionAction::Share);
        if let Some(song) = song {
            running.engine.open(song).expect("the song opens");
        }
        super::two_studios::settle(&mut [&mut running]);
        crate::kept_view::keep(&running.engine, &running.person, views(computer), song.is_some());
        let Running { engine, hub, person, .. } = running;
        let hub = Rc::new(RefCell::new(hub));
        let window = Window::open_sized(person.clone(), Some(hub.clone()), home::PROJECT, Some((1600, 1000)));
        let mut app = App {
            engine,
            hub,
            person,
            places,
            window,
        };
        app.frames(crate::song_views::HOLD_FRAMES as usize + 4);
        app
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.window.tick();
        }
    }

    /// Until the window has all of the engine's song and shows it.
    fn arrives(&mut self) {
        let begun = std::time::Instant::now();
        loop {
            self.window.tick();
            let here = self.person.borrow().version() == self.engine.shared().version();
            let is_opening = self.hub.borrow().opening_in_window();
            if here && !is_opening {
                // Its whole length across, unless it was left another way.
                return self.frames(crate::song_views::HOLD_FRAMES as usize + 4);
            }
            assert!(
                begun.elapsed() < std::time::Duration::from_secs(30),
                "the song never arrived: opening {is_opening}, all of it here {here}"
            );
            // It's read on another thread.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// `song` opened from Home.
    fn open(&mut self, song: &Path) {
        home::open_project(&mut self.hub.borrow_mut(), &self.places, song, common::now_ms()).expect("opening");
        self.arrives();
    }

    /// A new song: drums and keys, each in its folder.
    fn new_song(&mut self) -> PathBuf {
        let song = home::new_project(&mut self.hub.borrow_mut(), &self.places, common::now_ms()).expect("a new song");
        self.arrives();
        for (id, name, parent) in [
            (DRUMS, "Drums", None),
            (KICK, "Kick", Some(DRUMS)),
            (KEYS, "Keys", None),
            (PIANO, "Piano", Some(KEYS)),
        ] {
            let track = Track {
                parent,
                ..Track::new(id, name)
            };
            self.engine
                .project
                .execute_all(vec![TrackAction::AddTrack { track }.into()])
                .expect("a track");
        }
        let item = Item::new(ItemId(1), KICK, "audio", 0.0, 60.0);
        self.engine
            .project
            .execute_all(vec![ItemAction::AddItem { item }.into()])
            .expect("an item");
        self.arrives();
        song
    }

    fn does(&mut self, action: TimelineAction) {
        self.window.does(|screen| screen.run_action(action.into()));
        self.frames(1);
    }

    /// The drums opened, the kick selected with its takes shown, zoomed in
    /// and scrolled both ways, the mixer open and high.
    fn work(&mut self) {
        for action in [
            TimelineAction::FoldTrack {
                track: DRUMS,
                folded: false,
            },
            TimelineAction::ShowLanes { track: KICK, shown: true },
            TimelineAction::SelectTracks {
                tracks: vec![KICK],
                how: Pick::Only,
            },
            TimelineAction::SetZoom { zoom: 222.0 },
            TimelineAction::ScrollTo { at: 12.5 },
            TimelineAction::ScrollTracks { top: 60.0 },
        ] {
            self.does(action);
        }
        self.window.does(|screen| screen.toggle_panel("mixer")).expect("the mixer opens");
        self.high(512.0);
    }

    /// The mixer made this high by hand.
    fn high(&mut self, px: f32) {
        self.window.does(|screen| {
            let dock = screen.shown_dock().expect("a dock");
            dock.edit(|space| space.set_edge_size(Side::Bottom, px));
        });
        self.frames(2);
    }

    /// The app ends.
    fn quit(self) {
        crate::kept_view::finish_here();
    }

    fn view(&self) -> View {
        self.person.borrow().timeline().view.clone()
    }

    fn selected(&self) -> Vec<TrackId> {
        self.person.borrow().timeline().presence.tracks.clone()
    }

    fn clicks(&self) -> bool {
        use transport::Transport as _;
        self.engine.transport.sent().metronome
    }

    fn set_click(&mut self, on: bool) {
        self.window
            .does(|screen| screen.run_action(transport::TransportAction::SetMetronome { on }.into()));
        self.frames(2);
    }

    /// The mixer's height, if it's open.
    fn mixer(&self) -> Option<f32> {
        let look = |screen: &Screen| {
            let space = screen.shown_dock().expect("a dock").space();
            let mixer = space.of_kind("mixer").next().expect("a mixer").id;
            let front = space
                .edges
                .bottom
                .root
                .as_ref()?
                .stacks()
                .iter()
                .any(|stack| stack.active_tab() == Some(mixer));
            (front && space.edges.bottom.shown == Shown::Open).then_some(space.edges.bottom.size)
        };
        self.window
            .dom
            .in_scope(dioxus::prelude::ScopeId::ROOT, || look(&self.window.screen))
    }

    #[track_caller]
    fn is_as_left(&self) {
        let view = self.view();
        assert_eq!((view.zoom, view.scroll, view.top), (222.0, 12.5, 60.0), "zoomed and scrolled");
        assert_eq!(view.folded, [KEYS], "the drums open, the keys shut");
        assert_eq!(view.lanes_shown, [KICK]);
        assert_eq!(self.selected(), [KICK]);
        assert_eq!(self.mixer(), Some(512.0), "the mixer open, as high");
    }

    /// As a song never opened here: each folder shut, nothing selected.
    #[track_caller]
    fn is_as_new(&self) {
        let view = self.view();
        assert_eq!((view.folded, view.lanes_shown), (vec![DRUMS, KEYS], Vec::new()));
        assert!(self.selected().is_empty());
    }

    /// The same, in an app just started.
    #[track_caller]
    fn starts_as_new(&self) {
        self.is_as_new();
        let view = self.view();
        assert_eq!((view.scroll, view.top), (0.0, 0.0), "from its start");
        let whole = self.window.geometry().visible.w / 60.0;
        assert!((view.zoom - whole).abs() < 0.1, "its minute across: {} of {whole}", view.zoom);
        assert_eq!(self.mixer(), None);
    }
}

/// The owner's every start: the song named, its window drawn once it's
/// read. It isn't the song's: not a byte of it changes, nothing to undo.
#[test]
fn a_song_looks_as_it_was_left_when_session_starts_again() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    app.starts_as_new();
    app.work();
    app.quit();

    let mut app = App::start(computer.path(), Some(&song));
    app.is_as_left();
    let held = app.engine.shared().version();
    app.frames(60);
    app.is_as_left();
    assert_eq!(app.engine.shared().version(), held, "nothing was done to the song");
    let kept: Vec<_> = std::fs::read_dir(views(computer.path())).expect("a folder").collect();
    assert_eq!(kept.len(), 1, "one file, on this computer");
    let beside = std::fs::read_dir(&song).expect("the song's folder").flatten();
    assert!(
        !beside
            .map(|file| file.file_name())
            .any(|name| name.to_string_lossy().contains("View")),
        "nothing in the song's folder"
    );
}

/// From song to song in one run, an edit made in the first since.
#[test]
fn a_song_gone_back_to_looks_as_it_was_left() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let river = app.new_song();
    app.work();
    app.new_song();
    app.is_as_new();
    app.open(&river);
    app.is_as_left();
    app.engine
        .project
        .execute_all(vec![
            TrackAction::RemoveTrack { id: PIANO }.into(),
            TrackAction::RemoveTrack { id: KEYS }.into(),
        ])
        .expect("the keys go");
    app.arrives();
    app.new_song();
    app.open(&river);
    assert_eq!(
        (app.view().zoom, app.view().folded),
        (222.0, Vec::new()),
        "what's still there is as it was"
    );
    assert_eq!(app.selected(), [KICK]);
}

/// The metronome is each song's: off in one opened here first, as it was
/// left in one opened again.
#[test]
fn the_metronome_is_as_it_was_left_in_each_song() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let river = app.new_song();
    app.set_click(true);
    let shore = app.new_song();
    app.set_click(false);
    app.open(&river);
    assert!(app.clicks(), "on, as it was left");
    app.open(&shore);
    assert!(!app.clicks(), "off, as it was left");
    app.open(&river);
    app.quit();

    assert!(App::start(computer.path(), Some(&river)).clicks(), "and in another run");
    let mut app = App::start(computer.path(), Some(&shore));
    assert!(!app.clicks());
    app.set_click(true);
    app.quit();
    let elsewhere = tempfile::tempdir().expect("another computer");
    assert!(
        !App::start(elsewhere.path(), Some(&shore)).clicks(),
        "never opened there: it plays as it is"
    );
}

/// The chorus being mixed was to be looped, and found, again at every
/// opening. A song never looped isn't by the one before it.
#[test]
fn a_song_has_its_loop_and_its_playhead_as_they_were_left() {
    use transport::{Transport as _, TransportAction as T};
    let plays = |app: &App| {
        // What was asked is applied as a block is played.
        app.engine.render_into(4096, &mut Vec::new()).expect("a block");
        let state = app.engine.transport.state();
        let seconds = |at| state.rate.seconds(at).0;
        let range = state.loop_range.filter(|_| state.looping);
        (
            seconds(state.position_at(app.engine.transport.now())),
            range.map(|range| (seconds(range.start), seconds(range.end))),
        )
    };
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let river = app.new_song();
    for action in [
        T::SetLoopRange { start: 20.0, end: 30.0 },
        T::SetLooping { on: true },
        T::Seek { seconds: 24.0 },
    ] {
        app.window.does(|screen| screen.run_action(action.into()));
    }
    let left = (24.0, Some((20.0, 30.0)));
    assert_eq!(plays(&app), left);
    app.frames(2);
    let shore = app.new_song();
    assert_eq!(plays(&app), (0.0, None), "another song, from its start");
    app.open(&river);
    assert_eq!(plays(&app), left, "gone back to");
    assert_eq!(app.person.borrow().loop_range(), left.1, "the loop is drawn too");
    app.frames(2);
    app.quit();
    assert_eq!(plays(&App::start(computer.path(), Some(&river))), left, "and in another run");
    let other = App::start(computer.path(), Some(&shore));
    assert_eq!(plays(&other), (0.0, None));
    assert!(
        other.person.borrow().loop_range().is_none(),
        "no range borrowed from the previous song"
    );
}

/// A window opens small and is made big a moment later: what fitted the
/// small one isn't what was left. A panel moved by hand stays as moved.
#[test]
fn a_window_made_bigger_has_its_panels_as_they_were_left() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    app.work();
    app.quit();

    let small = |app: &mut App| {
        app.window.does(|screen| screen.measured((900.0, 500.0)));
        app.frames(2);
    };
    let big = |app: &mut App| {
        app.window.does(|screen| screen.measured((1600.0, 980.0)));
        app.frames(2);
    };
    let mut app = App::start(computer.path(), Some(&song));
    small(&mut app);
    assert_eq!(app.mixer(), Some(340.0), "the arrangement keeps its room");
    app.quit();
    let mut app = App::start(computer.path(), Some(&song));
    app.is_as_left();
    small(&mut app);
    big(&mut app);
    app.is_as_left();
    small(&mut app);
    app.high(200.0);
    big(&mut app);
    assert_eq!(app.mixer(), Some(200.0), "as somebody made it");
}

/// An effect's window left open comes back where it was. Only one a hand
/// put there is known as that: the others open beside their strips again,
/// as big as the window there is then has room for.
#[test]
fn an_effects_window_left_open_is_put_there_by_hand_only_when_it_was() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    let block = signal::Block::signal("10", "eq");
    let adds = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    let adds = effect_chains::EffectsAction {
        owner: effect_chains::Owner::Track(KICK),
        action: adds,
    };
    app.engine.project.execute_all(vec![adds.into()]).expect("an EQ");
    app.arrives();
    app.window.does(|screen| {
        let dock = screen.shown_dock().expect("a dock");
        let panel = dock.open("effect").expect("its window");
        dock.set_state(panel, "10".into());
    });
    app.frames(4);
    // Its bounds, whether a hand put it there, and whether it sized it.
    let is = |app: &mut App| {
        app.window.does(|screen| {
            let space = screen.shown_dock().expect("a dock").space();
            assert_eq!(space.of_kind("effect").count(), 1, "its window is open");
            let by_hand = screen.by_hand(&space);
            (space.floats[0].bounds, by_hand.placed == [10], by_hand.sized == [10])
        })
    };
    let same = |one: Rect, other: Rect| {
        let apart = [one.x - other.x, one.y - other.y, one.w - other.w, one.h - other.h];
        assert!(apart.iter().all(|apart| apart.abs() < 0.1), "{one:?}, not {other:?}");
    };
    let measured = |app: &mut App, size: (f32, f32)| {
        app.window.does(|screen| screen.measured(size));
        app.frames(4);
    };
    let to = |app: &mut App, change: fn(Rect) -> Rect| {
        app.window.does(|screen| {
            screen.shown_dock().expect("a dock").edit(|space| {
                let (id, was) = (space.floats[0].id, space.floats[0].bounds);
                space.set_float_bounds(id, change(was)).expect("there");
            });
        });
        app.frames(4);
    };
    let (_, placed, sized) = is(&mut app);
    assert!(!placed && !sized, "it opened there");
    app.quit();

    let mut app = App::start(computer.path(), Some(&song));
    let (whole, placed, sized) = is(&mut app);
    assert!(!placed && !sized, "nobody put it there");
    measured(&mut app, (900.0, 500.0));
    let (small, placed, sized) = is(&mut app);
    assert!(!placed && !sized, "the main window was made smaller, that's all");
    assert!(small.w < whole.w && small.h < whole.h, "{small:?} of {whole:?}");
    measured(&mut app, (1600.0, 978.0));
    let (again, placed, sized) = is(&mut app);
    same(again, whole);
    assert!(!placed && !sized, "and big again");
    to(&mut app, |was| Rect { x: was.x + 60.0, ..was });
    let (moved, placed, sized) = is(&mut app);
    assert!(placed && !sized, "moved, its size nobody's");
    same(
        moved,
        Rect {
            x: whole.x + 60.0,
            ..whole
        },
    );
    app.quit();

    let mut app = App::start(computer.path(), Some(&song));
    let (again, placed, sized) = is(&mut app);
    same(again, moved);
    assert!(placed && !sized, "and known the next time");
    to(&mut app, |was| Rect { w: 700.0, h: 480.0, ..was });
    let (sized, ..) = is(&mut app);
    assert_eq!((sized.w, sized.h), (700.0, 480.0));
    app.quit();
    assert_eq!(
        is(&mut App::start(computer.path(), Some(&song))),
        (sized, true, true),
        "a hand's size"
    );
}

/// A drum kit's window has one size, less high only where the window lets it
/// be no higher. It grows with the window by itself: the panels are still
/// as they were left. The effect after it has its own size, not the kit's.
#[test]
fn a_drum_kits_window_growing_with_the_window_leaves_the_panels_as_they_were() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    let adds = [("10", "layers"), ("11", "eq")].map(|(id, kind)| {
        let action = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: signal::Block::signal(id, kind),
            at: None,
        };
        let owner = effect_chains::Owner::Track(KICK);
        effect_chains::EffectsAction { owner, action }.into()
    });
    app.engine.project.execute_all(adds.to_vec()).expect("a kit and an EQ");
    app.arrives();
    let shows = |app: &mut App, block: u64| {
        app.window.does(|screen| {
            let dock = screen.shown_dock().expect("a dock");
            let panel = dock.space().of_kind("effect").next().expect("its window").id;
            dock.set_state(panel, block.to_string());
        });
        app.frames(4);
        app.window.does(|screen| {
            let bounds = screen.shown_dock().expect("a dock").space().floats[0].bounds;
            (bounds.w, bounds.h)
        })
    };
    app.window.does(|screen| {
        screen.toggle_panel("mixer").expect("the mixer opens");
        screen.open_effect(effect_chains::BlockId(10), crate::screen::OpenedFrom::Elsewhere);
    });
    app.high(600.0);
    let eq = shows(&mut app, 11);
    let kit = shows(&mut app, 10);
    assert_ne!(eq, kit);
    app.quit();

    let mut app = App::start(computer.path(), Some(&song));
    assert_eq!(app.mixer(), Some(600.0));
    for (size, high) in [((1280.0, 704.0), 544.0), ((1600.0, 978.0), 600.0)] {
        app.window.does(|screen| screen.measured(size));
        app.frames(4);
        assert_eq!(app.mixer(), Some(high), "in {size:?}");
    }
    assert_eq!(shows(&mut app, 10), kit);
    assert_eq!(shows(&mut app, 11), eq, "its own size");
}

#[test]
fn another_song_in_the_same_place_is_new() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    app.work();
    app.quit();
    std::fs::remove_dir_all(&song).expect("the song goes");

    let mut app = App::start(computer.path(), None);
    assert_eq!(app.new_song(), song, "another in its place");
    app.is_as_new();
    app.quit();
    App::start(computer.path(), Some(&song)).starts_as_new();
}

#[test]
fn a_file_that_does_not_read_is_no_view_and_is_written_again() {
    let computer = tempfile::tempdir().expect("a folder");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    app.work();
    app.quit();
    let file = std::fs::read_dir(views(computer.path()))
        .expect("views")
        .flatten()
        .next()
        .expect("one")
        .path();
    std::fs::write(&file, b"{\"format\":1,\"held\":[1").expect("damaged");

    let mut app = App::start(computer.path(), Some(&song));
    app.starts_as_new();
    app.work();
    app.quit();
    App::start(computer.path(), Some(&song)).is_as_left();
}

/// A computer that lets nothing be written there: Session works all the
/// same.
#[cfg(unix)]
#[test]
fn a_view_that_cannot_be_written_is_no_error() {
    let computer = tempfile::tempdir().expect("a folder");
    std::fs::write(computer.path().join("state"), b"a file where the folder would be").expect("in the way");
    let mut app = App::start(computer.path(), None);
    let song = app.new_song();
    app.work();
    app.quit();
    App::start(computer.path(), Some(&song)).starts_as_new();
}
