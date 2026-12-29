//! The arrangement by finger: real touches on the `song` fixture, and what
//! they did to the view, the playhead and the items.

use crate::Mounted;
use headless_window::At;
use item::ItemAction;
use project::ProjectAction;
use timeline::TimelineAction;
use timeline_view_model::Edit;
use timeline_view_model::fingers::{HOLD_MS, REST_MS};
use transport::TransportAction;
use view_fixtures::song;
use view_shell::View;

/// In a window too small for all of it: there's somewhere to scroll.
fn opened() -> Mounted {
    sized((1600, 900))
}

/// With every track, and the harmony's item (24 s to 40 s), on screen.
fn opened_whole() -> Mounted {
    sized((5120, 1440))
}

fn sized(window: (u32, u32)) -> Mounted {
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), window);
    view.applied();
    view
}

/// Finger `id`, down at `from`, taken along by `by` in steps of a frame's size.
fn slid(view: &mut Mounted, id: u64, from: At, by: (f32, f32)) {
    for step in 1..=10 {
        let part = step as f32 / 10.0;
        view.finger_moved(id, (from.0 + by.0 * part, from.1 + by.1 * part));
    }
}

/// Every edit but the view's own moves.
fn edits(view: &mut Mounted) -> Vec<Edit> {
    let of_view = |edit: &Edit| {
        matches!(
            edit,
            Edit::Timeline(
                TimelineAction::ScrollTo { .. }
                    | TimelineAction::ScrollTracks { .. }
                    | TimelineAction::SetZoom { .. }
                    | TimelineAction::ZoomAround { .. }
                    | TimelineAction::SetRows { .. }
            )
        )
    };
    view.applied().into_iter().filter(|edit| !of_view(edit)).collect()
}

fn intro(view: &Mounted) -> f64 {
    view.project().items.get(song::BASS_INTRO).expect("the bass's first item").position
}

#[test]
fn a_finger_scrolls_the_lanes_and_never_moves_the_selected_item_under_it() {
    let mut view = opened();
    let before = (view.timeline().view, intro(&view));
    let on_it = view.at(6.0, song::BASS);
    view.finger_down(1, on_it);
    slid(&mut view, 1, on_it, (-200.0, 0.0));
    let after = view.timeline().view;
    // The first tenth told a scroll from a tap: the lanes took the rest.
    let gone = (after.scroll - before.0.scroll) * after.zoom;
    assert!((gone - 180.0).abs() < 1.0, "the lanes go with the finger: {gone}");
    view.finger_up(1);
    assert_eq!(intro(&view), before.1, "the item is where it was");
    assert_eq!(edits(&mut view), [], "nothing but the view moved");
}

#[test]
fn a_finger_scrolls_the_tracks_up_and_down() {
    let mut view = opened();
    let at = view.at(6.0, song::BASS);
    let before = view.timeline().view;
    view.finger_down(1, at);
    slid(&mut view, 1, at, (0.0, -120.0));
    let after = view.timeline().view;
    assert!((after.top - before.top - 108.0).abs() < 1.0, "{} after {}", after.top, before.top);
    assert_eq!(after.scroll, before.scroll, "and not sideways");
}

#[test]
fn two_fingers_spread_sideways_zoom_the_time_about_themselves() {
    let mut view = opened();
    let (left, right) = (view.at(6.0, song::BASS), view.at(10.0, song::BASS));
    let before = view.timeline().view;
    view.finger_down(1, left).finger_down(2, right);
    let apart = right.0 - left.0;
    for step in 1..=10 {
        let out = apart * step as f32 / 20.0;
        view.finger_moved(1, (left.0 - out, left.1));
        view.finger_moved(2, (right.0 + out, right.1));
    }
    let after = view.timeline().view;
    assert!((after.zoom / before.zoom - 2.0).abs() < 0.05, "twice as far apart: {} from {}", after.zoom, before.zoom);
    assert_eq!(after.rows, before.rows, "the tracks stay as tall");
    let middle = view.at(8.0, song::BASS).0;
    assert!(
        (middle - (left.0 + right.0) / 2.0).abs() < 3.0,
        "what was between them still is: {middle}"
    );
    view.finger_up(1).finger_up(2);
    assert_eq!(edits(&mut view), []);
}

