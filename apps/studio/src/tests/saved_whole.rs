//! What's written has every edit made before it was asked for, however far
//! that edit has got on its way from the window to the engine. Nothing here
//! waits for a busy computer to show it: no window draws and nothing is
//! handed on between the edit and the save, so an edit that isn't asked
//! for is never there.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use actions::{Action, Request};
use history::HistoryAction;
use item::ItemId;
use item_editing::{ArrangeRequest, On};
use project_file::ProjectFileAction;
use studio_engine::Engine;
use sync::SyncAction;

use super::another_song::{as_time_goes_by, device};
use super::long::{BASS, LONG, Song, gain, opened, volume};
use super::two_studios::{Running, run_on, settle};

const SAVE: ProjectFileAction = ProjectFileAction::SaveSession { to: None };

impl Song {
    /// Done in the window, and nothing drawn or handed on after it.
    fn just_does(&mut self, action: impl Into<Action>) {
        let action = action.into();
        self.window.does(|screen| screen.run_request(action)).expect("it's done");
    }

    /// An agent's step begun, with an edit in it: the window sends nothing
    /// of a step till it ends.
    fn a_step_is_open(&mut self) {
        self.just_does(HistoryAction::BeginHistoryStep {
            name: "Balance".into(),
            timeout_s: None,
        });
        self.just_does(volume(0.5));
    }

    /// Ctrl+S, and who asked told once it's done.
    fn asks_to_save(&mut self) -> mpsc::Receiver<Result<Option<serde_json::Value>, actions::Refusal>> {
        let (told, done) = mpsc::channel();
        self.window
            .does(|screen| screen.socket_save(SAVE.into(), told))
            .expect("it's taken");
        done
    }

    fn saves(&mut self) {
        self.asks_to_save().recv_timeout(LONG).expect("an answer").expect("saved");
    }

    /// The process gone as it goes, the song opened after it.
    fn after_quitting(self) -> project::ProjectState {
        self.room.engine.finish();
        opened(&self.folder)
    }
}

#[test]
fn a_save_has_the_edit_made_just_before_it() {
    let mut song = Song::open();
    song.just_does(volume(0.5));
    song.saves();
    assert_eq!(gain(&song.in_its_file()), 0.5);
}

/// An edit being worked out as the engine is asked to write the song.
fn while_being_worked_out(write: impl FnOnce(&Engine) + Send + 'static) -> Song {
    let mut song = Song::open();
    song.just_does(ArrangeRequest::NudgeItems {
        on: On::items(vec![ItemId(11)]),
        by: 1.0,
    });
    song.begun();
    let engine = song.room.engine.clone();
    let writing = std::thread::spawn(move || write(&engine));
    std::thread::park_timeout(Duration::from_millis(50));
    assert!(!writing.is_finished(), "not written without it");
    song.go_on();
    writing.join().expect("written");
    song
}

fn moved(song: &project::ProjectState) -> f64 {
    song.items.get(ItemId(11)).unwrap().position
}

#[test]
fn a_save_waits_for_the_edit_being_worked_out() {
    let song = while_being_worked_out(|engine| drop(engine.save().expect("saved")));
    assert_eq!(moved(&song.in_its_file()), 1.0);
}

#[test]
fn quitting_waits_for_the_edit_being_worked_out() {
    let song = while_being_worked_out(Engine::finish);
    assert_eq!(moved(&opened(&song.folder)), 1.0);
}

#[test]
fn a_save_has_what_an_open_step_holds() {
    let mut song = Song::open();
    song.a_step_is_open();
    song.saves();
    assert_eq!(gain(&song.in_its_file()), 0.5);
}

/// Another computer, a phone or a script asks the engine, not the window.
#[test]
fn a_save_asked_of_the_engine_has_what_the_windows_did() {
    let mut song = Song::open();
    song.just_does(volume(0.5));
    let by = song.studio.borrow().who().author;
    let asked = Request { by, action: SAVE.into() };
    song.room.engine.run(asked).expect("saved");
    assert_eq!(gain(&song.in_its_file()), 0.5);
    song.a_step_is_open();
    song.just_does(volume(0.25));
    song.room.engine.save().expect("saved");
    assert_eq!(gain(&song.in_its_file()), 0.25);
}

#[test]
fn quitting_loses_nothing_done_just_before_it() {
    let mut song = Song::open();
    song.just_does(volume(0.5));
    assert_eq!(gain(&song.after_quitting()), 0.5);
}

#[test]
fn quitting_loses_nothing_of_a_step_still_open() {
    let mut song = Song::open();
    song.a_step_is_open();
    assert_eq!(gain(&song.after_quitting()), 0.5);
}

/// The window's gone before the engine is finished, as at every quit.
#[test]
fn quitting_loses_nothing_of_a_window_that_has_gone() {
    let mut song = Song::open();
    song.a_step_is_open();
    let Song {
        folder,
        mut room,
        studio,
        window,
        ..
    } = song;
    room.studios.clear();
    room.hub = std::rc::Rc::new(std::cell::RefCell::new(crate::hub::Hub::alone(room.engine.clone())));
    drop((window, studio));
    room.engine.finish();
    assert_eq!(gain(&opened(&folder)), 0.5);
}

