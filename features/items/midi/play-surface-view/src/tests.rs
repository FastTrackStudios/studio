//! The keyboard played with no screen: at a desktop panel's size and at a
//! phone's. `PHONE_PICTURES=<folder>` keeps what each looks like.

use std::cell::RefCell;
use std::rc::Rc;

use headless_window::Headless;
use play_surface::pads::Pad;
use play_surface::{BEND, LOW, VELOCITY};

use super::*;

const PANEL: (u32, u32) = (860, 240);
const PHONE: (u32, u32) = (402, 232);

#[derive(Clone, Default)]
struct Sent(Rc<RefCell<Vec<Message>>>, Rc<RefCell<u32>>);

impl PartialEq for Sent {
    fn eq(&self, other: &Sent) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Sent {
    fn take(&self) -> Vec<Message> {
        self.0.take()
    }
}

#[component]
fn Host(sent: Sent, starts: Surface, hears: bool) -> Element {
    let surface = use_signal(|| starts.clone());
    let song = use_signal(|| vec![chords::pad(Row::Minor, 2, chords::Added::default())]);
    let listened = sent.1.clone();
    rsx! {
        window_parts::Parts {}
        div { style: "position:absolute; inset:0; font-family:system-ui, sans-serif;",
            Keyboard {
                surface,
                on: Some(Played { name: "Keys".into(), hears }),
                song,
                onplay: move |messages: Vec<Message>| sent.0.borrow_mut().extend(messages),
                onlisten: move |()| *listened.borrow_mut() += 1,
            }
        }
    }
}

struct Room {
    window: Headless,
    sent: Sent,
    now: f64,
}

impl Room {
    fn new(starts: Surface, hears: bool, size: (u32, u32)) -> Room {
        let sent = Sent::default();
        let props = HostProps {
            sent: sent.clone(),
            starts,
            hears,
        };
        let window = Headless::new(VirtualDom::new_with_props(Host, props), size, 0.0);
        let mut room = Room { window, sent, now: 0.0 };
        for _ in 0..4 {
            room.settle();
        }
        room
    }

    fn settle(&mut self) {
        self.now += 400.0;
        self.window.settle(self.now);
    }

    /// `x` across and `y` down what `selector` finds, 0 to 1.
    fn at(&self, selector: &str, x: f32, y: f32) -> (f32, f32) {
        let (left, top, width, height) = self.window.find(selector).unwrap_or_else(|| panic!("no {selector}"));
        (left + width * x, top + height * y)
    }

    fn press(&mut self, selector: &str) {
        let at = self.at(selector, 0.5, 0.5);
        self.window.down(at, self.now);
        self.window.up(at, self.now);
        self.settle();
    }

    fn picture(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a70-1403-{name}.png"));
            headless_window::write_png(&to, &self.window.pixels()).expect("written");
        }
    }

    /// All of what `selectors` find is in the window.
    fn all_there(&self, size: (u32, u32), selectors: &[&str]) {
        for selector in selectors {
            let (left, top, width, height) = self.window.find(selector).unwrap_or_else(|| panic!("no {selector}"));
            let fits = left >= 0.0 && top >= 0.0 && left + width <= size.0 as f32 + 0.5 && top + height <= size.1 as f32 + 0.5;
            assert!(fits, "{selector} at {size:?}: {left} {top} {width} {height}");
        }
    }
}

fn note(note: u8, on: bool) -> Message {
    Message::Note {
        note,
        velocity: if on { VELOCITY } else { 0 },
        on,
    }
}

#[test]
fn two_fingers_play_two_keys_and_one_slides_on() {
    for size in [PANEL, PHONE] {
        let mut room = Room::new(Surface::default(), true, size);
        room.picture(if size == PHONE { "keys-phone" } else { "keys" });
        room.all_there(size, &["[data-keys]", "[data-bar=Bend]", "[data-sustain]", "[data-keyboard-on]"]);
        let (c, e) = (room.at("[data-key=48]", 0.4, 0.9), room.at("[data-key=52]", 0.5, 0.9));
        let sharp = room.at("[data-key=49]", 0.5, 0.5);
        room.window.finger_down(1, c, room.now);
        room.window.finger_down(2, e, room.now);
        assert_eq!(room.sent.take(), [note(48, true), note(52, true)], "{size:?}");
        room.settle();
        assert!(room.window.find("[data-key=48][data-down=true]").is_some(), "drawn down");
        room.window.finger_moved(1, sharp, room.now);
        assert_eq!(room.sent.take(), [note(48, false), note(49, true)]);
        room.window.finger_cancelled(2, room.now);
        room.window.finger_up(1, room.now);
        assert_eq!(room.sent.take(), [note(52, false), note(49, false)]);
    }
}