#[test]
fn two_fingers_spread_up_and_down_make_the_tracks_taller() {
    let mut view = opened();
    let at = view.at(8.0, song::BASS);
    let before = view.timeline().view;
    let (above, below) = ((at.0, at.1 - 60.0), (at.0, at.1 + 60.0));
    view.finger_down(1, above).finger_down(2, below);
    for step in 1..=10 {
        let out = 3.0 * step as f32;
        view.finger_moved(1, (above.0, above.1 - out)).finger_moved(2, (below.0, below.1 + out));
    }
    let after = view.timeline().view;
    assert!((after.rows / before.rows - 1.5).abs() < 0.05, "{} from {}", after.rows, before.rows);
    assert_eq!(after.zoom, before.zoom);
}

#[test]
fn a_tap_places_the_playhead_and_a_scroll_does_not() {
    let mut view = opened_whole();
    let at = view.at(6.0, song::HARMONY);
    view.finger_down(1, at).finger_up(1);
    let placed = edits(&mut view).into_iter().any(|edit| matches!(edit, Edit::Transport(TransportAction::Seek { .. })));
    assert!(placed, "the playhead is placed");
    assert!((view.playhead() - 6.0).abs() < 0.5, "where the finger was: {}", view.playhead());
    view.finger_down(1, at);
    slid(&mut view, 1, at, (-100.0, 0.0));
    view.finger_up(1);
    assert_eq!(edits(&mut view), []);
}

#[test]
fn held_first_the_selected_item_moves_with_the_finger_as_one_step() {
    let mut view = opened();
    let (from, to) = (view.at(2.0, song::BASS), view.at(5.0, song::BASS));
    view.finger_down(1, from).wait(HOLD_MS as u64 + 20);
    slid(&mut view, 1, from, (to.0 - from.0, 0.0));
    view.finger_up(1);
    let moves: Vec<_> = edits(&mut view)
        .into_iter()
        .filter(|edit| matches!(edit, Edit::Project(ProjectAction::Item(ItemAction::PlaceItem { .. }))))
        .collect();
    assert_eq!(moves.len(), 1, "one step to undo: {moves:?}");
    assert_eq!(intro(&view), 3.0);
}

#[test]
fn a_second_finger_lets_go_of_what_is_held_unchanged() {
    let mut view = opened();
    let (from, beside) = (view.at(2.0, song::BASS), view.at(12.0, song::BASS));
    let before = intro(&view);
    view.finger_down(1, from).wait(HOLD_MS as u64 + 20);
    slid(&mut view, 1, from, (150.0, 0.0));
    view.finger_down(2, beside).finger_up(2).finger_up(1);
    assert_eq!(intro(&view), before);
    assert_eq!(edits(&mut view), []);
}

#[test]
fn a_long_press_selects_the_item_under_it() {
    let mut view = opened_whole();
    let harmony = item::ItemId(1101);
    let on_it = view.at(26.0, song::HARMONY);
    view.finger_down(1, on_it).wait(REST_MS + 60);
    assert!(view.timeline().presence.items.contains(&harmony), "selected while the finger rests");
    view.finger_up(1);
    assert!(view.timeline().presence.items.contains(&harmony), "and once it's lifted");
}

#[test]
fn two_taps_bring_an_item_near_and_two_more_go_back() {
    let mut view = opened_whole();
    let before = view.timeline().view;
    let twice = |view: &mut Mounted| {
        let at = view.at(30.0, song::HARMONY);
        view.finger_down(1, at).finger_up(1).finger_down(1, at).finger_up(1).wait(320);
    };
    twice(&mut view);
    let near = view.timeline().view;
    assert!(near.zoom > before.zoom, "16 s of it across the lanes: {} from {}", near.zoom, before.zoom);
    twice(&mut view);
    let back = view.timeline().view;
    assert!((back.zoom - before.zoom).abs() < 0.01 && (back.scroll - before.scroll).abs() < 0.05, "{back:?}, not {before:?}");
}

