//! The arrangement by finger: real touches on the `song` fixture, and what
//! they did to the view, the playhead and the items.

use crate::Mounted;
use headless_window::At;
use item::ItemAction;
use project::ProjectAction;
use timeline::TimelineAction;
use timeline_view_model::Edit;
use timeline_view_model::fingers::{HOLD_MS, REST_MS, TWICE_MS};
use track::TrackId;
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
    assert!(
        (after.zoom / before.zoom - 2.0).abs() < 0.05,
        "twice as far apart: {} from {}",
        after.zoom,
        before.zoom
    );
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
        view.finger_moved(1, (above.0, above.1 - out))
            .finger_moved(2, (below.0, below.1 + out));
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
    let placed = edits(&mut view)
        .into_iter()
        .any(|edit| matches!(edit, Edit::Transport(TransportAction::Seek { .. })));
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
    assert!(
        near.zoom > before.zoom,
        "16 s of it across the lanes: {} from {}",
        near.zoom,
        before.zoom
    );
    twice(&mut view);
    let back = view.timeline().view;
    assert!(
        (back.zoom - before.zoom).abs() < 0.01 && (back.scroll - before.scroll).abs() < 0.05,
        "{back:?}, not {before:?}"
    );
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
    view.run(Edit::Timeline(TimelineAction::SetFollow { on: true }))
        .expect("followed from the start");
    assert!(view.timeline().view.follow);
    view.applied();
    let on_it = view.at(6.0, song::BASS);
    view.finger_down(1, on_it);
    slid(&mut view, 1, on_it, (-200.0, 0.0));
    assert_eq!(edits(&mut view), [], "nothing is told while it moves");
    view.wait(150).finger_up(1);
    assert_eq!(
        edits(&mut view),
        [Edit::Timeline(TimelineAction::SetFollow { on: false })],
        "the song's start is out of sight"
    );
    let back = view.at(6.0, song::BASS);
    view.finger_down(1, back);
    slid(&mut view, 1, back, (300.0, 0.0));
    view.wait(150).finger_up(1);
    assert_eq!(
        edits(&mut view),
        [Edit::Timeline(TimelineAction::SetFollow { on: true })],
        "and back in sight"
    );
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
    assert!(
        view.find("data-offer", "command.split_at_cursor").is_none(),
        "the playhead isn't in it"
    );
    chosen(&mut view, "command.mute_selected_items");
    assert!(
        view.project().items.get(harmony).is_some_and(|item| item.muted),
        "the keyboard's own mute"
    );
    assert!(
        view.find("data-offer", "command.mute_selected_items").is_none(),
        "and the menu is shut"
    );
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

/// A track's row for a finger, before the rows' zoom: the same beside the
/// lanes and on the page of tracks alone.
const TRACK: f32 = 72.0;

/// A phone's page of tracks, `height` pixels: the panel alone, the master
/// shown under them.
fn tracks_page(height: u32) -> Mounted {
    let mut fixture = view_fixtures::song();
    fixture.timeline = fixture.timeline.apply(&timeline::TimelineAction::ShowMaster { on: true }).unwrap();
    let mut view = Mounted::tracks_alone(fixture, (402, height));
    view.applied();
    view
}

/// The middle of `control` on `track`'s row.
fn on_control(view: &Mounted, track: TrackId, control: &str) -> At {
    let (x, y, w, h) = view
        .anchor(&format!("tcp:{}@{control}", track.0))
        .unwrap_or_else(|| panic!("track {} has no {control}", track.0));
    (x + w / 2.0, y + h / 2.0)
}

fn row(view: &Mounted, track: TrackId) -> (f32, f32, f32, f32) {
    view.anchor(&format!("tcp:{}", track.0))
        .unwrap_or_else(|| panic!("track {} has no row", track.0))
}

fn strip(view: &Mounted, track: TrackId) -> mixer::Strip {
    view.project().mixer.strip(track)
}

fn undoable(view: &Mounted) -> usize {
    view.desk.borrow().undoable()
}

/// Where the first row of a track's menu is, when one is open.
fn track_menu(view: &Mounted) -> Option<(f32, f32, f32, f32)> {
    view.find("data-track-command", key_bindings::Command::DuplicateTracks.name())
}

#[test]
fn the_page_of_tracks_is_the_panel_across_it_with_every_button_for_a_finger() {
    let view = tracks_page(1600);
    assert_eq!(row(&view, song::DRUMS), (0.0, 0.0, 402.0, TRACK), "from the top, from side to side");
    assert!(view.anchor("tcp:master@volume").is_some());
    for control in ["fx", "mute", "solo"] {
        let (_, _, w, h) = view
            .anchor(&format!("tcp:{}@{control}", song::BASS.0))
            .unwrap_or_else(|| panic!("no {control}"));
        assert!(w >= 44.0 && h >= 44.0, "{control}: {w} by {h}");
    }
    assert!(
        view.anchor(&format!("tcp:{}@arm", song::BASS.0)).is_none(),
        "no record out of its mode"
    );
}

