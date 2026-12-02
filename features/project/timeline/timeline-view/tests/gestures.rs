//! The arrangement's gestures, done as a person does them: the view
//! mounted headless on the `song` fixture (`view-test`), the pointer
//! pressed, moved and let go at a time and a track, a key, a wheel; then
//! what it sent and the project after.

use comping::Area;
use item::ItemAction;
use project::lanes::{LaneAction, Owner};
use timeline::Range;
use timeline_view_model::Edit;
use transport::TransportAction;
use view_fixtures::song;
use view_shell::View;
use view_test::{Modifiers, Mounted};

fn opened() -> Mounted {
    Mounted::new(View::Arrangement, view_fixtures::song())
}

fn position(view: &Mounted, item: item::ItemId) -> Option<f64> {
    view.project().items.get(item).map(|item| item.position)
}

#[test]
fn an_item_dragged_along_the_timeline_moves_by_as_much() {
    let mut view = opened();
    let (from, to) = (view.at(2.0, song::BASS), view.at(5.0, song::BASS));
    view.drag(from, to);
    // It now overlaps the next bass item by 3 s: one step, the move and the crossfade.
    let moved = ItemAction::MoveItem { id: song::BASS_INTRO, track: song::BASS, position: 3.0 }.into();
    assert!(matches!(view.applied().as_slice(), [Edit::Together(actions)] if actions.first() == Some(&moved)), "the move, with its crossfade, as one step");
    assert_eq!(position(&view, song::BASS_INTRO), Some(3.0));
    let intro = view.project().items.get(song::BASS_INTRO).expect("still there").fade_out.seconds;
    assert_eq!(intro, 3.0, "it fades out across the overlap");
}

#[test]
fn an_items_end_dragged_trims_it() {
    let mut view = opened();
    // The harmony's one item, 24 s to 40 s, by its end.
    let (end, to) = (view.at(40.0, song::HARMONY), view.at(36.0, song::HARMONY));
    view.drag(end, to);
    let item = view.project().items.get(item::ItemId(1101)).cloned().expect("still there");
    assert_eq!((item.position, item.end()), (24.0, 36.0));
}

#[test]
fn s_splits_the_selected_item_at_the_edit_cursor() {
    let mut view = opened();
    // The song opens with the bass's first item selected and the edit cursor at 4 s.
    let on_it = view.at(2.0, song::BASS);
    view.click(on_it).key("s");
    let parts: Vec<_> = view.project().items.all().iter().filter(|item| item.track == song::BASS && item.position < 8.0).map(|item| (item.position, item.end())).collect();
    assert_eq!(parts, [(0.0, 4.0), (4.0, 8.0)]);
}

#[test]
fn empty_lane_alt_dragged_selects_that_time() {
    let mut view = opened();
    let (from, to) = (view.at(6.0, song::HARMONY), view.at(2.0, song::HARMONY));
    view.hold(Modifiers::ALT).drag(from, to);
    assert_eq!(view.timeline().presence.time_selection, Some(Range { start: 2.0, end: 6.0 }));
}

#[test]
fn a_click_on_the_ruler_moves_the_playhead_there() {
    let mut view = opened();
    let (x, y, _, h) = view.find("data-ruler", "time").expect("the ruler");
    let zoom = view.timeline().view.zoom as f32;
    view.click((x + 10.0 * zoom, y + h / 2.0));
    assert_eq!(view.applied(), [Edit::Transport(TransportAction::Seek { seconds: 10.0 })]);
    assert_eq!(view.playhead(), 10.0);
}

#[test]
fn ctrl_wheel_zooms_about_the_time_under_the_pointer() {
    let mut view = opened();
    let zoom = view.timeline().view.zoom;
    let pointer = view.at(10.0, song::BASS);
    view.hold(Modifiers::CONTROL).wheel(pointer, -1.0);
    let after = view.timeline().view;
    assert_eq!(after.zoom, zoom * 1.25);
    assert!((after.x_of(10.0) - (10.0 * zoom)).abs() < 1e-6, "10 s stays under the pointer: {}", after.x_of(10.0));
    let (x, _) = view.at(10.0, song::BASS);
    assert!((x - pointer.0).abs() < 1.0, "and the lanes scrolled so it's drawn there: {x} against {}", pointer.0);
}