#[test]
fn a_flung_view_goes_on_until_a_finger_stops_it() {
    let mut view = opened();
    let at = view.at(8.0, song::BASS);
    view.finger_down(1, at);
    for step in 1..=6 {
        view.wait(8).finger_moved(1, (at.0 - 30.0 * step as f32, at.1));
    }
    let let_go = view.timeline().view.scroll;
    view.finger_up(1).wait(60);
    let flying = view.timeline().view.scroll;
    assert!(flying > let_go, "it flies on: {flying} from {let_go}");
    view.finger_down(1, at);
    let caught = view.timeline().view.scroll;
    view.wait(60).finger_up(1);
    assert_eq!(view.timeline().view.scroll, caught, "a finger stops it");
    assert_eq!(edits(&mut view), [], "and that was no tap");
}

#[test]
fn the_playhead_is_followed_until_a_finger_leaves_it_and_again_once_it_is_back() {
    let mut view = opened();
    view.run(Edit::Timeline(TimelineAction::SetFollow { on: true })).expect("followed from the start");
    view.applied();
    let on_it = view.at(6.0, song::BASS);
    view.finger_down(1, on_it);
    slid(&mut view, 1, on_it, (-200.0, 0.0));
    assert_eq!(edits(&mut view), [], "nothing is told while it moves");
    view.finger_up(1);
    assert_eq!(edits(&mut view), [Edit::Timeline(TimelineAction::SetFollow { on: false })], "the song's start is out of sight");
    let back = view.at(6.0, song::BASS);
    view.finger_down(1, back);
    slid(&mut view, 1, back, (300.0, 0.0));
    view.finger_up(1);
    assert_eq!(edits(&mut view), [Edit::Timeline(TimelineAction::SetFollow { on: true })], "and back in sight");
}

/// Chosen by finger from the menu that's open.
fn chosen(view: &mut Mounted, command: &str) {
    let at = view.middle("data-offer", command).unwrap_or_else(|| panic!("{command} is offered"));
    view.finger_down(1, at).finger_up(1);
}

#[test]
fn a_long_press_on_an_item_offers_what_can_be_done_with_it() {
    let mut view = opened_whole();
    let harmony = item::ItemId(1101);
    let on_it = view.at(26.0, song::HARMONY);
    view.finger_down(1, on_it).wait(REST_MS + 60).finger_up(1);
    view.applied();
    assert!(view.find("data-offer", "command.split_at_cursor").is_none(), "the playhead isn't in it");
    chosen(&mut view, "command.mute_selected_items");
    assert!(view.project().items.get(harmony).is_some_and(|item| item.muted), "the keyboard's own mute");
    assert!(view.find("data-offer", "command.mute_selected_items").is_none(), "and the menu is shut");
}

#[test]
fn a_menu_offered_goes_when_the_finger_drags_on_or_taps_beside_it() {
    let mut view = opened_whole();
    let on_it = view.at(26.0, song::HARMONY);
    let shown = |view: &Mounted| view.find("data-offer", "command.duplicate_items").is_some();
    view.finger_down(1, on_it).wait(REST_MS + 60);
    assert!(shown(&view));
    slid(&mut view, 1, on_it, (80.0, 0.0));
    assert!(!shown(&view), "it's taken along instead");
    view.finger_up(1);
    let on_it = view.at(28.0, song::HARMONY);
    view.finger_down(1, on_it).wait(REST_MS + 60).finger_up(1);
    assert!(shown(&view), "lifted, it stays");
    let beside = view.at(6.0, song::HARMONY);
    view.finger_down(1, beside).finger_up(1);
    assert!(!shown(&view), "a tap beside it shuts it");
}

#[test]
fn a_long_press_on_empty_lanes_offers_a_marker_there() {
    let mut view = opened_whole();
    let empty = view.at(6.0, song::HARMONY);
    let before = view.project().marks.markers().len();
    view.finger_down(1, empty).wait(REST_MS + 60).finger_up(1);
    chosen(&mut view, "command.insert_marker");
    let marks = view.project().marks;
    assert_eq!(marks.markers().len(), before + 1);
    let near = marks.markers().iter().any(|marker| (marker.at - 6.0).abs() < 0.5);
    assert!(near, "where the finger was: {:?}", marks.markers());
}
