//! A player that follows a slot's saved text, loading beside the song.

use std::sync::{Arc, Condvar, Mutex, mpsc};

use sound_layers::{Instrument, LayerChange};

use super::support::*;
use crate::{Follower, Loader, Setup, SoundLayers, Trouble, Why, written};

pub fn text(instrument: &Instrument) -> String {
    written(instrument).expect("an instrument that can be saved")
}

/// What its loads say, one message a load.
pub fn told() -> (crate::Tell, mpsc::Receiver<Vec<Trouble>>) {
    let (send, hear) = mpsc::channel();
    // A test that has heard enough is no fault.
    (Box::new(move |troubles: &[Trouble]| drop(send.send(troubles.to_vec()))), hear)
}

/// A gate in front of finding packs: a load stands there until it's opened.
#[derive(Default)]
pub struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
    asked: Mutex<Vec<String>>,
}

impl Gate {
    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    pub fn setup(self: &Arc<Gate>, packs: &Packs, reached: mpsc::Sender<()>) -> Setup {
        let gate = Arc::clone(self);
        let found = setup(packs.path(""), FRAMES);
        Setup {
            find: Box::new(move |name| {
                gate.asked.lock().unwrap().push(name.to_owned());
                let _ = reached.send(());
                drop(gate.opened.wait_while(gate.open.lock().unwrap(), |open| !*open).unwrap());
                (found.find)(name)
            }),
            ..found
        }
    }
}

#[test]
fn offline_it_sounds_from_the_first_block_as_when_its_handed_over() {
    let packs = Packs::new();
    let drum = drum_of(&["thud", "crack"]);
    let (tell, hear) = told();
    let (_follower, processor) = Follower::new(setup(packs.path(""), FRAMES), Some(&text(&drum)), true, tell).unwrap();
    assert_eq!(hear.try_recv(), Ok(Vec::new()), "loaded before it is given to the graph");
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    assert_eq!(player.main(LONG, &[strike(10, HEAD, 100)]), struck(&packs, &drum, 100));
}

#[test]
fn an_edit_offline_is_heard_from_the_next_block() {
    let packs = Packs::new();
    let (tell, _hear) = told();
    let first = drum_of(&["thud"]);
    let (follower, processor) = Follower::new(setup(packs.path(""), FRAMES), Some(&text(&first)), true, tell).unwrap();
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    player.block(&[]);
    assert!(follower.take(Some(&text(&drum_of(&["other"])))));
    assert_eq!(
        player.main(LONG, &[strike(10, HEAD, 100)]),
        struck(&packs, &drum_of(&["other"]), 100)
    );
}

#[test]
fn text_that_is_no_instrument_is_refused_and_changes_nothing() {
    let packs = Packs::new();
    let drum = drum_of(&["thud"]);
    let (tell, _hear) = told();
    let (follower, processor) = Follower::new(setup(packs.path(""), FRAMES), Some(&text(&drum)), true, tell).unwrap();
    assert!(!follower.take(Some("a kit")));
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    assert_eq!(player.main(LONG, &[strike(10, HEAD, 100)]), struck(&packs, &drum, 100));
    let (tell, _hear) = told();
    assert!(Follower::new(setup(packs.path(""), FRAMES), Some("a kit"), true, tell).is_err());
}

#[test]
fn without_text_it_is_an_empty_instrument() {
    let packs = Packs::new();
    let (tell, hear) = told();
    let (_follower, processor) = Follower::new(setup(packs.path(""), FRAMES), None, true, tell).unwrap();
    assert_eq!(hear.try_recv(), Ok(Vec::new()));
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    assert_eq!(peak(&player.main(LONG, &[strike(10, HEAD, 100)])), 0.0);
}

/// Live: the first sound's load is held up, two more instruments come, and
/// only the newest is loaded after it.
#[test]
fn the_newest_wins_and_nobody_waits_for_a_load() {
    let packs = Packs::new();
    let gate = Arc::new(Gate::default());
    let (reached, reaches) = mpsc::channel();
    let (tell, hear) = told();
    let gated = gate.setup(&packs, reached);
    let (follower, mut processor) = Follower::new(gated, Some(&text(&drum_of(&["thud"]))), false, tell).unwrap();
    // As an export plays: a sample that isn't in memory yet is waited for.
    processor.set_offline(true);
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    reaches.recv().expect("it starts to load");
    assert_eq!(
        peak(&player.main(1_024, &[strike(0, HEAD, 100)])),
        0.0,
        "it plays on, silent, meanwhile"
    );
    assert!(follower.take(Some(&text(&drum_of(&["other"])))));
    assert!(follower.take(Some(&text(&drum_of(&["crack"])))));
    gate.open();
    hear.recv().expect("the first is in");
    hear.recv().expect("the newest is in");
    assert_eq!(gate.asked(), ["thud", "crack"], "the one overtaken is never loaded");
    player.block(&[]);
    // What it swapped out fades.
    player.main(4_096, &[]);
    assert_eq!(
        player.main(LONG, &[strike(10, HEAD, 100)]),
        struck(&packs, &drum_of(&["crack"]), 100)
    );
}

#[test]
fn a_pack_that_isnt_there_is_said_and_the_rest_plays() {
    let packs = Packs::new();
    let (tell, hear) = told();
    let text = text(&drum_of(&["thud", "gone"]));
    let (_follower, _processor) = Follower::new(setup(packs.path(""), FRAMES), Some(&text), false, tell).unwrap();
    let said = hear.recv().expect("the load ends");
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].why, Why::NoSuchPack { pack: "gone".into() });
}

/// Its latency is the newest instrument's from the moment it is taken: the
/// graph makes room before the sounds are in.
#[test]
fn it_says_its_latency_before_it_has_loaded() {
    let packs = Packs::new();
    let gate = Arc::new(Gate::default());
    let (reached, _reaches) = mpsc::channel();
    let (tell, _hear) = told();
    let drum = drum_of(&["thud"]);
    let gated = gate.setup(&packs, reached);
    let (follower, _processor) = Follower::new(gated, Some(&text(&drum)), false, tell).unwrap();
    assert_eq!(follower.latency(), 0);
    let early = set(&drum, FIRST, LayerChange::ShiftMs(-10.0));
    assert!(follower.take(Some(&text(&early))));
    assert_eq!(follower.latency(), 480);
    gate.open();
}

/// More changes than the player has room for before its next block: the
/// loader keeps the newest and hands it over once it's collected.
#[test]
fn a_player_with_no_room_gets_the_newest_after_a_collect() {
    let packs = Packs::new();
    let (controller, mut processor) = SoundLayers::new(setup(packs.path(""), FRAMES));
    processor.set_offline(true);
    let controller = Arc::new(controller);
    while controller.play(&drum_of(&["thud"])).is_ok() {}
    let (tell, hear) = told();
    let loader = Loader::new(Arc::clone(&controller), tell).unwrap();
    loader.play(drum_of(&["other"]));
    let mut player = Player::with(packs.player().controller, processor, FRAMES);
    player.main(4_096, &[]);
    // Whether the loader has already found the player full, or only gets
    // there now: it has room from here on.
    let said = std::iter::repeat_with(|| {
        loader.collect();
        std::thread::yield_now();
        hear.try_recv().ok()
    });
    assert_eq!(said.flatten().next(), Some(Vec::new()));
    player.main(4_096, &[]);
    assert_eq!(
        player.main(LONG, &[strike(10, HEAD, 100)]),
        struck(&packs, &drum_of(&["other"]), 100)
    );
}
