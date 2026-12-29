//! The desktop's arrangement on the phone's Arrange page, scrolled by a
//! finger away from the playhead and back to it.

use dioxus::prelude::ReadableExt as _;

use super::*;

/// The first `kind` drawn in the arrangement: its middle in the window.
pub(super) fn drawn(run: &Run, kind: &str) -> Option<(f32, f32)> {
    let person = &run.harness.people[0];
    let geometry = person.screen.geometry.borrow().clone()?;
    let (left, top, _, _) = person.window.find("[data-lanes=origin]")?;
    let rect = geometry.of_kind(kind).next()?.rect;
    Some((
        left + (rect.x + rect.w / 2.0 - geometry.visible.x) as f32,
        top + (rect.y + rect.h / 2.0 - geometry.visible.y) as f32,
    ))
}

fn view(run: &mut Run) -> timeline::View {
    let phone = &mut run.harness.people[0];
    let screen = phone.screen.clone();
    phone.window.in_runtime(|| screen.timeline.peek().view.clone())
}

/// [`effects::is_seen_at_work`]'s song, in the narrow style.
pub(super) fn is_used_by_finger(run: &mut Run, setlist: &str) {
    run.go(&format!("setlist={setlist},set=session,tab=editor,song=0"));
    run.until("the arrangement", Duration::from_secs(20), |run| {
        run.has("[data-lanes=origin]") && drawn(run, "item").is_some()
    });
    run.run_for(Duration::from_millis(400));
    let across = drawn_across(run);
    assert!((f64::from(SCREEN.0) - across).abs() < 1.0, "the lanes from edge to edge: {across}");
    assert!(view(run).follow, "it goes along with the playhead");

    // The lanes go with the finger, and the playhead is left to itself.
    let before = view(run);
    let lanes = (300.0, 400.0);
    run.harness.swipe("Phone", lanes, (-120.0, 0.0), 12).expect("a swipe");
    run.until("the view told", Duration::from_secs(5), |run| !view(run).follow);
    let after = view(run);
    assert!(after.scroll > before.scroll, "scrolled: {} from {}", after.scroll, before.scroll);

    // Back at it, it's followed again.
    run.harness.swipe("Phone", (90.0, 400.0), (300.0, 0.0), 12).expect("a swipe back");
    run.until("followed again", Duration::from_secs(5), |run| view(run).follow);
}

/// How wide the lanes are.
fn drawn_across(run: &Run) -> f64 {
    let geometry = run.harness.people[0].screen.geometry.borrow().clone();
    geometry.map_or(0.0, |geometry| geometry.visible.w)
}