#[test]
fn a_drag_on_a_shown_lane_swipes_that_lane_into_the_comp() {
    let mut view = opened();
    // The vocal's lanes are shown: take 2 is the lower half of its row.
    let (from, to) = (view.at_height(30.0, song::VOCAL, 0.75), view.at_height(34.0, song::VOCAL, 0.75));
    view.drag(from, to);
    let swiped = LaneAction { owner: Owner::Track(song::VOCAL), action: comping::CompingAction::AddCompArea { comp: song::COMP, area: Area::new(30.0, 34.0, song::LANE_2) } };
    assert_eq!(view.applied(), [Edit::Project(swiped.into())]);
    let areas = view.project().comping(Owner::Track(song::VOCAL)).comp(song::COMP).map(|comp| comp.areas.len());
    assert_eq!(areas, Some(3));
    assert!(view.find("data-comp-area", "1:30-34").is_some(), "and it's drawn on take 2");
}

#[test]
fn a_drag_re_renders_the_view_once_and_never_the_root() {
    let mut view = opened();
    let (from, to) = (view.at(2.0, song::BASS), view.at(5.0, song::BASS));
    let rendered = view.rendered(|view| {
        view.drag(from, to);
    });
    // The view once, for the edit; the presence leaf once a step while the
    // item is on its way (drawn as it goes) and once for where it landed;
    // nothing else, the pointers included.
    let (selections, rest): (Vec<_>, Vec<_>) = rendered.into_iter().partition(|(part, _)| *part == "selections");
    assert_eq!(rest, [("view", 1), ("arrangement", 1)], "one edit, one draw of the panel that shows it (and of the arrangement in it)");
    let selections = selections.first().map_or(0, |(_, n)| *n);
    assert!((1..=5).contains(&selections), "the item on its way, a draw a step (four) and one where it landed: {selections}");
}

#[test]
fn the_song_draws_as_its_snapshot() {
    let view = opened();
    headless_window::assert_snapshot("song-arrangement", &view.tree());
}

#[test]
fn the_song_looks_as_its_picture() {
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (960, 540));
    headless_window::assert_pixels("song-arrangement", view.pixels(), 0.01);
}

#[test]
fn undo_after_a_move_puts_the_item_back() {
    let mut view = opened();
    let (from, to) = (view.at(2.0, song::BASS), view.at(5.0, song::BASS));
    view.drag(from, to);
    view.run(Edit::Project(project::ProjectAction::History(project::HistoryAction::Undo))).expect("there's a step to undo");
    assert_eq!(position(&view, song::BASS_INTRO), Some(0.0));
}

#[test]
fn a_double_click_under_the_last_track_adds_a_track() {
    let mut view = opened();
    let before = view.project().tracks.all().len();
    let at = view.middle("data-tcp-empty", "").expect("the track panel's empty space");
    view.click(at).click(at);
    let tracks = view.project().tracks.all().to_vec();
    assert_eq!(tracks.len(), before + 1, "one track added");
    assert_eq!(tracks.last().map(|track| track.name.as_str()), Some(format!("Track {}", before + 1).as_str()));
}

#[test]
fn a_double_click_on_a_name_then_typing_renames_the_track() {
    let mut view = opened();
    let name = view.find("data-control", "name").map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0)).expect("a track's name");
    view.click(name).click(name);
    for key in ["L", "e", "a", "d"] {
        view.key(key);
    }
    assert!(view.tree().contains("data-renaming=true"), "the name shows it's being typed");
    view.key("Enter");
    assert_eq!(view.project().tracks.all().first().map(|track| track.name.as_str()), Some("Lead"));
    assert!(!view.tree().contains("data-renaming=true"), "and typing is over");
}

#[test]
fn a_track_panel_volume_knob_dragged_up_raises_that_track() {
    let mut view = opened();
    let track = view.project().tracks.all()[0].id;
    let before = view.project().mixer.strip(track).gain;
    let (x, y, w, h) = view.find("data-control", "volume").expect("the first track's volume knob");
    let grab = (x + w / 2.0, y + h / 2.0);
    view.drag(grab, (grab.0, grab.1 - 30.0));
    let after = view.project().mixer.strip(track).gain;
    assert!(after > before, "dragged up, the gain went up: {before} → {after}");
}

#[test]
fn a_plain_drag_from_empty_space_selects_the_items_inside() {
    let mut view = opened();
    // Guitars (a folder, no items) at 6 s up to Kick at 1 s: the intros of Kick, Snare,
    // Overheads and Bass start inside it.
    let (from, to) = (view.at(6.0, song::GUITARS), view.at(1.0, song::KICK));
    view.drag(from, to);
    let selected = view.timeline().presence.items;
    // The song's intros: Kick 110, Snare 210, Bass 501 (view-fixtures).
    for (name, id) in [("Kick Intro", 110), ("Snare Intro", 210), ("Bass Intro", 501)] {
        assert!(selected.contains(&item::ItemId(id)), "{name} is selected: {selected:?}");
    }
    assert!(
        view.tree().lines().any(|line| line.contains("data-item-name=Kick Intro ") && line.contains("data-selected=true")),
        "and drawn selected"
    );
}

