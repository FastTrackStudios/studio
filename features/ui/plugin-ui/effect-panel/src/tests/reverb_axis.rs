//! Hands on the reverb's own window: its decay, its pre-delay and its decay
//! bands on the axis of time, and the EQ over it, each in the hand on its
//! own page.

use super::*;
use crate::surface::KeyPress;
use frame::embed::{Button, Modifiers, Pointer, Recording};
use frame::surface::runtime::Key;
use kurbo::Affine;
use reverb::live::{SHOWN_S, SOONEST_S};
use reverb::{band_id, id};

/// The desk's field: how wide it is, its foot and its height.
const WIDE: f64 = 922.0;
const FOOT: f64 = 343.0;
const TALL: f64 = 279.0;
/// Where the decay and the pre-delay are held.
const ENDS: f64 = WIDE - 11.0;

/// The height of `seconds` on the axis a window opens with.
fn at_s(seconds: f64) -> f64 {
    let shown = SHOWN_S[reverb::live::FIRST_SHOWN];
    FOOT - TALL * (seconds / SOONEST_S).ln() / (shown / SOONEST_S).ln()
}

fn at_hz(hz: f64) -> f64 {
    WIDE * (hz / 20.0).ln() / 1000_f64.ln()
}

fn first(id: &str) -> f64 {
    let all = reverb::parameters();
    all.iter().find(|p| p.id == id.into()).expect("a parameter").default
}

/// The reverb's Pro in a space that rings from 0.4 to 6.4 s, 2 s of it now
/// at every frequency.
fn reverb_pro(library: &Library, held: &[(&str, f64)]) -> PanelSurface {
    let mut panel = PanelSurface::new(Arc::clone(view::shown(library, "reverb", None).expect("the reverb's Pro")));
    panel.show(&held.iter().map(|(id, v)| ((*id).to_string(), *v)).collect());
    panel.feed("tail_span", &[0.4, 6.4], 0.0);
    panel.feed("tail_plain", &[2.0; 128], 0.0);
    panel.feed("tail_curve", &[2.0; 128], 0.0);
    panel
}

fn near(value: Option<f64>, wanted: f64, by: f64) {
    let value = value.expect("written");
    assert!((value - wanted).abs() < by, "{value} is not {wanted}");
}

#[test]
fn the_decay_is_dragged_along_the_axis_whatever_it_is_set_by() {
    let library = library();
    // Half of the way from 0.4 to 6.4 s, to a half more of it.
    let mut panel = reverb_pro(&library, &[(id::DECAY, 0.5)]);
    let moved = panel.drag((ENDS, at_s(1.6)), (ENDS, at_s(3.2)), 0.0);
    near(parameter(&moved, id::DECAY), 0.75, 0.02);
    let mut panel = reverb_pro(&library, &[(id::DECAY_MODE, 1.0), (id::DECAY_TIME, 1.6)]);
    let moved = panel.drag((ENDS, at_s(1.6)), (ENDS, at_s(3.2)), 0.0);
    near(parameter(&moved, id::DECAY_TIME), 3.2, 0.15);
    // A half note at 120, to the whole one.
    let mut panel = reverb_pro(&library, &[(id::DECAY_MODE, 2.0), (effect_face::TEMPO, 120.0)]);
    let moved = panel.drag((ENDS, at_s(1.0)), (ENDS, at_s(1.95)), 0.0);
    assert_eq!(parameter(&moved, id::DECAY_NOTE), Some(0.0), "{moved:?}");
}

#[test]
fn a_place_on_the_axis_is_typed_into_and_reset_as_what_it_writes() {
    let library = library();
    let mut panel = reverb_pro(&library, &[(id::DECAY_MODE, 1.0), (id::DECAY_TIME, 3.0), (id::PREDELAY, 100.0)]);
    assert_eq!(panel.parameter_at(ENDS, at_s(3.0)).as_deref(), Some("reverb/decay_time"));
    assert_eq!(panel.parameter_at(ENDS, at_s(0.1)).as_deref(), Some("reverb/predelay"));
    let typed = panel.typed("reverb/predelay", "45").unwrap();
    assert_eq!(parameter(&typed, id::PREDELAY), Some(45.0));
    let reset = panel.reset("reverb/predelay").unwrap();
    assert_eq!(parameter(&reset, id::PREDELAY), Some(first(id::PREDELAY)));
}

