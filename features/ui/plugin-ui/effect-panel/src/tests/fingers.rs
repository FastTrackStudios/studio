//! Fingers on a picture: which handle they take, what a tap and a second
//! finger do.

use effect_face::Place;

use super::*;
use crate::fingers::Fingers;
use crate::hand::{Hand, Heard};

/// `effect`'s drawing for `place`, played with fingers.
struct Played {
    panel: PanelSurface,
    hand: Hand,
    fingers: Fingers,
    held: Held,
    t: f64,
    /// Every time something was taken hold of, or let go.
    holds: Vec<bool>,
}

impl Played {
    fn new(effect: &str, place: Place, held: &[(&str, f64)]) -> Played {
        let library = library();
        let package = library.pro(effect).expect("its Pro").at(Some(place));
        let mut panel = PanelSurface::new(package);
        let held: Held = held.iter().map(|(id, value)| ((*id).to_owned(), *value)).collect();
        panel.show(&held);
        Played {
            panel,
            hand: Hand::default(),
            fingers: Fingers::default(),
            held,
            t: 0.0,
            holds: Vec::new(),
        }
    }

    /// `act`, and the block as it is then.
    fn act(&mut self, act: impl FnOnce(&mut Fingers, (&mut Hand, &mut PanelSurface), f64) -> Heard) -> usize {
        self.t += 20.0;
        let heard = act(&mut self.fingers, (&mut self.hand, &mut self.panel), self.t);
        self.holds.extend(heard.held);
        for change in &heard.changes {
            change.apply(&mut self.held, &mut None);
        }
        self.panel.show(&self.held);
        heard.changes.len()
    }

    fn down(&mut self, id: i32, at: (f64, f64)) -> usize {
        self.act(|fingers, played, t| fingers.down(played, (id, at), None, t))
    }

    fn moved(&mut self, id: i32, at: (f64, f64)) -> usize {
        self.act(|fingers, played, t| fingers.moved(played, (id, at), t))
    }

    fn up(&mut self, id: i32) -> usize {
        self.act(|fingers, played, t| fingers.up(played, id, t))
    }
}

#[test]
fn a_finger_beside_the_threshold_takes_it_and_it_goes_as_far_as_the_finger() {
    let after = |beside: f64| {
        let mut comp = Played::new("comp", Place::Phone, &[("threshold", -20.0)]);
        let (_, y) = comp.panel.grip_near((200.0, 120.0), 400.0).expect("the threshold's line");
        comp.down(7, (200.0, y + beside));
        assert_eq!(comp.panel.touched(), ["comp/threshold"], "what is said at the top");
        comp.moved(7, (200.0, y + beside + 30.0));
        comp.up(7);
        assert_eq!(comp.holds, [true, false]);
        comp.held["threshold"]
    };
    let on_it = after(0.0);
    assert!(on_it < -22.0, "down is quieter: {on_it}");
    assert!((after(30.0) - on_it).abs() < 0.2, "it doesn't jump to the finger");
}

#[test]
fn a_finger_anywhere_on_the_compressors_picture_moves_its_threshold() {
    let mut comp = Played::new("comp", Place::Phone, &[("threshold", -4.0)]);
    let (_, y) = comp.panel.grip_near((200.0, 60.0), 400.0).expect("the threshold's line");
    assert!(y < 100.0, "near the top: {y}");
    comp.down(1, (200.0, 200.0));
    assert_eq!(comp.panel.touched(), ["comp/threshold"]);
    assert_eq!(comp.held["threshold"], -4.0, "it doesn't come to the finger");
    comp.moved(1, (200.0, 220.0));
    comp.up(1);
    assert!((-16.0..-5.0).contains(&comp.held["threshold"]), "{}", comp.held["threshold"]);
}

#[test]
fn a_press_leaves_the_handle_alone_and_is_the_pages() {
    let mut comp = Played::new("comp", Place::Phone, &[("threshold", -20.0)]);
    comp.fingers = Fingers::for_presses();
    comp.down(1, (200.0, 120.0));
    let moved = comp.moved(1, (203.0, 122.0)) + comp.up(1);
    assert_eq!((moved, comp.held["threshold"]), (0, -20.0), "a thumb is never quite still");
    assert!(comp.fingers.was_a_press());
    comp.down(1, (200.0, 120.0));
    // The last edit may be delivered on release.
    comp.moved(1, (200.0, 160.0));
    comp.up(1);
    assert!(comp.held["threshold"] < -25.0, "the slide moved the threshold");
    assert!(!comp.fingers.was_a_press(), "it was a slide");
}

#[test]
fn where_a_press_is_the_pages_it_adds_no_band() {
    let mut eq = Played::new("eq", Place::Tablet, &[]);
    eq.fingers = Fingers::for_presses();
    let at = empty(&eq);
    assert_eq!(eq.down(1, at) + eq.up(1), 0);
    assert!(eq.fingers.was_a_press());
    // Two fingers are none.
    eq.down(1, at);
    eq.down(2, (at.0 + 40.0, at.1));
    eq.up(2);
    eq.up(1);
    assert!(!eq.fingers.was_a_press());
}

