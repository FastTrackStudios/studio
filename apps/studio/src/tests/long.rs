//! What takes long to work out (a best comp, items listened to) holds
//! nothing up: the song is edited, undone, saved and shut meanwhile, and
//! none of it is lost.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{cell::RefCell, rc::Rc};

use actions::{Action, Refusal};
use comping::{BestCompChoice, CompAnalysisAnswer, CompId, CompingAction, Lane, LaneId, Stretch, Take};
use dioxus::prelude::ReadableExt as _;
use item::{ItemAction, ItemId};
use item_editing::{ArrangeRequest, On};
use jobs::Jobs as _;
use mixer::{MixerAction, StripId};
use project::{HistoryAction, Project as _, ProjectAction, ProjectState, lanes::LaneAction, lanes::Owner};
use project_file::ProjectFileAction;
use studio_engine::{Engine, Stop};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, engine};
use crate::screen::Screen;
use crate::studio::{Recording, Studio};

pub(super) const LONG: Duration = Duration::from_secs(60);
pub(super) const BASS: TrackId = TrackId(1);
/// What the bottom line calls it.
const LISTENING: &str = "Best comp, Bass";

/// The engine, but what takes long is done only when it's let go on: the
/// second take is the best everywhere, and items land a second later.
struct Slow {
    engine: Arc<Engine>,
    began: mpsc::Sender<()>,
    go: Mutex<mpsc::Receiver<()>>,
}

impl Slow {
    fn listen(&self, stop: &Stop) -> Result<(), Refusal> {
        let jobs = stop.among(&self.engine.jobs);
        let job = jobs.start(LISTENING.into(), 100, true);
        let _ = jobs.progress(job, 35, 100);
        // Begun once the one before it has stopped: it would take the go
        // meant for this one. The test may have stopped listening.
        let go = self.go.lock().expect("one at a time");
        let _ = self.began.send(());
        let begun = Instant::now();
        let heard = loop {
            if stop.unwanted() || jobs.is_cancelled(job) {
                break Err(Refusal::Edit(editing::RequestError::Cancelled));
            }
            let let_go = go.recv_timeout(Duration::from_millis(1));
            if let_go != Err(mpsc::RecvTimeoutError::Timeout) || begun.elapsed() > LONG {
                break Ok(());
            }
        };
        jobs.finish(job);
        heard
    }
}

