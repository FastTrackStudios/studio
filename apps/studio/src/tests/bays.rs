//! The Project Media Bay, the FX Bay and the Track Manager in a window:
//! each opened by its command (the View menu's, `session do`'s), floating
//! over the window, closed by it again; and a gesture in one runs as the
//! window's person. And the edits an engine works out for the window while
//! it goes on: a hand's, an agent's, the Clean Up window's.

use super::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::{cell::RefCell, rc::Rc};

use actions::{Action, Refusal};
use clip_grid::ClipLaunchAction;
use common::{Room, Window, engine, run};
use dioxus::prelude::*;
use dock_model::dockspace::AreaRef;
use item::{ItemAction, ItemId};
use item_editing::{ArrangeRequest, On};
use track::TrackId;

use crate::studio::Studio;

fn person() -> (Room, Rc<RefCell<Studio>>) {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    (room, studio)
}

/// Where `kind`'s panel is in the window's dock: none when it isn't open.
fn area_of(window: &mut Window, kind: &str) -> Option<AreaRef> {
    window.does(|screen| {
        let space = screen.dock()?.space();
        let panel = space.of_kind(kind).next()?.id;
        space.locate(panel).map(|(area, _)| area)
    })
}

#[test]
fn each_opens_floating_from_its_command_and_closes_by_it() {
    let (_room, studio) = person();
    let mut window = Window::open_on(studio, None, "Session");
    for (command, kind, drawn) in [
        ("command.toggle_media_bay", "media bay", "data-media-bay"),
        ("command.toggle_fx_bay", "fx bay", "data-fx-bay"),
        ("command.toggle_track_manager", "track manager", "data-track-manager"),
        ("command.toggle_mark_manager", "mark manager", "data-mark-manager"),
        ("command.toggle_track_organizer", "track organizer", "data-track-organizer"),
        ("command.toggle_big_clock", "big clock", "data-big-clock"),
        ("command.toggle_performance", "performance", "data-performance"),
        ("command.toggle_performer", "performer", "data-performer"),
        ("command.toggle_show", "show", "data-show-page"),
        ("command.toggle_takes_panel", "takes", "data-takes"),
        ("command.toggle_collect", "collect", "data-packaging"),
        ("command.toggle_players", "players", "data-players"),
        ("command.toggle_keyboard", "keyboard", "data-keyboard"),
        ("command.toggle_show_buttons", "show buttons", "data-show-buttons"),
        ("command.toggle_envelope_manager", "envelope manager", "data-envelope-manager"),
        ("command.toggle_clean_up", "clean up", "data-clean-up"),
        ("command.toggle_no_hit_markers", "no hit markers", "data-no-hit"),
        ("command.toggle_routing_matrix", "routing matrix", "data-routing-matrix"),
        ("command.toggle_mix_check", "mix check", "data-mix-check"),
        ("command.toggle_action_list", "action list", "data-action-list"),
    ] {
        assert_eq!(area_of(&mut window, kind), None, "{kind} isn't open at first");
        window.does(|screen| screen.run_named(command));
        window.settle();
        assert!(
            matches!(area_of(&mut window, kind), Some(AreaRef::Float(_))),
            "{command} opens {kind} floating"
        );
        assert!(window.html().contains(drawn), "{kind} is drawn");
        window.does(|screen| screen.run_named(command));
        window.settle();
        assert_eq!(area_of(&mut window, kind), None, "{command} again closes it");
    }
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None);
}

/// Beside the arrangement, and the arrangement stays: its presses are the
/// window's person's, all of a scene one step.
#[test]
fn the_clips_open_beside_the_arrangement_and_a_scene_from_here_is_one_step() {
    let (_room, studio) = person();
    let track = track::Track::new(TrackId(1), "Drums");
    run(&studio, track::TrackAction::AddTrack { track }).expect("a track");
    let item = item::Item::new(ItemId(1), TrackId(1), "midi", 0.0, 4.0);
    run(&studio, ItemAction::AddItem { item }).expect("an item");
    let mut window = Window::open_on(studio.clone(), None, "Session");
    window.does(|screen| screen.run_named("command.toggle_clips"));
    window.settle();
    assert_eq!(
        area_of(&mut window, "clips"),
        Some(AreaRef::Edge(dock_model::dockspace::Side::Right)),
        "at the right"
    );
    let html = window.html();
    assert!(html.contains("data-clips") && html.contains("data-lanes"), "both are drawn");
    window.does(|screen| crate::clips::grant(screen, clip_grid_view::Wish::SceneFromHere));
    window.settle();
    let grid = studio.borrow().project().clip_grid.clone();
    assert_eq!((grid.scenes().len(), grid.clips().count()), (1, 1));
    window.does(|screen| screen.run_named("command.undo"));
    window.settle();
    assert!(studio.borrow().project().clip_grid.is_empty(), "one step");
    window.does(|screen| screen.run_named("command.toggle_clips"));
    window.settle();
    assert!(!window.html().contains("data-clips"), "the command again closes it");
}