/// Where the EQ's picture has nothing but its ground.
fn empty(eq: &Played) -> (f64, f64) {
    let (w, h) = eq.panel.size();
    let points = (4..16).flat_map(|x| (4..12).map(move |y| (w * f64::from(x) / 20.0, h * f64::from(y) / 20.0)));
    let mut free = points
        .filter(|(x, y)| eq.panel.grip_near((*x, *y), 60.0).is_none() && eq.panel.takes_double_click(*x, *y) && eq.panel.is_ground(*x, *y));
    free.next().expect("empty ground")
}

#[test]
fn a_tap_on_empty_ground_adds_a_band_and_a_slide_over_it_doesnt() {
    let mut eq = Played::new("eq", Place::Tablet, &[]);
    let (x, y) = empty(&eq);
    let slid = eq.down(1, (x, y)) + eq.moved(1, (x + 60.0, y)) + eq.up(1);
    assert_eq!(slid, 0, "a thumb on its way");
    eq.down(1, (x, y));
    assert!(eq.up(1) > 0);
    let band = eq.panel.picked().expect("the added band is selected");
    assert_eq!(eq.held.get(&format!("on_{band}")), Some(&1.0), "{:?}", eq.held);
}

#[test]
fn two_fingers_spread_a_band_as_one_gesture() {
    let mut eq = Played::new("eq", Place::Tablet, &[]);
    let at = empty(&eq);
    eq.down(1, at);
    eq.up(1);
    eq.t += 1_000.0;
    let band = eq.panel.picked().expect("the new band");
    let address = format!("eq/b{band}_q");
    let frequency = format!("freq_{band}");
    let q = eq.panel.package().face.value(&address, &eq.held).expect("a Q");
    let spread = (address.clone(), q);
    let before = eq.held.clone();
    eq.down(1, at);
    let (a, b) = ((at.0 - 40.0, at.1), (at.0 + 40.0, at.1));
    eq.moved(1, a);
    eq.act(|fingers, played, t| fingers.down(played, (2, b), Some(spread), t));
    assert_eq!(eq.fingers.spreads(), Some(address.as_str()));
    let placed = eq.held[&frequency];
    eq.moved(1, (a.0 - 40.0, a.1));
    eq.moved(2, (b.0 + 40.0, b.1));
    let wide = eq.panel.package().face.value(&address, &eq.held).expect("a Q");
    assert!((wide - q / 2.0).abs() < 0.02, "twice as far apart is twice as wide: {q} to {wide}");
    eq.up(1);
    // The one that is left moves nothing more.
    assert_eq!(eq.moved(2, (b.0 + 200.0, b.1 + 50.0)), 0);
    eq.up(2);
    assert_eq!(eq.held[&frequency], placed, "it stays where the first finger had it");
    assert_eq!(eq.holds, [true, false], "one step back");
    assert_ne!(eq.held, before);
}

#[test]
fn a_touch_taken_away_leaves_it_as_it_was() {
    let mut comp = Played::new("comp", Place::Phone, &[("threshold", -20.0)]);
    let (_, y) = comp.panel.grip_near((200.0, 120.0), 400.0).expect("the threshold's line");
    comp.down(1, (200.0, y));
    comp.moved(1, (200.0, y + 40.0));
    comp.act(|fingers, played, t| fingers.cancel(played, t));
    assert!((comp.held["threshold"] + 20.0).abs() < 0.01, "{}", comp.held["threshold"]);
    assert_eq!(comp.holds, [true, false]);
}

#[test]
fn row_faces_fill_the_plot_and_keep_threshold_gestures() {
    let library = library();
    for effect in ["eq", "gate", "delay", "comp", "reverb", "limiter"] {
        let mut panel = PanelSurface::new(library.pro(effect).unwrap().at(Some(Place::Strip)));
        for (w, h) in [(402., 74.), (88., 42.), (360., 74.)] {
            panel.layout_row(w, h);
            let scene = panel.scene(0.);
            let plot = scene.nodes.values().find(|node| node.name == "picture").expect(effect);
            assert_eq!((plot.size.width, plot.size.height), (w, h), "{effect}");
            assert_eq!((plot.transform.tx, plot.transform.ty), (0., 0.));
            assert_eq!(plot.corner_radii, Default::default());
        }
    }
    let mut comp = Played::new("comp", Place::Phone, &[("threshold", -4.)]);
    comp.panel.layout_row(402., 74.);
    comp.down(1, (200., 42.));
    comp.moved(1, (200., 52.));
    comp.up(1);
    assert!(comp.held["threshold"] < -4.);
}