impl Recording for Slow {
    fn serve(&self, request: actions::Request) -> Result<Option<serde_json::Value>, Refusal> {
        Recording::serve(&*self.engine, request)
    }
    fn analyse_comps(&self, _: ProjectState, _: &actions::CompAnalysisRequest, stop: &Stop) -> Result<serde_json::Value, Refusal> {
        self.listen(stop)?;
        let choice = |start: f64| BestCompChoice {
            stretch: Stretch { start, end: start + 4.0 },
            take: Take("Take 2".into()),
            score: 1.0,
        };
        let best = CompAnalysisAnswer::Best {
            phrases: 2,
            choices: vec![choice(0.0), choice(4.0)],
            reasons: Vec::new(),
        };
        Ok(serde_json::to_value(best).expect("an answer serializes"))
    }
    fn work_out(&self, song: ProjectState, _: &Action, stop: &Stop) -> Result<studio_engine::WorkedOut, Refusal> {
        self.listen(stop)?;
        let later = ArrangeRequest::NudgeItems {
            on: On::items(vec![ItemId(11)]),
            by: 1.0,
        };
        let outcome = item_editing::plan(&song, &later).map_err(Refusal::Arrange)?;
        Ok(studio_engine::WorkedOut {
            answer: serde_json::to_value(outcome.report).expect("a report serializes"),
            actions: outcome.items.into_iter().map(ProjectAction::Item).collect(),
        })
    }
    fn read_edit(&self, song: ProjectState, query: &Action) -> Result<serde_json::Value, Refusal> {
        Recording::read_edit(&*self.engine, song, query)
    }
    fn start(&self, _: recording::RecordMode, _: session::Author, _: bool) -> Result<f64, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn over(&self, _: session::Author) -> bool {
        false
    }
    fn finish(
        &self,
        _: (ProjectState, Option<u64>),
        _: session::Author,
        _: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn recording(&self) -> bool {
        false
    }
    fn input_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn input_devices(&self) -> Vec<(String, bool)> {
        Vec::new()
    }
    fn midi_ports(&self, _: bool) -> Option<mixer::ListedPorts> {
        None
    }
}

/// A song in a folder, open in a window: a bass with two takes, the first
/// playing.
pub(super) struct Song {
    pub(super) folder: PathBuf,
    pub(super) room: Room,
    pub(super) studio: Rc<RefCell<Studio>>,
    pub(super) window: Window,
    began: mpsc::Receiver<()>,
    go: mpsc::Sender<()>,
    _root: tempfile::TempDir,
}

impl Song {
    pub(super) fn open() -> Song {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("River");
        let engine = engine();
        engine.new_session(&folder).unwrap();
        let lanes = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(BASS),
                action,
            })
        };
        let lane = |n: u64| {
            lanes(CompingAction::AddLane {
                lane: Lane::new(LaneId(n), format!("Take {n}")),
                at: None,
            })
        };
        let item = |id: u64, lane: u64, at: f64| {
            let mut item = audio_item::AudioItem::new("a.wav").item(ItemId(id), BASS, at, 4.0);
            item.lane = Some(LaneId(lane));
            ProjectAction::from(ItemAction::AddItem { item })
        };
        engine
            .project
            .execute_all(vec![
                TrackAction::AddTrack {
                    track: Track::new(BASS, "Bass"),
                }
                .into(),
                lane(1),
                lane(2),
                item(11, 1, 0.0),
                item(12, 1, 4.0),
                item(21, 2, 0.0),
                item(22, 2, 4.0),
                lanes(CompingAction::CreateComp {
                    id: CompId(1),
                    name: "C1".into(),
                }),
                lanes(CompingAction::CompWholeLane {
                    comp: CompId(1),
                    lane: LaneId(1),
                    start: 0.0,
                    end: 8.0,
                }),
            ])
            .unwrap();
        engine.save().unwrap();
        let mut room = Room::new(engine.clone(), 0);
        let studio = room.join(1, "Someone");
        room.follows(&studio);
        let ((began, begins), (go, goes)) = (mpsc::channel(), mpsc::channel());
        studio.borrow_mut().set_recorder(Arc::new(Slow {
            engine,
            began,
            go: Mutex::new(goes),
        }));
        room.pump();
        let window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
        Song {
            folder,
            room,
            studio,
            window,
            began: begins,
            go,
            _root: root,
        }
    }

    pub(super) fn does(&mut self, action: impl Into<Action>) -> Result<(), String> {
        let action = action.into();
        let done = self.window.does(|screen| screen.run_request(action));
        self.frame();
        done.map(drop).map_err(|why| why.to_string())
    }

    /// As [`does`](Self::does), once the step before it is made: seen in the
    /// song, it may not be answered yet.
    fn does_next(&mut self, action: impl Into<Action>) {
        let action = action.into();
        self.until("nothing holds it up", |song| song.does(action.clone()).is_ok());
    }

    fn best_comp(&mut self) {
        self.window
            .does(|screen| screen.run(timeline_view_model::editing_ui::best_comp(BASS, comping::Listening::default())));
        self.begun();
    }

    pub(super) fn begun(&self) {
        self.began.recv_timeout(LONG).expect("the engine is asked");
    }

    pub(super) fn go_on(&self) {
        self.go.send(()).expect("the engine is there");
    }

    pub(super) fn frame(&mut self) {
        self.window.tick();
        self.room.pump();
        self.window.settle();
    }

    pub(super) fn until(&mut self, what: &str, mut there: impl FnMut(&mut Song) -> bool) {
        let begun = Instant::now();
        while !there(self) {
            assert!(begun.elapsed() < LONG, "never {what}: {:?}", self.refused());
            self.frame();
            std::thread::park_timeout(Duration::from_millis(1));
        }
    }

    /// The bottom line as it is now: it looks a few times a second.
    fn bottom_line(&mut self) {
        self.window.does(|screen| screen.status.sample(screen, false));
        self.frame();
    }

    fn refused(&mut self) -> Option<String> {
        self.window.does(|screen| screen.refused.peek().clone())
    }

    fn working(&mut self) -> usize {
        self.window.does(|screen| screen.still_working().0)
    }

    pub(super) fn song(&self) -> ProjectState {
        self.studio.borrow().state()
    }

    /// Saved from the window: the song's file says `what` of itself.
    fn save(&mut self) {
        self.does_next(ProjectFileAction::SaveSession { to: None });
        self.until("saved", |song| {
            song.window
                .does(|screen| !*screen.status.saving.peek() && screen.status.save_error.peek().is_none())
        });
    }

    /// The song as its file alone has it, opened somewhere else.
    pub(super) fn in_its_file(&self) -> ProjectState {
        let elsewhere = tempfile::tempdir().unwrap();
        let file = std::fs::read_dir(&self.folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|kind| kind == "session"))
            .expect("the song's file");
        std::fs::copy(&file, elsewhere.path().join("River.session")).unwrap();
        opened(elsewhere.path())
    }

    /// The window shut, whatever is being worked out, and the song opened
    /// again.
    fn opened_again(self) -> ProjectState {
        let Song {
            folder,
            room,
            studio,
            window,
            go,
            _root,
            ..
        } = self;
        drop((window, studio));
        // A thread still at it goes on to its end.
        let _ = go.send(());
        room.engine.finish();
        drop(room);
        opened(&folder)
    }
}

