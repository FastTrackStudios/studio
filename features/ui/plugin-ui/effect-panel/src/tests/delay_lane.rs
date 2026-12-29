//! Hands on the delay's own window: its repeats on either side, the filters
//! in its loop and its placed taps.

use super::*;
use crate::surface::KeyPress;
use frame::embed::{Button, Modifiers, Pointer};
use frame::surface::runtime::Key;

/// The desk's lane: a bar across, the left side up from the middle and the
/// right side down, the sound's own level at either edge.
const BEAT: f64 = 145.75;
const START: f64 = 333.4;
const LOUD: [f64; 2] = [82.0, 375.0];

fn at_beat(beats: f64, side: usize) -> (f64, f64) {
    (START + beats * BEAT, LOUD[side])
}

fn delay_pro(library: &Library, held: &[(&str, f64)]) -> PanelSurface {
    let mut panel = PanelSurface::new(Arc::clone(view::shown(library, "delay", None).expect("the delay's Pro")));
    panel.show(&held.iter().map(|(id, v)| ((*id).to_string(), *v)).collect());
    panel
}

fn written(changes: &[Change]) -> Vec<&str> {
    let mut ids: Vec<&str> = changes
        .iter()
        .filter_map(|c| match c {
            Change::Parameter { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn twice(panel: &mut PanelSurface, (x, y): (f64, f64)) -> Vec<Change> {
    let button = Button::Left;
    let mut changes = panel.pointer(Pointer::DoubleClick { x, y, button }, 1000.0);
    changes.extend(panel.pointer(Pointer::Up { x, y, button }, 1016.0));
    changes
}

#[test]
fn a_repeat_dragged_along_its_lane_goes_from_note_to_note() {
    let library = library();
    // A new one: both sides on the eighth, linked.
    let mut panel = delay_pro(&library, &[]);
    let moved = panel.drag(at_beat(0.5, 0), at_beat(1.03, 0), 0.0);
    assert_eq!(parameter(&moved, "div_l"), Some(6.0), "a quarter note: {moved:?}");
    assert_eq!(written(&moved), ["div_l"]);
    // Apart, each its own; the right side hangs from the middle.
    let mut panel = delay_pro(&library, &[("link", 0.0)]);
    let moved = panel.drag(at_beat(0.5, 1), at_beat(0.76, 1), 0.0);
    assert_eq!(parameter(&moved, "div_r"), Some(10.0), "a dotted eighth: {moved:?}");
    assert_eq!(written(&moved), ["div_r"]);
}

#[test]
fn a_free_repeat_goes_anywhere_and_a_double_click_brings_it_back() {
    let library = library();
    let free = [("link", 0.0), ("time_sync", 0.0), ("time_l", 500.0), ("time_r", 500.0)];
    for (side, id) in [(0, "time_l"), (1, "time_r")] {
        let mut panel = delay_pro(&library, &free);
        let moved = panel.drag(at_beat(1.0, side), at_beat(1.7, side), 0.0);
        let time = parameter(&moved, id).unwrap_or_else(|| panic!("{moved:?}"));
        assert!((time - 850.0).abs() < 5.0, "{time} ms");
        assert_eq!(written(&moved), [id]);
        let mut panel = delay_pro(&library, &free);
        let reset = twice(&mut panel, at_beat(1.0, side));
        let start = delay::parameters()
            .into_iter()
            .find(|p| p.id == id.into())
            .expect("the time")
            .default;
        assert_eq!(parameter(&reset, id), Some(start), "{reset:?}");
    }
}

#[test]
fn the_second_repeat_is_the_feedback_on_either_side() {
    let library = library();
    for (side, out) in [(0, -1.0), (1, 1.0)] {
        let held = [("link", 0.0), ("div_l", 6.0), ("div_r", 6.0), ("feedback", 0.5)];
        let mut panel = delay_pro(&library, &held);
        // −6 dB, of the 42 the lane is tall.
        let (x, loud) = at_beat(2.0, side);
        let tall = (LOUD[1] - LOUD[0]) / 2.0;
        let at = (x, loud - out * tall * 6.02 / 42.0);
        let louder = panel.drag(at, (at.0 + 60.0, at.1 + out * 10.0), 0.0);
        let feedback = parameter(&louder, "feedback").unwrap_or_else(|| panic!("{louder:?}"));
        assert!((0.55..0.7).contains(&feedback), "{feedback}");
        assert_eq!(written(&louder), ["feedback"], "its time isn't its own to move");
    }
}

#[test]
fn a_double_click_puts_a_filter_in_the_loop_and_a_tap_on_the_trip() {
    let library = library();
    let mut panel = delay_pro(&library, &[]);
    let made = twice(&mut panel, (190.0, 230.0));
    assert_eq!(parameter(&made, "fb_on_1"), Some(1.0), "{made:?}");
    assert!(
        parameter(&made, "fb_freq_1").is_some_and(|hz| (600.0..2500.0).contains(&hz)),
        "{made:?}"
    );

    let mut panel = delay_pro(&library, &[]);
    panel.click((37.0, 642.0), 0.0);
    // Half way along the trip, half as loud.
    let made = twice(&mut panel, (320.0, 222.0));
    assert_eq!(parameter(&made, "tap_on_1"), Some(1.0), "{made:?}");
    assert_eq!(parameter(&made, "taps"), Some(1.0), "and the taps are on: {made:?}");
    assert!(parameter(&made, "tap_time_1").is_some_and(|t| (t - 0.5).abs() < 0.03), "{made:?}");
}

#[test]
fn delete_takes_a_picked_filter_or_tap_away_after_the_wheel_too() {
    let library = library();
    for (opens, at, on, wheels) in [
        (None, (190.0, 230.0), "fb_on_1", "fb_q_1"),
        (Some((37.0, 642.0)), (320.0, 222.0), "tap_on_1", "tap_pan_1"),
    ] {
        let mut held = effect_face::Held::new();
        let mut panel = delay_pro(&library, &[]);
        if let Some(opens) = opens {
            panel.click(opens, 0.0);
        }
        let hear = |panel: &mut PanelSurface, held: &mut effect_face::Held, changes: Vec<Change>| {
            for change in &changes {
                if let Change::Parameter { id, value } = change {
                    held.insert(id.clone(), *value);
                }
            }
            panel.show(held);
            changes
        };
        let made = twice(&mut panel, at);
        hear(&mut panel, &mut held, made);
        assert!(panel.has_picked(), "{on}: a new one is picked");
        let wheel = Pointer::Wheel {
            x: at.0,
            y: at.1,
            notches: 2.0,
            mods: Modifiers::default(),
        };
        let mut turned = panel.pointer(wheel, 2000.0);
        turned.extend(panel.poll(2500.0));
        assert!(parameter(&turned, wheels).is_some(), "{turned:?}");
        hear(&mut panel, &mut held, turned);
        let press = KeyPress {
            key: Key::Delete,
            cap: None,
            mods: Modifiers::default(),
            repeats: false,
        };
        let gone = panel.key(press, 3000.0).unwrap_or_default();
        assert_eq!(parameter(&gone, on), Some(0.0), "{on}: {gone:?}");
    }
}

/// What `changes` do to `held`, the way a block takes them.
fn after(held: &[(&'static str, f64)], changes: &[Change]) -> Vec<(&'static str, f64)> {
    let ids = ["time_sync", "time_l", "time_r", "div_l", "div_r"];
    let mut now = held.to_vec();
    for id in ids {
        if let Some(to) = parameter(changes, id) {
            now.retain(|(at, _)| *at != id);
            now.push((id, to));
        }
    }
    now
}

#[test]
fn sync_off_keeps_the_time_that_was_heard_and_on_takes_the_nearest_note() {
    let library = library();
    // Either side its own note, in a song at 160.
    let notes = [("link", 0.0), ("div_l", 9.0), ("div_r", 6.0), (effect_face::TEMPO, 160.0)];
    // Every one of the delay's faces with the switch, not only the Pro.
    let faces: Vec<_> = library
        .packages()
        .iter()
        .filter(|p| p.face.schema().effect == "delay")
        .filter_map(|p| {
            let switch = p
                .face
                .controls()
                .iter()
                .find(|c| c.writes.iter().any(|(id, _)| id == "time_sync"))?;
            Some((p, switch.address.clone()))
        })
        .collect();
    assert!(faces.len() > 5, "{}", faces.len());
    for (package, switch) in faces {
        let mut panel = PanelSurface::new(Arc::clone(package));
        panel.show(&notes.iter().map(|(id, v)| ((*id).to_string(), *v)).collect());
        // One press, one step: the switch and both times together.
        let off = panel.typed(&switch, "0").unwrap();
        assert_eq!(parameter(&off, "time_sync"), Some(0.0));
        assert_eq!(parameter(&off, "time_l"), Some(187.5), "an eighth at 160");
        assert_eq!(parameter(&off, "time_r"), Some(375.0), "a quarter at 160");
        assert_eq!(written(&off), ["time_l", "time_r", "time_sync"]);
        // Off again changes nothing it was set to since.
        let mut held = after(&notes, &off);
        panel.show(&held.iter().map(|(id, v)| ((*id).to_string(), *v)).collect());
        assert_eq!(written(&panel.typed(&switch, "0").unwrap()), ["time_sync"]);
        // And on: the same notes, or the nearest to a time in between.
        let on = panel.typed(&switch, "1").unwrap();
        assert_eq!((parameter(&on, "div_l"), parameter(&on, "div_r")), (Some(9.0), Some(6.0)));
        held.retain(|(id, _)| *id != "time_l");
        held.push(("time_l", 290.0));
        panel.show(&held.iter().map(|(id, v)| ((*id).to_string(), *v)).collect());
        let on = panel.typed(&switch, "1").unwrap();
        assert_eq!(parameter(&on, "div_l"), Some(10.0), "290 ms is nearest a dotted eighth, 281");
        assert_eq!(written(&on), ["div_l", "div_r", "time_sync"]);
    }
}
