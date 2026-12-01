//! The meters: one signal per strip, so a reading that moved re-renders
//! that strip's meter and no other, and a frame where nothing moved
//! re-renders none. Two probes read their strips' levels as a meter does
//! (`Meters::levels`), counting their renders; the frames are applied as
//! the meter feed applies them.

use std::cell::RefCell;

use dioxus::prelude::*;
use mixer::Levels;
use mixer_store::{Meters, use_meters};
use mixer_view::controls::TrackMeter;

thread_local! {
    static MADE: RefCell<Option<Meters>> = const { RefCell::new(None) };
    static RENDERS: RefCell<Vec<(String, f32)>> = const { RefCell::new(Vec::new()) };
}

#[component]
fn Probe(guid: String) -> Element {
    let meters = use_meters();
    let peak = meters.levels(&guid).peak_left;
    RENDERS.with(|renders| renders.borrow_mut().push((guid.clone(), peak)));
    rsx! { "{guid}: {peak}" }
}

fn app() -> Element {
    let meters = use_meters();
    MADE.with(|made| *made.borrow_mut() = Some(meters.clone()));
    rsx! {
        Probe { guid: "a" }
        Probe { guid: "b" }
        TrackMeter { track: "a" }
    }
}

fn level(peak: f32) -> Levels {
    Levels {
        peak_left: peak,
        peak_right: peak,
        ..Levels::default()
    }
}

/// Apply one frame to the strips `a` and `b` and render what that made
/// dirty: the probes that rendered, with what they read.
fn frame(dom: &mut VirtualDom, a: f32, b: f32) -> Vec<(String, f32)> {
    RENDERS.with(|renders| renders.borrow_mut().clear());
    let mut meters = MADE.with(|made| made.borrow().clone().expect("the app ran"));
    dom.in_runtime(|| meters.apply(&["a".to_string(), "b".to_string()], &[level(a), level(b)]));
    let _ = dom.render_immediate_to_vec();
    RENDERS.with(|renders| renders.borrow().clone())
}

#[test]
fn a_reading_that_moved_re_renders_its_meter_alone() {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    assert_eq!(frame(&mut dom, 0.5, 0.0), [("a".to_string(), 0.5)], "only a moved");
    assert_eq!(frame(&mut dom, 0.5, 0.25), [("b".to_string(), 0.25)], "only b moved");
    assert_eq!(frame(&mut dom, 0.5, 0.25), [], "nothing moved: nothing renders");
    assert!(dioxus_ssr::render(&dom).contains("a: 0.5"));
}

#[test]
fn a_frame_that_doesnt_match_the_strips_is_dropped() {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    RENDERS.with(|renders| renders.borrow_mut().clear());
    let mut meters = MADE.with(|made| made.borrow().clone().expect("the app ran"));
    dom.in_runtime(|| meters.apply(&["a".to_string(), "b".to_string()], &[level(0.5)]));
    let _ = dom.render_immediate_to_vec();
    assert!(RENDERS.with(|renders| renders.borrow().is_empty()));
}