pub(super) fn opened(folder: &Path) -> ProjectState {
    let engine = engine();
    engine.open(folder).expect("it opens");
    let state = engine.project.state();
    engine.finish();
    state
}

pub(super) fn volume(gain: f64) -> MixerAction {
    MixerAction::SetVolume {
        id: StripId::Track(BASS),
        gain,
    }
}

pub(super) fn gain(song: &ProjectState) -> f64 {
    song.mixer.strip(BASS).gain
}

/// The comps there are, and which places the one that plays takes from the
/// second take.
fn comps(song: &ProjectState) -> (usize, Vec<(f64, f64)>) {
    let comping = song.comping(Owner::Track(BASS));
    let playing = comping.active_comp().expect("a comp plays");
    let second = playing.areas.iter().filter(|area| area.lane == LaneId(2));
    (
        comping.comps().len(),
        second.map(|area| (area.start.round(), area.end.round())).collect(),
    )
}

#[test]
fn a_song_is_edited_undone_saved_and_shut_while_its_best_comp_is_worked_out() {
    let mut song = Song::open();
    song.best_comp();

    // An edit made since is undone and done again, and the comp goes on.
    song.does(volume(0.5)).expect("a fader moves");
    song.does_next(HistoryAction::Undo);
    song.until("undone, the comp still at it", |song| {
        (gain(&song.song()), song.working()) == (1.0, 1)
    });
    song.does_next(HistoryAction::Redo);
    song.until("done again", |song| gain(&song.song()) == 0.5);
    song.save();
    let saved = song.in_its_file();
    assert_eq!((gain(&saved), comps(&saved)), (0.5, (1, vec![])), "the song as it is");

    // It lands as one step.
    song.go_on();
    song.until("the comp", |song| comps(&song.song()).0 == 2);
    assert_eq!(comps(&song.song()).1, [(0.0, 4.0), (4.0, 8.0)]);
    assert_eq!((song.working(), song.refused()), (0, None));
    let last = song.studio.borrow().steps().last().map(|step| step.words.clone());
    assert_eq!(last.as_deref(), Some("Best comp, Bass"));
    song.does_next(HistoryAction::Undo);
    song.until("without it", |song| comps(&song.song()) == (1, vec![]));
    assert_eq!(gain(&song.song()), 0.5);
    song.does_next(HistoryAction::Redo);
    song.until("with it", |song| comps(&song.song()).0 == 2);

    // Shut while another one is worked out: all but that is there.
    song.best_comp();
    song.does(volume(0.25)).unwrap();
    let was = song.song();
    let again = song.opened_again();
    assert_eq!((gain(&again), comps(&again)), (0.25, comps(&was)));
    assert_eq!(again.items, was.items);
}

#[test]
fn an_undo_with_nothing_done_since_stops_it_and_the_next_one_begins_at_once() {
    let mut song = Song::open();
    song.does(volume(0.5)).unwrap();
    song.best_comp();
    song.does(HistoryAction::Undo).unwrap();
    assert_eq!((song.working(), song.refused()), (0, None));
    assert_eq!(gain(&song.song()), 0.5, "the step before it stays");

    // Asked for again while the first is still at it.
    song.best_comp();
    song.go_on();
    song.until("the comp", |song| comps(&song.song()).0 == 2);
    for _ in 0..50 {
        song.frame();
    }
    assert_eq!((comps(&song.song()).0, song.working()), (2, 0), "one of them, not both");
}

/// The bottom line says what's worked out and how far it is, with a × beside
/// it; that and Escape stop it, and nothing is said to have gone wrong.
#[test]
fn it_is_shown_and_stopped_from_the_bottom_line_or_with_escape() {
    let mut song = Song::open();
    for escape in [false, true] {
        song.best_comp();
        song.bottom_line();
        let html = song.window.html();
        assert!(html.contains("Best comp, Bass  35%"), "{html}");
        assert!(html.contains("stop-job"), "{html}");
        if escape {
            let key = crate::keys::chord("Escape", false, false, false, false).expect("a key");
            assert!(song.window.does(|screen| screen.key(key, false, false)), "it stops that");
        } else {
            let id = song.room.engine.jobs.list()[0].id;
            song.does(jobs::JobsAction::CancelJob { id }).unwrap();
        }
        song.until("over", |song| song.room.engine.jobs.list().is_empty() && song.working() == 0);
        song.bottom_line();
        assert!(!song.window.html().contains("stop-job"));
        assert_eq!((comps(&song.song()), song.refused()), ((1, vec![]), None));
    }
}