#[test]
fn a_bar_is_dragged_and_put_back_and_the_bend_springs_back() {
    let mut room = Room::new(Surface::default(), true, PANEL);
    let from = room.at("[data-bar=Bend]", 0.5, 0.5);
    room.window.down(from, room.now);
    room.window.move_to((from.0 + 200.0, from.1), true, room.now);
    assert_eq!(room.sent.take(), [Message::Bend(BEND)]);
    room.window.up((from.0 + 200.0, from.1), room.now);
    assert_eq!(room.sent.take(), [Message::Bend(0)]);

    let modulation = |value| Message::Control {
        controller: play_surface::MODULATION,
        value,
    };
    room.settle();
    let from = room.at("[data-bar=Mod]", 0.5, 0.5);
    room.window.down(from, room.now);
    room.window.move_to((from.0 + 200.0, from.1), true, room.now);
    room.window.up((from.0 + 200.0, from.1), room.now);
    assert_eq!(room.sent.take(), [modulation(127)]);
    room.settle();
    // Not where the drag began: the window keeps a press there apart from it.
    let from = room.at("[data-bar=Mod]", 0.2, 0.5);
    for _ in 0..2 {
        room.window.down(from, room.now);
        room.window.up(from, room.now);
    }
    assert_eq!(room.sent.take(), [modulation(0)], "a double-click");
}

#[test]
fn the_octave_moves_by_its_buttons_and_the_overview() {
    let mut room = Room::new(Surface::default(), true, PANEL);
    room.press("[data-octave=up]");
    assert!(room.window.find("[data-keys=60]").is_some());
    let top = room.at("[data-keyboard-overview]", 0.02, 0.5);
    room.window.down(top, room.now);
    room.window.up(top, room.now);
    room.settle();
    assert!(room.window.find("[data-keys=0]").is_some(), "the bottom of the piano");
    assert_eq!(room.sent.take(), [], "nothing's played by it");
}

#[test]
fn chords_play_on_a_phone_one_kind_at_a_time() {
    for size in [PANEL, PHONE] {
        let mut starts = Surface::default();
        starts.shown = Shown::Chords;
        let mut room = Room::new(starts, true, size);
        room.picture(if size == PHONE { "chords-phone" } else { "chords" });
        room.all_there(size, &["[data-chord=C]", "[data-chord=B]", "[data-song-chords] [data-chord=Dm]"]);
        assert_eq!(room.window.find("[data-chord=C5]").is_some(), size == PANEL, "power chords");
        room.press("[data-chord=C]");
        let chord = [36, 48, 52, 55];
        let played: Vec<Message> = [true, false].into_iter().flat_map(|on| chord.map(|each| note(each, on))).collect();
        assert_eq!(room.sent.take(), played);
        room.press("[data-choice=chord-added-7th]");
        assert!(room.window.find("[data-chord=C7]").is_some());
    }
}

#[test]
fn a_kits_pads_start_at_the_bottom_left() {
    let pads: Vec<Pad> = (0..20)
        .map(|n| Pad {
            note: 36 + n,
            name: format!("Drum{n}"),
            colour: Some([0xc2, 0x50, 0x4a]),
            controller: None,
        })
        .collect();
    let mut starts = Surface::default();
    starts.kit = true;
    starts.set_pads(pads);
    for size in [PANEL, PHONE] {
        let mut room = Room::new(starts.clone(), true, size);
        room.picture(if size == PHONE { "pads-phone" } else { "pads" });
        room.all_there(size, &["[data-pad=Drum0]", "[data-pad=Drum15]"]);
        let (first, last) = (room.at("[data-pad=Drum0]", 0.5, 0.5), room.at("[data-pad=Drum15]", 0.5, 0.5));
        assert!(first.0 < last.0 && first.1 > last.1, "{size:?}: {first:?} {last:?}");
        room.press("[data-pad=Drum0]");
        assert_eq!(room.sent.take(), [note(36, true), note(36, false)]);
    }
}

#[test]
fn a_track_that_doesnt_hear_it_is_made_to_by_one_press() {
    for size in [PANEL, PHONE] {
        let mut room = Room::new(Surface::default(), false, size);
        room.press("[data-keyboard-listen]");
        assert_eq!(*room.sent.1.borrow(), 1);
    }
}

#[test]
fn the_page_changed_under_a_finger_leaves_nothing_sounding() {
    let mut room = Room::new(Surface::default(), true, PANEL);
    let key = room.at("[data-key=48]", 0.4, 0.9);
    room.window.finger_down(1, key, room.now);
    room.sent.take();
    let chords = room.at("[data-choice=keyboard-shows-Chords]", 0.5, 0.5);
    room.window.finger_down(2, chords, room.now);
    room.window.finger_up(2, room.now);
    assert_eq!(room.sent.take(), [note(LOW, false)]);
}