#[test]
fn the_page_of_tracks_has_the_rows_zoom_it_has_beside_the_lanes() {
    for rows in [0.5, 2.0] {
        let mut view = tracks_page(1200);
        view.run(Edit::Timeline(TimelineAction::SetRows { rows })).expect("the rows' zoom");
        let (_, y, _, h) = row(&view, song::KICK);
        let tall = TRACK * rows as f32;
        assert!((y - (tall + 1.0)).abs() < 0.01 && (h - tall).abs() < 0.01, "at {rows}: {y}, {h}");
        assert_eq!(view.timeline().view.rows, rows, "the zoom is what it was set to");
    }
}

#[test]
fn a_tap_on_mute_mutes_and_one_on_a_name_or_its_level_selects_the_track() {
    let mut view = tracks_page(1200);
    let (at, steps) = (on_control(&view, song::BASS, "mute"), undoable(&view));
    view.finger_down(1, at).finger_up(1);
    assert!(strip(&view, song::BASS).muted);
    assert_eq!(undoable(&view), steps + 1);
    for (track, part) in [(song::KICK, "name"), (song::KEYS, "volume")] {
        let (at, before) = (on_control(&view, track, part), strip(&view, track));
        view.finger_down(1, at).finger_up(1);
        assert_eq!(view.timeline().presence.tracks, [track], "{part}");
        assert_eq!(strip(&view, track), before, "{part}: its volume is what it was");
    }
}

#[test]
fn a_scroll_that_begins_on_a_button_or_the_volume_changes_neither() {
    for control in ["volume", "fx", "mute", "solo", "name"] {
        let mut view = tracks_page(500);
        let (at, before) = (on_control(&view, song::BASS, control), view.project());
        view.finger_down(1, at);
        slid(&mut view, 1, at, (0.0, -120.0));
        view.finger_up(1);
        assert!(view.timeline().view.top > 60.0, "{control}: the tracks went with the finger");
        assert!(view.project() == before, "{control}: the song is what it was");
        assert_eq!(edits(&mut view), [], "{control}");
    }
}

#[test]
fn a_finger_along_the_name_or_its_level_takes_the_volume_with_it_as_one_step() {
    let after = ["name", "volume"].map(|part| {
        let mut view = tracks_page(500);
        let at = on_control(&view, song::KICK, part);
        let (was, steps) = (strip(&view, song::KICK).gain, undoable(&view));
        view.finger_down(1, at);
        slid(&mut view, 1, at, (-80.0, 10.0));
        view.finger_up(1);
        let now = strip(&view, song::KICK).gain;
        assert!(now > 0.0 && now < was, "{part}: to the left is quieter, {was} to {now}");
        assert_eq!(undoable(&view), steps + 1, "{part}: one step to undo");
        assert_eq!(view.timeline().view.top, 0.0, "{part}: and the tracks stayed");
        now
    });
    assert!((after[0] - after[1]).abs() < 1e-6, "the same from either: {after:?}");
}

/// A busy page sees the first moves late, after the long press's time: the
/// level went nowhere, and the finger had the track instead (#2976).
#[test]
fn a_finger_that_rests_on_a_level_and_goes_along_it_turns_it_and_leaves_no_menu() {
    for part in ["name", "volume"] {
        let mut view = tracks_page(1200);
        let at = on_control(&view, song::KICK, part);
        let (was, steps, order) = (strip(&view, song::KICK).gain, undoable(&view), view.project().tracks);
        view.finger_down(1, at).wait(REST_MS + 60);
        slid(&mut view, 1, at, (-80.0, 5.0));
        assert!(track_menu(&view).is_none(), "{part}: put away by the drag");
        view.finger_up(1);
        let now = strip(&view, song::KICK).gain;
        assert!(now > 0.0 && now < was, "{part}: {was} to {now}");
        assert_eq!(undoable(&view), steps + 1, "{part}: one step to undo");
        assert!(view.project().tracks == order, "{part}: no track moved");
    }
}