/// Escape stops what the line shows, and only one of these: an export, or a
/// comp behind it, goes on.
#[test]
fn escape_stops_what_the_line_shows_and_never_an_export() {
    let mut song = Song::open();
    let escape = |song: &mut Song| {
        let key = crate::keys::chord("Escape", false, false, false, false).expect("a key");
        song.window.does(|screen| screen.key(key, false, false));
        song.frame();
    };
    song.best_comp();
    let export = song.room.engine.jobs.start("Exporting River".into(), 100, true);
    song.bottom_line();
    assert!(song.window.html().contains("Exporting River"));
    escape(&mut song);
    assert!(song.room.engine.jobs.list().iter().all(|job| !job.cancelled), "neither");

    song.room.engine.jobs.finish(export);
    song.bottom_line();
    escape(&mut song);
    song.until("over", |song| song.room.engine.jobs.list().is_empty());
    assert_eq!((comps(&song.song()), song.refused()), ((1, vec![]), None));
}

/// Items that are listened to are cut by the engine's thread, not by the
/// window's: it's stopped, or lands, all the same.
#[test]
fn items_listened_to_hold_nothing_up_either() {
    let mut song = Song::open();
    let at = |song: &Song| song.song().items.get(ItemId(11)).unwrap().position;
    let louder = || ArrangeRequest::NormalizeItems {
        on: On::items(vec![ItemId(11)]),
        db: -3.0,
        by: Default::default(),
        together: false,
    };
    song.does(louder()).unwrap();
    song.begun();
    song.does(HistoryAction::Undo).unwrap();
    song.go_on();
    for _ in 0..50 {
        song.frame();
        std::thread::park_timeout(Duration::from_millis(1));
    }
    assert_eq!((at(&song), song.working(), song.refused()), (0.0, 0, None), "stopped");

    song.does(louder()).unwrap();
    song.begun();
    song.does(volume(0.5)).unwrap();
    song.save();
    assert_eq!(gain(&song.in_its_file()), 0.5);
    song.go_on();
    song.until("the items", |song| song.working() == 0);
    assert_eq!((at(&song), song.refused()), (1.0, None));
}

/// Done in under a second, it's in the save its Ctrl+S asked for.
#[test]
fn a_save_right_after_one_that_is_nearly_done_has_it_in_it() {
    let mut song = Song::open();
    song.best_comp();
    song.window
        .does(|screen| screen.run_action(ProjectFileAction::SaveSession { to: None }.into()));
    song.go_on();
    let begun = Instant::now();
    while comps(&song.song()).0 != 2 {
        assert!(begun.elapsed() < LONG, "never the comp: {:?}", song.refused());
        // However busy this computer is, no time passes for the window.
        song.window.does(Screen::tick);
        song.room.pump();
        std::thread::park_timeout(Duration::from_millis(1));
    }
    song.until("saved with it", |song| comps(&song.in_its_file()).0 == 2);
}

/// A take changed meanwhile keeps its place in the comp; the rest lands.
#[test]
fn a_best_comp_lands_where_the_takes_are_still_as_they_were() {
    let moved = |id: u64, position: f64| ItemAction::MoveItem {
        id: ItemId(id),
        track: BASS,
        position,
    };
    let mut song = Song::open();
    song.best_comp();
    song.does(moved(22, 4.5)).unwrap();
    song.go_on();
    song.until("the comp", |song| comps(&song.song()).0 == 2);
    assert_eq!(comps(&song.song()).1, [(0.0, 4.0)]);
    let why = song.window.does(|screen| screen.told.peek().clone()).unwrap_or_default();
    assert_eq!(song.refused(), None, "it landed");
    assert!(why.starts_with("1 of 2 places keep the take they had"), "{why}");

    song.best_comp();
    song.does(moved(21, 0.5)).unwrap();
    song.go_on();
    song.until("an answer", |song| song.working() == 0);
    assert_eq!(comps(&song.song()).0, 2, "none fits: none is made");
    let why = song.refused().unwrap_or_default();
    assert!(why.starts_with("The best comp isn't made"), "{why}");
}
