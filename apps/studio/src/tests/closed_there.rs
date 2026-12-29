//! A window on a song another app has open, drawn by Blitz: once that app
//! closes it the window says so, over everything, and asks for it here once
//! when it's pressed.

use std::sync::mpsc;

use crate::closed_there::Joined;
use crate::harness::{Harness, Options};

const SAID: &str = "[data-testid=closed-there]";
const OPEN_HERE: &str = "[data-testid=open-here]";
const REFUSED: &str = "[data-testid=closed-there-refused]";

#[test]
fn a_song_closed_in_the_other_app_is_opened_here_when_asked() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = root.path().join("Steady Ground");
    let engine = super::common::engine();
    engine.new_session(&folder).expect("a song");
    engine.save().expect("saved");
    engine.finish();
    let mut harness = Harness::open(&folder, Options::default()).expect("the song opens");
    harness.join("Desk").expect("the window");
    let (ask, asked) = mpsc::channel();
    let joined = Joined::new(move || ask.send(()).expect("the test listens"));
    let hub = harness.people[0].screen.platform.hub.clone().expect("the window's engine");
    hub.borrow_mut().joins(joined.clone());
    harness.frames(10);
    let there = |harness: &Harness| harness.people[0].window.find(SAID).is_some();
    assert!(!there(&harness), "open there still");
    joined.close(&folder);
    harness.frames(10);
    assert!(there(&harness));
    let press = |harness: &mut Harness| {
        let spot = harness.people[0].window.middle(OPEN_HERE).expect("the way to open it here");
        harness.point_at("Desk", spot).expect("the window");
        harness.press("Desk").expect("pressed");
        harness.release("Desk").expect("let go");
        harness.frames(4);
    };
    press(&mut harness);
    press(&mut harness);
    assert_eq!(asked.try_iter().count(), 1, "asked for once, however often it's pressed");
    // It couldn't be: the window says why, and it can be asked for again.
    joined.refuse("The song isn't there any more.".into());
    harness.frames(4);
    assert!(harness.people[0].window.find(REFUSED).is_some());
    press(&mut harness);
    assert_eq!(asked.try_iter().count(), 1);
    assert!(harness.people[0].window.find(REFUSED).is_none(), "asked for anew");
}