/// A flick the page is told of in one move turns the level as one in ten does.
#[test]
fn a_flick_along_a_level_seen_in_one_move_turns_it_all_the_way() {
    let after = [1, 10].map(|moves| {
        let mut view = tracks_page(500);
        let at = on_control(&view, song::KICK, "volume");
        let (was, steps) = (strip(&view, song::KICK).gain, undoable(&view));
        view.finger_down(1, at);
        for n in 1..=moves {
            view.finger_moved(1, (at.0 - 80.0 * n as f32 / moves as f32, at.1));
        }
        view.finger_up(1);
        let now = strip(&view, song::KICK).gain;
        assert!(now < was, "{moves} moves: {was} to {now}");
        assert_eq!(undoable(&view), steps + 1, "{moves} moves: one step to undo");
        now
    });
    assert!((after[0] - after[1]).abs() < 1e-6, "{after:?}");
}

#[test]
fn a_finger_moves_the_master_fader_as_one_step() {
    let mut view = tracks_page(2000);
    let (x, y, w, h) = view.anchor("tcp:master@volume").expect("the master fader");
    let at = (x + w / 2.0, y + h / 2.0);
    let before = view.project().mixer.master.gain;
    let steps = undoable(&view);
    view.finger_down(1, at);
    slid(&mut view, 1, at, (-80.0, 0.0));
    view.finger_up(1);
    assert!(view.project().mixer.master.gain < before);
    assert_eq!(undoable(&view), steps + 1);
}

#[test]
fn a_finger_that_brings_the_volume_back_changes_nothing() {
    let mut view = tracks_page(500);
    let at = on_control(&view, song::KICK, "name");
    let (before, steps) = (strip(&view, song::KICK), undoable(&view));
    view.finger_down(1, at);
    for by in [-20.0, -30.0, -70.0, -10.0] {
        view.finger_moved(1, (at.0 + by, at.1));
    }
    view.finger_up(1);
    // It's turned from 10, where the finger wasn't still any more: there
    // again, it's where it was.
    assert_eq!((strip(&view, song::KICK), undoable(&view)), (before, steps));
}

#[test]
fn two_taps_on_a_level_put_it_at_nought_and_two_on_two_tracks_do_not() {
    let mut view = tracks_page(1200);
    let half = |id| Edit::Project(ProjectAction::Mixer(mixer::MixerAction::SetVolume { id, gain: 0.5 }));
    for track in [song::KEYS, song::VOCAL] {
        view.run(half(track.into())).expect("a volume");
    }
    let at = on_control(&view, song::KEYS, "name");
    view.finger_down(1, at).finger_up(1).finger_down(1, at).finger_up(1);
    assert_eq!(strip(&view, song::KEYS).gain, 1.0);
    // One row's foot and the next one's top, as near as two taps on one.
    let (x, y, _, _) = row(&view, song::VOCAL);
    let (over, under) = ((x + 60.0, y - 8.0), (x + 60.0, y + 8.0));
    view.wait(TWICE_MS as u64 + 50);
    view.finger_down(1, over).finger_up(1).finger_down(1, under).finger_up(1);
    assert_eq!(strip(&view, song::VOCAL).gain, 0.5);
    assert_eq!(view.timeline().presence.tracks, [song::VOCAL], "each a tap of its own");
}

#[test]
fn a_long_press_and_a_drag_move_a_track_and_leave_no_menu() {
    let mut view = tracks_page(1200);
    // From its level, which isn't turned.
    let (from, before) = (on_control(&view, song::BASS, "volume"), strip(&view, song::BASS));
    let to = row(&view, song::DRUMS).1 + 5.0;
    view.finger_down(1, from).wait(REST_MS + 60);
    assert!(track_menu(&view).is_some(), "the track's menu, while the finger rests");
    slid(&mut view, 1, from, (0.0, to - from.1));
    assert!(track_menu(&view).is_none(), "put away by the drag");
    let gesture = view.gesture();
    assert!(
        matches!(gesture, Some(timeline::Gesture::Tracks { .. })),
        "where it would land: {gesture:?}"
    );
    assert!(view.find("data-drop-line", "").is_some(), "and the line there");
    view.finger_up(1);
    let project = view.project();
    assert_eq!(
        project.tracks.all().first().map(|track| track.id),
        Some(song::BASS),
        "over the first"
    );
    assert_eq!(strip(&view, song::BASS), before);
    assert!(view.find("data-drop-line", "").is_none(), "let go: no line");
    assert!(track_menu(&view).is_none());
}

#[test]
fn a_track_dragged_straight_up_from_the_right_goes_into_no_track() {
    let mut view = tracks_page(1200);
    let from = on_control(&view, song::CLICK, "solo");
    let to = row(&view, song::VOCAL).1 + 5.0;
    view.finger_down(1, from).wait(REST_MS + 60);
    slid(&mut view, 1, from, (0.0, to - from.1));
    view.finger_up(1);
    let project = view.project();
    let order: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let at = order.iter().position(|id| *id == song::CLICK).expect("still there");
    assert_eq!(order[at - 1..=at + 1], [song::KEYS, song::CLICK, song::VOCAL]);
    assert_eq!(project.tracks.get(song::CLICK).and_then(|track| track.parent), None);
}