#[test]
fn ctrl_click_adds_an_item_to_the_selection() {
    let mut view = opened();
    let kick = view.at(1.0, song::KICK);
    let snare = view.at(1.0, song::SNARE);
    view.click(kick);
    view.hold(Modifiers::CONTROL).click(snare);
    assert_eq!(view.timeline().presence.items.len(), 2, "both selected: {:?}", view.timeline().presence.items);
}

#[test]
fn a_drag_across_the_ruler_selects_that_time() {
    let mut view = opened();
    let (x, y, _, h) = view.find("data-ruler", "time").expect("the ruler");
    let zoom = view.timeline().view.zoom as f32;
    view.drag((x + 2.0 * zoom, y + h / 2.0), (x + 6.0 * zoom, y + h / 2.0));
    let range = view.timeline().presence.time_selection.expect("a time selection");
    assert!((range.start - 2.0).abs() < 0.05 && (range.end - 6.0).abs() < 0.05, "{range:?}");
    assert!(view.tree().contains("data-time-selection"), "drawn");
}

#[test]
fn ctrl_drag_makes_a_razor_area_and_dragging_it_moves_whats_inside() {
    let mut view = opened();
    let (from, to) = (view.at(1.0, song::BASS), view.at(3.0, song::BASS));
    view.hold(Modifiers::CONTROL).drag(from, to);
    let areas = view.timeline().presence.razor;
    assert_eq!(areas.len(), 1, "one razor area: {areas:?}");
    assert!(view.tree().contains("data-razor=0 data-track-name=Bass"), "drawn on Bass");
    let items_before = view.project().items.all().len();
    let (grab, drop) = (view.at(2.0, song::BASS), view.at(6.0, song::BASS));
    view.hold(Modifiers::empty()).drag(grab, drop);
    assert!(view.project().items.all().len() > items_before, "the bass intro was split at the area's edges");
    let moved = view.timeline().presence.razor[0].range;
    assert!((moved.start - 5.0).abs() < 0.1, "the area followed: {moved:?}");
}

#[test]
fn the_wheel_scrolls_the_tracks_on_screen() {
    let mut view = opened();
    let at = view.at(2.0, song::BASS);
    let (_, before, _, _) = view.find("data-track", &song::BASS.0.to_string()).expect("the bass lane");
    view.wheel(at, 3.0);
    for _ in 0..3 {
        view.tick(16.0);
    }
    let (_, after, _, _) = view.find("data-track", &song::BASS.0.to_string()).expect("the bass lane");
    assert_eq!(view.timeline().view.top, 144.0, "three notches down");
    assert_eq!(before - after, 144.0, "and drawn that much higher");
}

#[test]
fn a_track_dragged_by_its_number_onto_another_takes_its_place() {
    let mut view = opened();
    let (from, to) = (
        tcp_control(&view, "Bass", "number"),
        tcp_control(&view, "Kick", "number"),
    );
    view.drag(from, to);
    let order: Vec<String> = view.project().tracks.all().iter().map(|track| track.name.clone()).collect();
    let (bass, kick) = (order.iter().position(|n| n == "Bass").unwrap(), order.iter().position(|n| n == "Kick").unwrap());
    assert!(bass < kick, "Bass now above Kick: {order:?}");
}

/// The middle of a track panel control (`data-control`) on the row of the track named `name`.
fn tcp_control(view: &Mounted, name: &str, control: &str) -> (f32, f32) {
    let tree = view.tree();
    let mut in_row = false;
    for line in tree.lines() {
        if line.contains("data-tcp-track=") {
            in_row = line.contains(&format!("data-track-name={name}]")) || line.contains(&format!("data-track-name={name} "));
        }
        if in_row && line.contains(&format!("data-control={control}")) {
            let at = line.split('@').nth(1).expect("a box");
            let mut parts = at.split([',', ' ', 'x']).filter_map(|p| p.parse::<f32>().ok());
            let (x, y, w, h) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            return (x + w / 2.0, y + h / 2.0);
        }
    }
    panic!("no {control} on {name}'s row")
}