#[test]
fn the_pre_delay_is_dragged_up_from_the_foot() {
    let library = library();
    let mut panel = reverb_pro(&library, &[(id::PREDELAY, 0.0)]);
    let moved = panel.drag((ENDS, FOOT), (ENDS, at_s(0.1)), 0.0);
    near(parameter(&moved, id::PREDELAY), 100.0, 8.0);
}

#[test]
fn a_decay_band_is_dragged_from_the_decay_without_the_bands() {
    let library = library();
    let mut panel = reverb_pro(&library, &[]);
    let (freq, rate) = (band_id(id::DECAY_FREQ, 3), band_id(id::DECAY_RATE, 3));
    let x = at_hz(first(&freq));
    // Up to twice as long there: 6 dB.
    let moved = panel.drag((x, at_s(2.0)), (x, at_s(4.0)), 0.0);
    near(parameter(&moved, &rate), 6.0, 0.6);
    let mut panel = reverb_pro(&library, &[]);
    let along = panel.drag((x, at_s(2.0)), (at_hz(first(&freq) * 1.3), at_s(2.0)), 0.0);
    near(parameter(&along, &freq), first(&freq) * 1.3, first(&freq) * 0.05);
}

/// Where a band of the EQ with `gain` dB stands.
fn at_db(hz: f64, gain: f64) -> (f64, f64) {
    (at_hz(hz), 217.5 - gain * 307.0 / 52.0)
}

/// The tabs: whose line the hand is on.
const DECAY_TAB: (f64, f64) = (50.0, 74.0);
const EQ_TAB: (f64, f64) = (113.0, 74.0);

fn deleted(panel: &mut PanelSurface, t: f64) -> Vec<Change> {
    let press = KeyPress {
        key: Key::Delete,
        cap: None,
        mods: Modifiers::default(),
        repeats: false,
    };
    panel.key(press, t).unwrap_or_default()
}

/// The reverb with its third EQ band 12 dB up, narrow, so the EQ's line is
/// flat elsewhere; and that band's place.
fn with_an_eq(library: &Library) -> (PanelSurface, (f64, f64)) {
    let (freq, gain, q) = (band_id(id::POST_FREQ, 2), band_id(id::POST_GAIN, 2), band_id(id::POST_Q, 2));
    let panel = reverb_pro(library, &[(&freq, 700.0), (&gain, 12.0), (&q, 6.0)]);
    (panel, at_db(700.0, 12.0))
}

#[test]
fn a_tab_turns_to_the_eq() {
    let library = library();
    let mut panel = reverb_pro(&library, &[]);
    let turned = panel.click(EQ_TAB, 0.0);
    assert!(turned.is_empty(), "the page is the face's own: {turned:?}");
    let (freq, gain) = (band_id(id::POST_FREQ, 5), band_id(id::POST_GAIN, 5));
    let at = at_db(first(&freq), 0.0);
    let moved = panel.drag(at, (at.0, at.1 - 40.0), 1000.0);
    near(parameter(&moved, &gain), 6.8, 0.3);
    shot(&mut panel, "reverb-pro-after-the-tail.png");
}

#[test]
fn a_dot_of_the_other_line_is_held_by_the_press_that_turns_to_it() {
    let library = library();
    let (mut panel, dot) = with_an_eq(&library);
    let moved = panel.drag(dot, (dot.0, dot.1 + 40.0), 0.0);
    near(parameter(&moved, &band_id(id::POST_GAIN, 2)), 5.2, 0.3);
    assert!(panel.has_picked(), "it is the one picked");
    // And back, by a dot of the decay's.
    let (freq, rate) = (band_id(id::DECAY_FREQ, 1), band_id(id::DECAY_RATE, 1));
    let mut panel = reverb_pro(&library, &[(&freq, 150.0), (&rate, 6.0)]);
    panel.click(EQ_TAB, 0.0);
    let dot = (at_hz(150.0), at_s(2.0 * 10.0_f64.powf(6.0 / 20.0)));
    let moved = panel.drag(dot, (dot.0, at_s(2.0)), 1000.0);
    near(parameter(&moved, &rate), 0.0, 0.6);
}