/// What the owner of a song sees is what's kept of it, sharing paused or not.
#[test]
fn quitting_loses_nothing_done_while_sharing_was_paused() {
    let mut song = Song::open();
    song.just_does(SyncAction::Lock);
    song.just_does(volume(0.5));
    assert_eq!(gain(&song.after_quitting()), 0.5);
}

/// Another song opened in its place: each has its own edits.
#[test]
fn a_song_left_for_another_keeps_what_was_done_just_before() {
    let mut song = Song::open();
    song.frame();
    song.a_step_is_open();
    let engine = song.room.engine.clone();
    let next = song.folder.with_file_name("Lake");
    engine.new_session(&next).expect("another song");
    song.until("followed", |song| song.song().tracks.get(BASS).is_none());
    engine.finish();
    assert_eq!(gain(&opened(&song.folder)), 0.5);
    assert!(opened(&next).tracks.get(BASS).is_none());
}

/// The timed copies are of the song as it's seen.
#[test]
fn a_recovery_copy_has_what_an_open_step_holds() {
    let mut song = Song::open();
    song.a_step_is_open();
    assert_eq!(gain(&song.room.engine.recovery_state()), 0.5);
}

fn joins_as(network: &carrier_fake::FakeNetwork, engine: Arc<Engine>) -> Running {
    let to = carrier::ConnectionAction::Connect {
        invite: carrier::Invite::loopback(4100),
    };
    Running::on(Arc::new(network.clone()), engine, 2, to)
}

fn shares(network: &carrier_fake::FakeNetwork) -> Running {
    Running::on(
        Arc::new(network.clone()),
        super::common::engine(),
        1,
        carrier::ConnectionAction::Share,
    )
}

fn names(song: &project::ProjectState) -> Vec<&str> {
    song.tracks.all().iter().map(|track| &*track.name).collect()
}

/// The computer a phone's song is on: what's said to it is kept.
struct Home(Arc<Engine>);

impl studio_engine::Away for Home {
    fn say(&self, say: home_machine::desk::Say) -> bool {
        if say == home_machine::desk::Say::Save {
            self.0.save().expect("saved");
        }
        true
    }
    fn look_at(&self, _: &media::MediaId) {}
    fn look_into(&self, _: home_machine::effects::Question) {}
}

/// Edited on a phone and saved from it at once: the edit goes to the
/// computer that has the song by one line, the save by another, faster one.
#[test]
fn a_save_from_a_phone_has_the_edit_the_phone_just_made() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("River");
    let network = carrier_fake::FakeNetwork::new();
    let mut home = shares(&network);
    home.engine.new_session(&folder).unwrap();
    home.add(1, "Bass");
    settle(&mut [&mut home]);
    home.engine.save().unwrap();
    let mut phone = joins_as(&network, super::common::engine());
    settle(&mut [&mut home, &mut phone]);
    phone.engine.go_elsewhere(Arc::new(Home(home.engine.clone())));

    phone.add(2, "Voice");
    run_on(&phone.engine, SAVE);
    settle(&mut [&mut home, &mut phone]);
    let text = std::fs::read_to_string(folder.join("River.session")).unwrap();
    assert!(text.contains("Voice"), "{text}");
}

/// Session is closed and this computer goes on without a window for whoever
/// is at the song from a phone, then a window has it again: what was done at
/// the desk and on the phone up to each end is in it. (What a phone does with
/// nobody there is kept beside the song, and said: `another_song`.)
#[test]
fn a_song_handed_from_one_session_to_the_next_loses_nothing() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("River");
    let network = carrier_fake::FakeNetwork::new();
    let mut desk = shares(&network);
    desk.engine.new_session(&folder).unwrap();
    desk.add(1, "Bass");
    settle(&mut [&mut desk]);
    let mut phone = joins_as(&network, device(&root.path().join("phone"), false));
    as_time_goes_by(&mut [&mut desk, &mut phone]);

    phone.add(2, "Phone");
    let begin = HistoryAction::BeginHistoryStep {
        name: "Tracks".into(),
        timeout_s: None,
    };
    super::common::run(&desk.person, begin).expect("a step is open");
    desk.add(3, "Desk");
    desk.engine.finish();
    drop(desk);
    phone.frame();

    let engine = super::common::engine();
    engine.open(&folder).expect("the next one has the song");
    let mut without_window = Running::on(Arc::new(network.clone()), engine, 3, carrier::ConnectionAction::Share);
    as_time_goes_by(&mut [&mut without_window, &mut phone]);
    assert_eq!(phone.tracks()[0].len(), 3, "the phone has it too");
    phone.add(4, "Phone again");
    without_window.engine.finish();
    drop(without_window);

    let song = opened(&folder);
    let mut all = names(&song);
    all.sort_unstable();
    assert_eq!(all, ["Bass", "Desk", "Phone", "Phone again"]);
}