/// Clean Up put away while the Track Manager was open, the Track Manager
/// closed by its own button since, Clean Up opened again: it came alone.
#[test]
fn a_panel_closed_meanwhile_stays_closed_when_another_is_shown_again() {
    let (_room, studio) = person();
    let mut window = Window::open_on(studio, None, "Session");
    for command in ["command.toggle_track_manager", "command.toggle_clean_up", "command.toggle_clean_up"] {
        window.does(|screen| screen.run_named(command));
        window.settle();
    }
    window.does(|screen| {
        let dock = screen.dock().expect("the dock is built");
        let list = dock.space().of_kind("track manager").next().expect("it's open").id;
        dock.edit(|space| space.close(list)).expect("closed");
    });
    window.settle();

    window.does(|screen| screen.run_named("command.toggle_clean_up"));
    window.settle();

    assert!(matches!(area_of(&mut window, "clean up"), Some(AreaRef::Float(_))));
    assert_eq!(area_of(&mut window, "track manager"), None);
}

#[test]
fn the_track_managers_switch_mutes_the_track_as_the_windows_person() {
    let (_room, studio) = person();
    run(
        &studio,
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(1), "Vox"),
        },
    )
    .expect("a track");
    let mut window = Window::open_on(studio.clone(), None, "Session");
    window.does(|screen| screen.run_named("command.toggle_track_manager"));
    window.settle();
    assert!(window.html().contains("data-track-row=\"1\""), "the track's row");
    let sent = window.does(|screen| {
        let rows = track_manager::rows(&screen.project.peek(), &[]);
        track_manager::switch(&rows, track_manager::Switch::Mute, track::TrackId(1))
    });
    window.does(|screen| screen.run_actions(sent));
    window.settle();
    assert!(
        studio.borrow().project().mixer.strip(track::TrackId(1)).muted,
        "muted, in the session"
    );
}

/// The Action List's own level: what a person binds to keys. Reads and
/// actions that need more than a name are for scripts and agents.
#[test]
fn the_action_list_lists_what_a_person_binds_and_keeps_the_rest_for_scripts() {
    let bindable = |name: &str| {
        crate::action_list::catalog()
            .into_iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.bindable)
    };
    assert_eq!(bindable("command.undo"), Some(true));
    assert_eq!(
        bindable("command.recall_screenset"),
        Some(true),
        "a command's arguments come from its binding"
    );
    assert_eq!(bindable("transport.play"), Some(true), "a name is all it needs");
    assert_eq!(bindable("dock.set_split_share"), Some(false), "needs a divider and a share");
    assert_eq!(bindable("key_bindings.list"), Some(false), "a read");
    let listed = crate::action_list::catalog().into_iter().filter(|entry| entry.bindable).count();
    assert!(
        listed > 100 && listed < actions::CATALOG.len() / 2,
        "{listed} of {}",
        actions::CATALOG.len()
    );
}

/// Save from the window (its key, the File menu) is the engine's to do:
/// the window's own copy doesn't save, so it hands it on, as a request
/// from outside goes. Here the engine has no session open to save, and
/// says so in its own words, not the window's "not served".
#[test]
fn save_from_the_window_is_done_by_the_engine() {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    window.does(|screen| screen.run_named("project_file.save_session"));
    window.settle();
    let said = window.does(|screen| screen.refused.peek().clone()).unwrap_or_default();
    assert!(!said.contains("not served"), "reached the engine: {said}");
}

/// An engine that says when it's asked for an edit and works it out once
/// it's let go on; what an edit would do, it says at once and counts.
struct Slow {
    began: mpsc::Sender<()>,
    go: Mutex<mpsc::Receiver<()>>,
    previews: Arc<AtomicUsize>,
    launched: Mutex<Vec<Vec<ClipLaunchAction>>>,
}

/// The test's side of a [`Slow`] engine.
struct Hold {
    began: mpsc::Receiver<()>,
    go: mpsc::Sender<()>,
    previews: Arc<AtomicUsize>,
}