#[test]
fn an_envelope_point_dragged_up_raises_its_value_and_shift_click_adds_one() {
    let mut view = Mounted::new(View::Arrangement, view_fixtures::automation());
    let envelope = automation::EnvelopeId(1);
    let value = |view: &Mounted, index: usize| view.project().automation.get(envelope).map(|e| e.points[index].value).expect("the bass's volume");
    let before = value(&view, 2);
    // The bass's volume lane: its third point (the dip at 3 s).
    let tree = view.tree();
    let point = tree
        .lines()
        .skip_while(|line| !line.contains("data-envelope-lane=Volume data-track-name=Bass"))
        .find(|line| line.contains("data-envelope-point=3"))
        .expect("the dip is drawn");
    let mut parts = point.split('@').nth(1).expect("a box").split([',', ' ', 'x']).filter_map(|p| p.parse::<f32>().ok());
    let (x, y, w, h) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
    let at = (x + w / 2.0, y + h / 2.0);
    view.drag(at, (at.0, at.1 - 15.0));
    assert!(value(&view, 2) > before, "dragged up, louder: {before} → {}", value(&view, 2));
    let points = view.project().automation.get(envelope).map(|e| e.points.len()).unwrap();
    view.hold(Modifiers::SHIFT).click((at.0 + 300.0, at.1));
    assert_eq!(view.project().automation.get(envelope).map(|e| e.points.len()), Some(points + 1), "shift+click adds one");
}

/// A click on the ruler with the lanes scrolled down is the ruler's (the
/// edit cursor moves), never a click on whatever lane scrolled under it:
/// the selection stays.
#[test]
fn a_ruler_click_with_the_lanes_scrolled_down_keeps_the_selection() {
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::named("golden").expect("the golden fixture"), (1280, 800));
    let (x, y, w, h) = view.find("data-item-name", "Lighting").expect("the lighting item");
    view.click((x + w / 2.0, y + h / 2.0));
    let selected = view.timeline().presence.items;
    assert_eq!(selected.len(), 1, "the lighting item selected");
    let lanes = view.find("data-lanes", "origin").expect("the lanes");
    view.wheel((lanes.0 + 200.0, 400.0), 10.0);
    let (rx, ry, _, rh) = view.find("data-ruler", "time").expect("the ruler");
    view.click((rx + 400.0, ry + rh / 2.0));
    assert_eq!(view.timeline().presence.items, selected, "still selected");
}

/// The margin an item's edge is grabbed within is the pack's (#1138): FTS
/// declares its edges 6 px either side, so a press 3 px left of an item
/// with nothing before it trims its start; the absurd test pack declares
/// them inside the item only, so the same press is on empty lane and
/// trims nothing.
#[test]
fn the_edge_a_trim_is_grabbed_within_is_where_the_pack_declares_it() {
    let trims_from_just_outside = |view: &mut Mounted| {
        let (x, y, _, h) = view.find("data-item-name", "Guitar L Verse 1").expect("the guitar's verse");
        let from = (x - 3.0, y + h / 2.0);
        view.drag(from, (from.0 + 40.0, from.1));
        view.applied().iter().any(|edit| matches!(edit, Edit::Project(project::ProjectAction::Item(ItemAction::TrimItem { .. }))))
    };
    let mut fts = opened();
    assert!(trims_from_just_outside(&mut fts), "FTS: within its declared margin");
    let mut absurd = opened();
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/packs/absurd");
    absurd.set_look(std::sync::Arc::new(theme::Look::open(&pack, None, Some(&theme::Look::fts())).expect("the test pack reads")));
    assert!(!trims_from_just_outside(&mut absurd), "the absurd pack: its edges are inside the item");
}

/// A folder shut by its fold button shows its children's items merged on
/// its own lane (old Studio's folded items): Drums shut, its lane has
/// "Drums 1" where the kick, snare and overheads intros play.
#[test]
fn a_shut_folder_shows_its_childrens_items_merged_on_its_lane() {
    let mut view = opened();
    assert!(view.find("data-item-name", "Drums 1").is_none(), "open: its own lane is empty");
    let fold = view.find("data-tcp-track", &song::DRUMS.0.to_string()).map(|(x, y, _, _)| (x, y)).expect("the drums' row");
    let button = view.tree().lines().any(|line| line.contains("data-control=folder"));
    assert!(button, "folders have a fold button");
    let (fx, fy, fw, fh) = {
        let rows = view.find("data-control", "folder").expect("the first folder's button");
        assert!((rows.1 - fold.1).abs() < 70.0, "on the drums' row");
        rows
    };
    view.click((fx + fw / 2.0, fy + fh / 2.0));
    assert!(view.timeline().view.is_folded(song::DRUMS), "shut");
    let (_, drums_y, _, _) = view.find("data-tcp-track", &song::DRUMS.0.to_string()).expect("still a row");
    let (_, y, _, h) = view.find("data-item-name", "Drums 1").expect("a span on the drums' lane");
    assert!((y + h / 2.0 - drums_y).abs() < 70.0, "on the drums' own lane");
    assert!(view.find("data-item-name", "Kick Intro").is_none(), "the kick's lane is folded away");
}
