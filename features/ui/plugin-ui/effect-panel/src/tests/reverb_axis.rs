//! Hands on the reverb's own window: its decay, its pre-delay and its decay
//! bands on the axis of time, and the EQ on its other page.

use super::*;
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

#[test]
fn the_eq_is_on_the_other_page() {
    let library = library();
    let mut panel = reverb_pro(&library, &[]);
    let (freq, gain) = (band_id(id::POST_FREQ, 5), band_id(id::POST_GAIN, 5));
    let at = (at_hz(first(&freq)), 217.5);
    let before = panel.drag(at, (at.0, at.1 - 40.0), 0.0);
    assert_eq!(parameter(&before, &gain), None, "not while the tail is shown");
    let turned = panel.click((92.0, 74.0), 1000.0);
    assert!(turned.is_empty(), "the page is the face's own: {turned:?}");
    let moved = panel.drag(at, (at.0, at.1 - 40.0), 2000.0);
    assert!(parameter(&moved, &gain).is_some_and(|db| db > 2.0), "{moved:?}");
    shot(&mut panel, "reverb-pro-after-the-tail.png");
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