const LONG: std::time::Duration = std::time::Duration::from_secs(20);

fn slow() -> (Arc<Slow>, Hold) {
    let ((began, begins), (go, goes)) = (mpsc::channel(), mpsc::channel());
    let previews = Arc::new(AtomicUsize::new(0));
    let engine = Slow {
        began,
        go: Mutex::new(goes),
        previews: previews.clone(),
        launched: Mutex::default(),
    };
    let hold = Hold {
        began: begins,
        go,
        previews,
    };
    (Arc::new(engine), hold)
}

impl Hold {
    /// The engine has heard the song and is working.
    fn begun(&self) {
        self.began.recv_timeout(LONG).expect("the engine is asked");
    }

    fn go_on(&self) {
        self.go.send(()).expect("the engine is there");
    }

    fn previews(&self) -> usize {
        self.previews.load(Ordering::SeqCst)
    }
}

impl crate::studio::Recording for Slow {
    fn work_out(
        &self,
        project: project::ProjectState,
        edit: &Action,
        _: &studio_engine::Stop,
    ) -> Result<studio_engine::WorkedOut, Refusal> {
        let Action::Arrange(request) = edit else {
            unreachable!("only items are edited here")
        };
        // The test may have stopped listening.
        let _ = self.began.send(());
        self.go.lock().expect("one edit at a time").recv_timeout(LONG).expect("let go on");
        let outcome = item_editing::plan(&project, request).map_err(Refusal::Arrange)?;
        Ok(studio_engine::WorkedOut {
            answer: serde_json::to_value(outcome.report).expect("a report serializes"),
            actions: outcome.items.into_iter().map(project::ProjectAction::Item).collect(),
        })
    }
    fn read_edit(&self, _: project::ProjectState, _: &Action) -> Result<serde_json::Value, Refusal> {
        self.previews.fetch_add(1, Ordering::SeqCst);
        Ok(serde_json::to_value(item_editing::Report::default()).expect("a report serializes"))
    }
    fn start(&self, _: recording::RecordMode, _: session::Author, _: bool) -> Result<f64, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn over(&self, _: session::Author) -> bool {
        false
    }
    fn finish(
        &self,
        _: (project::ProjectState, Option<u64>),
        _: session::Author,
        _: &mut dyn FnMut(Vec<project::ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn recording(&self) -> bool {
        false
    }
    fn serve(&self, request: actions::Request) -> Result<Option<serde_json::Value>, Refusal> {
        if matches!(
            request.action,
            Action::ProjectFile(project_file::ProjectFileAction::SaveSession { .. })
        ) {
            self.began.send(()).unwrap();
            self.go.lock().unwrap().recv_timeout(LONG).unwrap();
            return Ok(Some(serde_json::json!({"done":"saved"})));
        }
        Ok(None)
    }
    fn launch_clips(&self, actions: &[ClipLaunchAction], _: session::Author) -> Result<(), Refusal> {
        self.launched.lock().unwrap().push(actions.to_vec());
        Ok(())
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

const TRACK: TrackId = TrackId(1);
const TAKE: ItemId = ItemId(1);

/// A track with a take of eight seconds at `at`, in the song open now.
fn record(studio: &Rc<RefCell<Studio>>, at: f64) {
    let track = track::Track::new(TRACK, "Vox");
    run(studio, track::TrackAction::AddTrack { track }).expect("a track");
    let item = audio_item::AudioItem::new("a.wav").item(TAKE, TRACK, at, 8.0);
    run(studio, ItemAction::AddItem { item }).expect("a take");
}

fn move_to(studio: &Rc<RefCell<Studio>>, position: f64) {
    let moved = ItemAction::MoveItem {
        id: TAKE,
        track: TRACK,
        position,
    };
    run(studio, moved).expect("it moves");
}

fn position(studio: &Rc<RefCell<Studio>>) -> f64 {
    studio.borrow().state().items.get(TAKE).expect("the take").position
}

fn nudge(by: f64) -> Action {
    let on = On::items(vec![TAKE]);
    ArrangeRequest::NudgeItems { on, by }.into()
}

/// Another song opened in the window: an empty copy, as the hub gives it.
fn open_another(room: &Room, studio: &Rc<RefCell<Studio>>) {
    let peer = common::author(1).peer();
    let copy = studio_assembly::copy(peer);
    let network = carrier_fake::FakeNetwork::new();
    let parts = crate::studio::Parts {
        project: copy.project,
        shared: copy.shared,
        carrier: Arc::new(network.join(carrier::PeerId(peer))),
        invite: carrier::Invite("another song".into()),
        transport: room.engine.transport.clone(),
    };
    studio.borrow_mut().follow_session(parts, 0.0);
}

/// Frames until `done`, the engine's thread given its turns between them.
fn until(window: &mut Window, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
    for _ in 0..20_000 {
        window.tick();
        window.settle();
        if done(window) {
            return;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    }
    panic!("never: {what}");
}

fn working(window: &mut Window) -> usize {
    window.does(|screen| screen.still_working().0)
}

#[test]
fn an_edit_asked_after_another_song_is_opened_is_that_songs() {
    let (room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 1.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    window.does(|screen| screen.run_action(nudge(10.0)));
    hold.begun();

    open_another(&room, &studio);
    record(&studio, 2.0);
    assert_eq!(working(&mut window), 0, "the last song's edit is waited for no more");
    window.does(|screen| screen.run_action(nudge(1.0)));
    hold.go_on();
    hold.go_on();
    until(&mut window, "the new song's edit", |window| working(window) == 0);
    assert_eq!(position(&studio), 3.0, "moved by its own edit alone");
    assert_eq!(
        window.does(|screen| screen.refused.peek().clone()),
        None,
        "nothing said of the song that's shut"
    );
}

#[test]
fn an_edit_is_worked_out_again_when_its_items_moved_meanwhile() {
    let (_room, studio) = person();
    record(&studio, 1.0);
    let (engine, hold) = slow();
    let apart = studio.borrow().apart_on(engine);
    let edit = std::thread::spawn(move || apart.run(nudge(0.5)).answer);
    hold.begun();
    move_to(&studio, 4.0);
    hold.go_on();
    hold.begun();
    hold.go_on();
    edit.join().expect("it ends").expect("it's done");
    assert_eq!(position(&studio), 4.5, "from where the hand left it");
}

#[test]
fn an_edit_of_a_song_that_keeps_changing_is_refused_and_undoes_no_hand() {
    let (_room, studio) = person();
    record(&studio, 1.0);
    let (engine, hold) = slow();
    let apart = studio.borrow().apart_on(engine);
    let edit = std::thread::spawn(move || apart.run(nudge(0.5)));
    for at in [2.0, 3.0, 4.0] {
        hold.begun();
        move_to(&studio, at);
        hold.go_on();
    }
    let ran = edit.join().expect("it ends");
    let why = ran.answer.expect_err("three times is enough").to_string();
    assert!(why.starts_with("the song kept changing"), "{why}");
    assert!(ran.stepped_from.is_none());
    assert_eq!(position(&studio), 4.0, "where the hand left it");
}

#[test]
fn undo_waits_for_an_edit_run_by_name_and_then_takes_it_back() {
    let (_room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 1.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    let undo = |window: &mut Window| window.does(|screen| screen.run_request(project::HistoryAction::Undo.into()));
    window.does(|screen| screen.run_request(nudge(0.5))).expect("asked of the engine");
    hold.begun();
    let why = undo(&mut window).expect_err("not while it's worked out").to_string();
    assert!(why.contains("still being worked out"), "{why}");
    hold.go_on();
    until(&mut window, "the edit", |window| working(window) == 0);
    assert_eq!(position(&studio), 1.5);
    undo(&mut window).expect("undone now");
    // The edit taken back, on the window's worker, not the take.
    until(&mut window, "the undo", |_| position(&studio) == 1.0);
}

#[test]
fn a_shut_folders_clips_are_launched_as_one() {
    let (_room, studio) = person();
    let (engine, _hold) = slow();
    studio.borrow_mut().set_recorder(engine.clone());
    let mut window = Window::open_on(studio, None, "Session");
    let launches = [1, 2, 3].map(|track| ClipLaunchAction::LaunchClip {
        track: TrackId(track),
        scene: clip_grid::SceneId(1),
    });
    window.does(|screen| screen.run_actions(launches.into_iter().map(Action::from).collect()));
    assert_eq!(*engine.launched.lock().unwrap(), [launches.to_vec()]);
    assert_eq!(working(&mut window), 0, "none is left for the next frame");
}

/// A line further back in the list of steps is several undos: each waits
/// for the one before it, which the window's worker is still taking back.
#[test]
fn going_several_steps_back_takes_back_every_one_and_forward_brings_them_again() {
    let (_room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 1.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    for _ in 0..3 {
        window.does(|screen| screen.run_request(nudge(0.5))).expect("asked of the engine");
        hold.begun();
        hold.go_on();
        until(&mut window, "the edit", |window| working(window) == 0);
    }
    assert_eq!(position(&studio), 2.5);
    window.does(|screen| crate::steps::go(screen, -3));
    until(&mut window, "all three back", |_| position(&studio) == 1.0);
    window.does(|screen| crate::steps::go(screen, 2));
    until(&mut window, "two of them again", |_| position(&studio) == 2.0);
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None);
}

#[test]
fn undo_waits_for_an_agents_edit_until_it_lets_go() {
    let (_room, studio) = person();
    let mut window = Window::open_on(studio, None, "Session");
    let at_work = window.does(crate::screen::Screen::agent_at_work);
    assert_eq!(working(&mut window), 1);
    drop(at_work);
    assert_eq!(working(&mut window), 0);
}

#[test]
fn the_pieces_an_edit_makes_are_selected_with_what_it_cut() {
    let (_room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 0.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    select(&mut window);
    let on = On::items(vec![TAKE]);
    let split = ArrangeRequest::SplitItems { on, at: vec![2.0, 4.0] };
    window.does(|screen| screen.run_action(split.into()));
    hold.go_on();
    until(&mut window, "the split", |window| working(window) == 0);
    let mut selected = studio.borrow().timeline().presence.items.clone();
    selected.sort_unstable();
    let pieces: Vec<ItemId> = studio.borrow().state().items.all().iter().map(|item| item.id).collect();
    assert_eq!((pieces.len(), selected), (3, pieces));
}

#[test]
fn a_selection_made_while_an_edit_was_worked_out_is_left_alone() {
    use crate::screen::with_made;
    use timeline::Pick;
    let [cut, gone, made, other] = [1, 2, 3, 4].map(ItemId);
    let there = |id| id != gone;
    let named = [cut, gone];
    assert_eq!(with_made(&named, vec![made], &[cut, other], there), Some((vec![made], Pick::Add)));
    assert_eq!(with_made(&named, vec![made], &[], there), Some((vec![cut, made], Pick::Only)));
    assert_eq!(with_made(&named, vec![made], &[other], there), None, "a hand has moved on");
    assert_eq!(with_made(&named, Vec::new(), &[cut], there), None, "nothing made");
}

fn select(window: &mut Window) {
    let select = timeline::TimelineAction::SelectItems {
        items: vec![TAKE],
        how: timeline::Pick::Only,
    };
    window.does(|screen| screen.run_action(select.into()));
    window.settle();
}

#[test]
fn clean_up_listens_again_once_a_drag_is_over_and_keeps_its_settings() {
    let (_room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 1.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    select(&mut window);
    let toggle = |window: &mut Window| {
        window.does(|screen| screen.run_named("command.toggle_clean_up"));
        window.settle();
    };
    toggle(&mut window);
    until(&mut window, "the first look", |window| {
        window.does(|screen| screen.clean_up_said.peek().report.is_some())
    });
    assert_eq!(hold.previews(), 1);

    for n in 1..=8 {
        move_to(&studio, 1.0 + f64::from(n));
        window.tick();
        window.settle();
    }
    assert_eq!(hold.previews(), 1, "not while it moves");
    until(&mut window, "a look at where it went", |_| hold.previews() == 2);
    for _ in 0..60 {
        window.tick();
        window.settle();
    }
    assert_eq!(hold.previews(), 2, "and once");

    window.does(|screen| {
        let mut page = screen.clean_up.page;
        page.set(clean_up_view::Page::Tighten);
    });
    window.settle();
    assert!(window.html().contains("Furthest"), "the page of timing");
    toggle(&mut window);
    assert!(!window.html().contains("data-clean-up"), "shut");
    toggle(&mut window);
    assert!(window.html().contains("Furthest"), "opened again as it was left");
}

/// Tracks are numbered from 1 in every imported song.
#[test]
fn a_mic_edited_alone_and_a_groove_are_the_last_songs_only() {
    let (room, studio) = person();
    record(&studio, 1.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    window.does(|screen| {
        let mut shown = screen.audio_shown;
        let mut shown = shown.write();
        shown.alone.insert(TRACK);
        (shown.folder, shown.quantise.groove, shown.quantise.grid) = (Some(TRACK), Some(TRACK), Some(8));
    });
    window.tick();
    window.settle();
    open_another(&room, &studio);
    record(&studio, 2.0);
    window.tick();
    window.settle();
    let shown = window.does(|screen| screen.audio_shown.peek().clone());
    assert!(shown.alone.is_empty() && shown.folder.is_none() && shown.quantise.groove.is_none());
    assert_eq!(shown.quantise.grid, Some(8), "what isn't about a track stays");
}

/// It went on measuring the song that's shut, or showing its loudness.
#[test]
fn the_loudness_window_shuts_with_the_song_it_measures() {
    let (room, studio) = person();
    let mut window = Window::open_on(studio.clone(), None, "Session");
    let shown = |window: &mut Window| {
        window.tick();
        window.settle();
        window.does(|screen| *screen.master_history.peek())
    };
    window.does(|screen| screen.run_command(key_bindings::Command::MasterHistory));
    assert!(shown(&mut window), "open while the song is");
    open_another(&room, &studio);
    assert!(!shown(&mut window));
}

#[test]
fn a_socket_save_can_wait_for_disk_without_holding_the_window() {
    let (_room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    let mut window = Window::open_on(studio, None, "Session");
    let (reply, done) = mpsc::channel();
    window
        .does(move |screen| {
            screen.socket_save(
                project_file::ProjectFileAction::SaveSession { to: Some("Copy".into()) }.into(),
                reply,
            )
        })
        .unwrap();
    hold.begun();
    window.tick();
    assert!(window.does(|screen| *screen.status.saving.peek()));
    assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
    hold.go_on();
    assert_eq!(done.recv_timeout(LONG).unwrap().unwrap(), Some(serde_json::json!({"done":"saved"})));
    until(&mut window, "save complete", |w| !w.does(|screen| *screen.status.saving.peek()));
}

#[test]
fn a_socket_undo_of_a_thousand_items_leaves_the_window_then_publishes_one_step() {
    let (_room, studio) = person();
    let (engine, _hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 1.);
    let original = studio.borrow().state();
    let actions = (2..=1001)
        .map(|n| {
            let item = audio_item::AudioItem::new("a.wav").item(ItemId(n), TRACK, n as f64, 1.);
            ItemAction::AddItem { item }.into()
        })
        .collect();
    studio.borrow_mut().execute_all(common::author(1), actions, 0.).unwrap();
    let mut window = Window::open_on(studio.clone(), None, "Session");
    let undo = Action::from(project::HistoryAction::Undo);
    let token = window.does(crate::screen::Screen::agent_at_work);
    assert!(window.does(|screen| screen.socket_history(&undo)).is_none());
    drop(token);
    let apart = window.does(|screen| screen.socket_history(&undo)).unwrap();
    assert_eq!(studio.borrow().state().items.all().len(), 1001);
    let ran = apart.run(undo);
    ran.answer.unwrap();
    studio
        .borrow_mut()
        .stepped_apart(ran.song, ran.stepped_from.unwrap(), ran.way, None);
    assert_eq!(studio.borrow().state(), original);
}

#[test]
fn an_in_place_save_does_not_refuse_undo_while_the_drive_is_busy() {
    let (_room, studio) = person();
    let (engine, hold) = slow();
    studio.borrow_mut().set_recorder(engine);
    record(&studio, 1.0);
    let before = studio.borrow().state();
    move_to(&studio, 3.0);
    let mut window = Window::open_on(studio.clone(), None, "Session");
    let (reply, done) = mpsc::channel();
    window
        .does(move |screen| screen.socket_save(project_file::ProjectFileAction::SaveSession { to: None }.into(), reply))
        .unwrap();
    hold.begun();
    window
        .does(|screen| screen.run_request(project::HistoryAction::Undo.into()))
        .expect("undo while saving");
    // Taken back on the window's worker, while the drive is still busy.
    until(&mut window, "the undo", |_| studio.borrow().state() == before);
    assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
    hold.go_on();
    done.recv_timeout(LONG).unwrap().unwrap();
}

/// A track's whole effect chain has no button in the title bar: it opens from
/// the View menu, whose command shows it and hides it again.
#[test]
fn the_effect_chain_opens_by_its_command() {
    let (_room, studio) = person();
    let mut window = Window::open_on(studio, None, "Session");
    let shown = |window: &mut Window| window.does(|screen| screen.dock().is_some_and(|dock| dock.shows("fx-row")));
    let before = shown(&mut window);
    for now in [!before, before] {
        window.does(|screen| screen.run_named("command.toggle_effect_chain"));
        window.settle();
        assert_eq!(shown(&mut window), now, "the command shows it, then hides it");
    }
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None);
}