#[test]
fn a_track_s_menu_has_rows_for_a_finger_and_a_tap_beside_it_closes_it() {
    let mut view = tracks_page(1200);
    let at = on_control(&view, song::BASS, "volume");
    view.finger_down(1, at).wait(REST_MS + 60).finger_up(1);
    let (_, _, _, h) = track_menu(&view).expect("still open once the finger's lifted");
    assert!(h >= 44.0, "{h}");
    view.finger_down(1, (5.0, 5.0)).finger_up(1);
    assert!(track_menu(&view).is_none());
    assert_eq!(edits(&mut view), [], "and the tap did nothing else");
}

/// Where in the song the lanes show at `at`, by the view's own scroll and
/// zoom, not by anything drawn.
fn seconds_at(view: &Mounted, at: At) -> f64 {
    let (left, _, _, _) = view.find("data-lanes", "origin").expect("the lanes");
    let seen = view.timeline().view;
    seen.scroll + f64::from(at.0 - left) / seen.zoom
}

/// An item on screen, and the part of it that shows, in the window.
fn on_screen(view: &Mounted) -> (item::ItemId, (f32, f32, f32, f32)) {
    let (left, top, w, h) = view.find("data-lanes", "origin").expect("the lanes");
    let shown = view.project().items.all().iter().find_map(|item| {
        let (x, y, iw, ih) = view.anchor(&format!("item:{}", item.id.0))?;
        let (x0, x1) = (x.max(left), (x + iw).min(left + w));
        (x1 - x0 > 100.0 && y >= top && y + ih <= top + h).then_some((item.id, (x0, y, x1 - x0, ih)))
    });
    shown.expect("an item on screen")
}

/// The song goes to where a finger taps, and an item in view is drawn there:
/// taken out of the song, it's gone from the picture.
fn taps_and_draws_where_it_is(view: &mut Mounted) {
    let (left, top, w, _) = view.find("data-lanes", "origin").expect("the lanes");
    let at = (left + w * 0.6, top - 5.0);
    let there = seconds_at(view, at);
    view.finger_down(1, at).finger_up(1);
    let now = view.playhead();
    assert!((now - there).abs() < 0.3, "the finger was at {there}, the song is at {now}");
    let (item, (x, y, w, h)) = on_screen(view);
    let with = view.pixels();
    view.run(Edit::Project(ProjectAction::Item(ItemAction::RemoveItem { id: item })))
        .expect("taken out");
    let gone = super::gestures::changed_in(&with, &view.pixels(), (x, y, w, h));
    assert!(gone as f32 > w * h * 0.5, "{item:?} was drawn there: {gone} of {} px", w * h);
}

#[test]
fn followed_over_two_pages_the_items_are_drawn_and_a_tap_lands_where_the_finger_is() {
    let mut view = opened();
    for edit in [TimelineAction::SetZoom { zoom: 100.0 }, TimelineAction::SetFollow { on: true }] {
        view.run(Edit::Timeline(edit)).expect("near, and followed");
    }
    assert!(view.timeline().view.follow);
    view.run(Edit::Transport(TransportAction::Play)).expect("playing");
    let (mut turns, mut was) = (0, view.timeline().view.scroll);
    for _ in 0..200 {
        view.tick(200.0);
        let now = view.timeline().view.scroll;
        turns += usize::from(now != was);
        was = now;
        if turns == 2 {
            break;
        }
    }
    assert_eq!(turns, 2, "the page turned with the song, at {}", view.playhead());
    view.run(Edit::Transport(TransportAction::Stop)).expect("stopped");
    taps_and_draws_where_it_is(&mut view);
}

#[test]
fn after_a_fling_the_items_are_drawn_and_a_tap_lands_where_the_finger_is() {
    let mut view = opened();
    view.run(Edit::Timeline(TimelineAction::SetZoom { zoom: 100.0 })).expect("near");
    let at = view.at(8.0, song::BASS);
    view.finger_down(1, at);
    for step in 1..=6 {
        view.wait(8).finger_moved(1, (at.0 - 30.0 * step as f32, at.1));
    }
    let let_go = view.timeline().view.scroll;
    view.finger_up(1);
    let mut was = let_go;
    // At most three seconds: it's slower all the time.
    for _ in 0..30 {
        view.wait(100);
        let now = view.timeline().view.scroll;
        if now == was {
            break;
        }
        was = now;
    }
    assert!(was > let_go, "it flew on");
    taps_and_draws_where_it_is(&mut view);
}