#[test]
fn a_press_on_the_other_line_turns_to_it_and_does_no_more() {
    let library = library();
    let (mut panel, dot) = with_an_eq(&library);
    let on_it = at_db(45.0, 0.0);
    let turned = panel.drag(on_it, (on_it.0, on_it.1 - 60.0), 0.0);
    assert!(turned.is_empty(), "{turned:?}");
    assert!(!panel.has_picked());
    // The EQ is in the hand: a press beside its line leaves it there.
    panel.click((on_it.0, on_it.1 - 30.0), 1000.0);
    panel.click(dot, 2000.0);
    let gone = deleted(&mut panel, 3000.0);
    assert_eq!(parameter(&gone, &band_id(id::POST_ON, 2)), Some(0.0), "{gone:?}");
}

#[test]
fn the_page_a_press_turned_to_is_drawn_at_once() {
    let library = library();
    let (mut panel, _) = with_an_eq(&library);
    for t in [0.0, 60_000.0] {
        panel.paint(&mut Recording::new(), Affine::IDENTITY, t);
    }
    assert!(!panel.needs_draw(), "at rest");
    let (x, y) = at_db(45.0, 0.0);
    let (button, mods) = (Button::Left, Modifiers::default());
    panel.pointer(Pointer::Down { x, y, button, mods }, 60_016.0);
    assert!(panel.needs_draw());
}

#[test]
fn a_press_beside_the_other_line_stays_on_the_page() {
    let library = library();
    let (mut panel, _) = with_an_eq(&library);
    let (freq, rate) = (band_id(id::DECAY_FREQ, 3), band_id(id::DECAY_RATE, 3));
    let beside = at_db(45.0, 3.0);
    panel.click(beside, 0.0);
    let x = at_hz(first(&freq));
    let moved = panel.drag((x, at_s(2.0)), (x, at_s(4.0)), 1000.0);
    near(parameter(&moved, &rate), 6.0, 0.6);
}

#[test]
fn each_page_keeps_what_was_picked_on_it() {
    let library = library();
    let (mut panel, dot) = with_an_eq(&library);
    let decay_dot = (at_hz(first(&band_id(id::DECAY_FREQ, 3))), at_s(2.0));
    panel.click(decay_dot, 0.0);
    assert!(panel.has_picked());
    panel.click(EQ_TAB, 1000.0);
    assert!(!panel.has_picked(), "nothing was picked on the EQ yet");
    assert!(
        deleted(&mut panel, 1500.0).is_empty(),
        "nor is a band that isn't in the hand deleted"
    );
    panel.click(dot, 2000.0);
    panel.click(DECAY_TAB, 3000.0);
    let gone = deleted(&mut panel, 3500.0);
    assert_eq!(parameter(&gone, &band_id(id::DECAY_ON, 3)), Some(0.0), "{gone:?}");
    assert_eq!(parameter(&gone, &band_id(id::POST_ON, 2)), None, "{gone:?}");
    panel.click(EQ_TAB, 4000.0);
    let gone = deleted(&mut panel, 4500.0);
    assert_eq!(parameter(&gone, &band_id(id::POST_ON, 2)), Some(0.0), "{gone:?}");
}

#[test]
fn a_double_click_adds_a_band_to_the_line_in_the_hand() {
    let library = library();
    // Room for one more on either page.
    let (decay_on, eq_on) = (band_id(id::DECAY_ON, 4), band_id(id::POST_ON, 4));
    let mut panel = reverb_pro(&library, &[(&decay_on, 0.0), (&eq_on, 0.0)]);
    let (x, y) = at_db(45.0, 10.0);
    let button = Button::Left;
    let added = panel.pointer(Pointer::DoubleClick { x, y, button }, 0.0);
    assert_eq!(parameter(&added, &decay_on), Some(1.0), "{added:?}");
    panel.pointer(Pointer::Up { x, y, button }, 16.0);
    panel.click(EQ_TAB, 1000.0);
    let added = panel.pointer(Pointer::DoubleClick { x, y, button }, 2000.0);
    assert_eq!(parameter(&added, &eq_on), Some(1.0), "{added:?}");
    near(parameter(&added, &band_id(id::POST_GAIN, 4)), 10.0, 0.3);
}

#[test]
fn switching_a_time_to_a_note_keeps_what_was_heard() {
    let library = library();
    let panel = reverb_pro(
        &library,
        &[(id::PREDELAY_SYNC, 1.0), (id::PREDELAY_NOTE, 9.0), (effect_face::TEMPO, 160.0)],
    );
    let off = panel.typed("reverb/pre_sync", "0").unwrap();
    assert_eq!(parameter(&off, id::PREDELAY), Some(187.5), "an eighth at 160");
}
