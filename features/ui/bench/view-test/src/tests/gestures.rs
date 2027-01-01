//! The arrangement's gestures, done as a person does them: the view
//! mounted headless on the `song` fixture (`view-test`), the pointer
//! pressed, moved and let go at a time and a track, a key, a wheel; then
//! what it sent and the project after.

use crate::{Modifiers, Mounted};
use comping::Area;
use item::ItemAction;
use project::lanes::{LaneAction, Owner};
use timeline::Range;
use timeline_view_model::Edit;
use transport::TransportAction;
use view_fixtures::song;
use view_shell::View;

/// The song in a window the width of the display Studio is built for, so
/// the times the tests point at (up to 40 s at the song's zoom) are on screen.
fn opened() -> Mounted {
    Mounted::sized(View::Arrangement, view_fixtures::song(), (5120, 1440))
}

fn position(view: &Mounted, item: item::ItemId) -> Option<f64> {
    view.project().items.get(item).map(|item| item.position)
}

#[test]
fn an_item_dragged_along_the_timeline_moves_by_as_much() {
    let mut view = opened();
    let (from, to) = (view.at(2.0, song::BASS), view.at(5.0, song::BASS));
    view.drag(from, to);
    // It now overlaps the next bass item by 3 s: one action, `place_item`
    // (what `session do place_item` sends), its crossfade by its rule.
    let placed = Edit::Project(
        ItemAction::PlaceItem {
            id: song::BASS_INTRO,
            track: song::BASS,
            position: 3.0,
            copy: None,
        }
        .into(),
    );
    assert_eq!(view.applied().as_slice(), [placed], "the drag as one action");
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
fn s_goes_to_the_window_whose_split_cuts_the_selected_item_at_the_edit_cursor() {
    let mut view = opened();
    // The song opens with the bass's first item selected and the edit cursor at 4 s.
    let on_it = view.at(2.0, song::BASS);
    view.click(on_it);
    view.applied();
    // `s` is the keymap's (`command.split_at_cursor`, #1438): the view sends
    // nothing for it and the window runs the command.
    assert_eq!(view.key("s").applied(), [], "the view leaves s to the window");
    let (project, timeline) = (view.project(), view.timeline());
    let now = timeline_view_model::commands::Now {
        held: &[],
        held_from: None,
        project: &project,
        timeline: &timeline,
        playing: false,
        looping: false,
        metronome: false,
        playhead: 0.0,
        loop_range: None,
    };
    for asked in timeline_view_model::commands::resolve(key_bindings::Command::SplitAtCursor, &now) {
        let timeline_view_model::commands::Asked::Edit(edit) = asked else {
            panic!("a split is an edit: {asked:?}")
        };
        view.run(edit).expect("the split applies");
    }
    let parts: Vec<_> = view
        .project()
        .items
        .all()
        .iter()
        .filter(|item| item.track == song::BASS && item.position < 8.0)
        .map(|item| (item.position, item.end()))
        .collect();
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
    let (x, y, _, h) = view.anchor("ruler").expect("the ruler");
    let zoom = view.timeline().view.zoom as f32;
    view.click((x + 10.0 * zoom, y + h / 2.0));
    assert_eq!(
        view.applied(),
        [
            Edit::Timeline(timeline::TimelineAction::SetEditCursor { at: 10.0 }),
            Edit::Transport(TransportAction::Seek { seconds: 10.0 })
        ]
    );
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
    assert!(
        (after.x_of(10.0) - (10.0 * zoom)).abs() < 1e-6,
        "10 s stays under the pointer: {}",
        after.x_of(10.0)
    );
    let (x, _) = view.at(10.0, song::BASS);
    assert!(
        (x - pointer.0).abs() < 1.0,
        "and the lanes scrolled so it's drawn there: {x} against {}",
        pointer.0
    );
}

/// Alt and the wheel zoom the rows about the pointer: scrolled down, the
/// track under it stays under it (the scroll grows with the rows; kept in
/// pixels, the view slid toward the top).
#[test]
fn alt_wheel_zooms_the_rows_about_the_track_under_the_pointer() {
    let mut view = Mounted::sized(
        View::Arrangement,
        view_fixtures::named("golden").expect("the golden fixture"),
        (1280, 800),
    );
    let lanes = view.find("data-lanes", "origin").expect("the lanes");
    view.wheel((lanes.0 + 200.0, 400.0), 4.0);
    let pointer = (lanes.0 + 200.0, 500.0);
    // The track whose lane is drawn under the pointer, by the lanes' boxes on screen.
    let lane_under = |view: &Mounted| {
        let ids: Vec<String> = view.geometry().of_kind("lane").map(|anchor| anchor.id.to_string()).collect();
        ids.into_iter()
            .find(|id| view.anchor(id).is_some_and(|(_, y, _, h)| pointer.1 >= y && pointer.1 < y + h))
    };
    let before = lane_under(&view).expect("a track under the pointer");
    view.hold(Modifiers::ALT).wheel(pointer, -1.0);
    view.hold(Modifiers::ALT).wheel(pointer, -1.0);
    assert!(view.timeline().view.rows > 1.1, "the rows taller: {}", view.timeline().view.rows);
    assert_eq!(
        lane_under(&view).as_deref(),
        Some(before.as_str()),
        "the same track under the pointer"
    );
}

#[test]
fn a_drag_on_a_shown_lane_swipes_that_lane_into_the_comp() {
    let mut view = opened();
    // The vocal's lanes are shown, stacked under its head (what plays):
    // take 2 is the lowest, the last fifth of its row.
    let (from, to) = (view.at_height(30.0, song::VOCAL, 0.9), view.at_height(34.0, song::VOCAL, 0.9));
    view.drag(from, to);
    let swiped = LaneAction {
        owner: Owner::Track(song::VOCAL),
        action: comping::CompingAction::AddCompArea {
            comp: song::COMP,
            area: Area {
                fade_in: 0.01,
                fade_out: 0.01,
                ..Area::new(30.0, 34.0, song::LANE_2)
            },
        },
    };
    let selected = timeline::TimelineAction::SelectTracks {
        tracks: vec![song::VOCAL],
        how: timeline::Pick::Only,
    };
    assert_eq!(
        view.applied(),
        [Edit::Project(swiped.into()), selected.into()],
        "the track is the selected one too"
    );
    let areas = view
        .project()
        .comping(Owner::Track(song::VOCAL))
        .comp(song::COMP)
        .map(|comp| comp.areas.len());
    assert_eq!(areas, Some(3));
    assert!(
        view.geometry().get(&format!("comp:{}:1:30-34", song::VOCAL.0)).is_some(),
        "and it's drawn on take 2"
    );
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
    assert_eq!(
        rest,
        [("view", 1), ("arrangement", 1)],
        "one edit, one draw of the panel that shows it (and of the arrangement in it)"
    );
    let selections = selections.first().map_or(0, |(_, n)| *n);
    assert!(
        (1..=5).contains(&selections),
        "the item on its way, a draw a step (four) and one where it landed: {selections}"
    );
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
    view.run(Edit::Project(project::ProjectAction::History(project::HistoryAction::Undo)))
        .expect("there's a step to undo");
    assert_eq!(position(&view, song::BASS_INTRO), Some(0.0));
}

#[test]
fn a_double_click_under_the_last_track_adds_a_track() {
    let mut view = opened();
    let before = view.project().tracks.all().len();
    let (x, y, w, _) = view.anchor("tcp-empty").expect("the track panel's empty space");
    let at = (x + w / 2.0, y + 20.0);
    view.click(at).click(at);
    let tracks = view.project().tracks.all().to_vec();
    assert_eq!(tracks.len(), before + 1, "one track added");
    assert_eq!(
        tracks.last().map(|track| track.name.as_str()),
        Some(format!("Track {}", before + 1).as_str())
    );
}

#[test]
fn a_double_click_on_a_name_then_typing_renames_the_track() {
    let mut view = opened();
    let first = view.project().tracks.all()[0].name.clone();
    let name = tcp_control(&view, &first, "name");
    view.click(name).click(name);
    for key in ["L", "e", "a", "d"] {
        view.key(key);
    }
    let typing = |view: &Mounted| view.geometry().of_kind("tcp-row").any(|row| row.flag("renaming"));
    assert!(typing(&view), "the name shows it's being typed");
    view.key("Enter");
    assert_eq!(view.project().tracks.all().first().map(|track| track.name.as_str()), Some("Lead"));
    assert!(!typing(&view), "and typing is over");
}

#[test]
fn a_track_panel_volume_knob_dragged_up_raises_that_track() {
    let mut view = opened();
    let track = view.project().tracks.all()[0].id;
    let before = view.project().mixer.strip(track).gain;
    let first = view.project().tracks.all()[0].name.clone();
    let grab = tcp_control(&view, &first, "volume");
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
    let kick = view.anchor_of("item", "name", "Kick Intro").expect("the kick's intro");
    assert!(
        view.geometry().get(&kick).is_some_and(|item| item.flag("selected")),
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
    assert_eq!(
        view.timeline().presence.items.len(),
        2,
        "both selected: {:?}",
        view.timeline().presence.items
    );
}

#[test]
fn a_drag_across_the_ruler_selects_that_time() {
    let mut view = opened();
    let (x, y, _, h) = view.anchor("ruler").expect("the ruler");
    let zoom = view.timeline().view.zoom as f32;
    view.drag((x + 2.0 * zoom, y + h / 2.0), (x + 6.0 * zoom, y + h / 2.0));
    let range = view.timeline().presence.time_selection.expect("a time selection");
    assert!((range.start - 2.0).abs() < 0.05 && (range.end - 6.0).abs() < 0.05, "{range:?}");
    assert!(view.geometry().get("time-selection").is_some(), "drawn, and published");
}

#[test]
fn ctrl_drag_makes_a_razor_area_and_dragging_it_moves_whats_inside() {
    let mut view = opened();
    let (from, to) = (view.at(1.0, song::BASS), view.at(3.0, song::BASS));
    view.hold(Modifiers::CONTROL).drag(from, to);
    let areas = view.timeline().presence.razor;
    assert_eq!(areas.len(), 1, "one razor area: {areas:?}");
    let razor = view.geometry().get("razor:0").cloned().expect("drawn, and published");
    assert_eq!(razor.parent.as_deref(), Some(format!("lane:{}", song::BASS.0).as_str()), "on Bass");
    let items_before = view.project().items.all().len();
    let (grab, drop) = (view.at(2.0, song::BASS), view.at(6.0, song::BASS));
    view.hold(Modifiers::empty()).drag(grab, drop);
    assert!(
        view.project().items.all().len() > items_before,
        "the bass intro was split at the area's edges"
    );
    let moved = view.timeline().presence.razor[0].range;
    assert!((moved.start - 5.0).abs() < 0.1, "the area followed: {moved:?}");
}

#[test]
fn the_wheel_scrolls_the_tracks_on_screen() {
    let mut all = opened();
    let at = all.at(2.0, song::BASS);
    all.wheel(at, 3.0);
    all.tick(16.0);
    assert_eq!(all.timeline().view.top, 0.0, "every track is on screen: nowhere to go");
    // A window they don't all fit in.
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (1280, 720));
    let at = view.at(2.0, song::BASS);
    let lane = format!("lane:{}", song::BASS.0);
    let (_, before, _, _) = view.anchor(&lane).expect("the bass lane");
    view.wheel(at, 3.0);
    for _ in 0..3 {
        view.tick(16.0);
    }
    let (_, after, _, _) = view.anchor(&lane).expect("the bass lane");
    assert_eq!(view.timeline().view.top, 144.0, "three notches down");
    assert_eq!(before - after, 144.0, "and drawn that much higher");
}

/// The tracks, top first, each with its folder's name.
fn tree(view: &Mounted) -> Vec<(String, String)> {
    let project = view.project();
    let tracks = project.tracks.all();
    tracks
        .iter()
        .map(|track| {
            (
                track.name.clone(),
                track
                    .parent
                    .and_then(|parent| tracks.iter().find(|t| t.id == parent))
                    .map_or_else(String::new, |folder| folder.name.clone()),
            )
        })
        .collect()
}

/// A track panel row's box on screen, by its track's name.
fn tcp_row(view: &Mounted, name: &str) -> (f32, f32, f32, f32) {
    let track = view
        .project()
        .tracks
        .all()
        .iter()
        .find(|track| track.name == name)
        .map(|track| track.id)
        .unwrap_or_else(|| panic!("a track named {name}"));
    view.anchor(&format!("tcp:{}", track.0)).unwrap_or_else(|| panic!("{name}'s row"))
}

/// REAPER's drag in the track panel: a track grabbed by its row lands
/// between the rows the pointer is between, as deep in folders as its
/// place across the panel says: at the left, at the row below's level.
#[test]
fn a_track_dragged_in_the_panel_lands_between_the_rows_at_the_left_s_level() {
    let mut view = opened();
    // Bass grabbed by its number, let go over the top of Kick's row (between
    // Drums and Kick: Kick's level, in Drums), at the panel's left.
    let from = tcp_control(&view, "Bass", "number");
    let (x, y, _, _) = tcp_row(&view, "Kick");
    view.drag(from, (x + 4.0, y + 4.0));
    let order = tree(&view);
    let at = |name: &str| order.iter().position(|(n, _)| n == name).unwrap();
    assert_eq!(at("Bass") + 1, at("Kick"), "Bass now just above Kick: {order:?}");
    assert_eq!(order[at("Bass")].1, "Drums", "in Drums, at Kick's level");
}

/// Let go at the right of the panel under a track, it goes inside it: the
/// track a folder of it (the row's folder icon's rule, REAPER's).
#[test]
fn a_track_let_go_at_the_right_goes_inside_the_row_above() {
    let mut view = opened();
    let (x, y, w, h) = tcp_row(&view, "Vocal");
    // Click grabbed over its controls (its middle has knobs), let go at the
    // right under Vocal.
    let clear = |(x, y, w, _): (f32, f32, f32, f32)| (x + w * 0.55, y + 4.0);
    view.drag(clear(tcp_row(&view, "Click")), (x + w - 4.0, y + h + 2.0));
    let order = tree(&view);
    let click = order.iter().find(|(n, _)| n == "Click").expect("Click");
    assert_eq!(click.1, "Vocal", "Click inside Vocal: {order:?}");
    // And back to the top level, dragged to the left under the last row.
    let (lx, ly, _, lh) = tcp_row(&view, &order.last().expect("a last").0);
    view.drag(clear(tcp_row(&view, "Click")), (lx + 2.0, ly + lh - 2.0));
    assert!(
        tree(&view).iter().any(|(n, folder)| n == "Click" && folder.is_empty()),
        "Click at the top again: {:?}",
        tree(&view)
    );
}

/// The middle of a track panel control (its row page's hit area, as
/// published: `tcp:<track>@<control>`) on the row of the track named `name`.
fn tcp_control(view: &Mounted, name: &str, control: &str) -> (f32, f32) {
    let track = view
        .project()
        .tracks
        .all()
        .iter()
        .find(|track| track.name == name)
        .map(|track| track.id)
        .unwrap_or_else(|| panic!("a track named {name}"));
    let (x, y, w, h) = view
        .anchor(&format!("tcp:{}@{control}", track.0))
        .unwrap_or_else(|| panic!("no {control} on {name}'s row"));
    (x + w / 2.0, y + h / 2.0)
}

#[test]
fn an_envelope_point_dragged_up_raises_its_value_and_shift_click_adds_one() {
    let mut view = Mounted::new(View::Arrangement, view_fixtures::automation());
    // Automation shown (hidden by default), as the toolbar's button does.
    view.run(timeline_view_model::Edit::Timeline(timeline::TimelineAction::ShowAllAutomation {
        on: true,
    }))
    .expect("shown");
    let envelope = automation::EnvelopeId(1);
    let value = |view: &Mounted, index: usize| {
        view.project()
            .automation
            .get(envelope)
            .map(|e| e.points[index].value)
            .expect("the bass's volume")
    };
    let before = value(&view, 2);
    // The bass's volume lane: its third point (the dip at 3 s).
    let (x, y, w, h) = view.anchor(&format!("envelope:{}@point:3", envelope.0)).expect("the dip is drawn");
    let at = (x + w / 2.0, y + h / 2.0);
    view.drag(at, (at.0, at.1 - 15.0));
    assert!(value(&view, 2) > before, "dragged up, louder: {before} → {}", value(&view, 2));
    let points = view.project().automation.get(envelope).map(|e| e.points.len()).unwrap();
    view.hold(Modifiers::SHIFT).click((at.0 + 300.0, at.1));
    assert_eq!(
        view.project().automation.get(envelope).map(|e| e.points.len()),
        Some(points + 1),
        "shift+click adds one"
    );
}

/// A click on the ruler with the lanes scrolled down is the ruler's (the
/// edit cursor moves), never a click on whatever lane scrolled under it:
/// the selection stays.
#[test]
fn a_ruler_click_with_the_lanes_scrolled_down_keeps_the_selection() {
    let mut view = Mounted::sized(
        View::Arrangement,
        view_fixtures::named("golden").expect("the golden fixture"),
        (1280, 800),
    );
    let (x, y, w, h) = view.find_anchor("item", "kind", "lighting").expect("the lighting item");
    view.click((x + w / 2.0, y + h / 2.0));
    let selected = view.timeline().presence.items;
    assert_eq!(selected.len(), 1, "the lighting item selected");
    let lanes = view.find("data-lanes", "origin").expect("the lanes");
    view.wheel((lanes.0 + 200.0, 400.0), 10.0);
    let (rx, ry, _, rh) = view.anchor("ruler").expect("the ruler");
    view.click((rx + 400.0, ry + rh / 2.0));
    assert_eq!(view.timeline().presence.items, selected, "still selected");
}

/// The margin an item's edge is grabbed within is the pack's (#1138): FTS
/// declares its edges 6 px either side, so a press 3 px left of an item
/// with nothing before it trims its start, and one 10 px left is on empty
/// lane and trims nothing; the absurd test pack declares them 13 px either
/// side, so the press 10 px left trims too.
#[test]
fn the_edge_a_trim_is_grabbed_within_is_where_the_pack_declares_it() {
    let trims_from_outside = |view: &mut Mounted, by: f32| {
        let (x, y, _, h) = view.find_anchor("item", "name", "Guitar L Verse 1").expect("the guitar's verse");
        let from = (x - by, y + h / 2.0);
        view.drag(from, (from.0 + 40.0, from.1));
        view.applied()
            .iter()
            .any(|edit| matches!(edit, Edit::Project(project::ProjectAction::Item(ItemAction::TrimItem { .. }))))
    };
    assert!(trims_from_outside(&mut opened(), 3.0), "FTS: within its declared margin");
    assert!(!trims_from_outside(&mut opened(), 10.0), "FTS: outside its declared margin");
    let mut absurd = opened();
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../project/timeline/timeline-view/tests/packs/absurd");
    absurd.set_look(std::sync::Arc::new(
        theme::Look::open(&pack, None, Some(&theme::Look::fts())).expect("the test pack reads"),
    ));
    assert!(trims_from_outside(&mut absurd, 10.0), "the absurd pack: within its wider margin");
}

/// A folder shut by its fold button shows its children's items merged on
/// its own lane (old Studio's folded items): Drums shut, its lane has
/// "Drums 1" where the kick, snare and overheads intros play.
#[test]
fn a_shut_folder_shows_its_childrens_items_merged_on_its_lane() {
    let mut view = opened();
    assert!(view.anchor_of("item", "name", "Drums 1").is_none(), "open: its own lane is empty");
    let (fx, fy, fw, fh) = view
        .anchor(&format!("tcp:{}@folder", song::DRUMS.0))
        .expect("folders have a fold button");
    view.click((fx + fw / 2.0, fy + fh / 2.0));
    assert!(view.timeline().view.is_folded(song::DRUMS), "shut");
    let (_, drums_y, _, _) = view.anchor(&format!("tcp:{}", song::DRUMS.0)).expect("still a row");
    let (_, y, _, h) = view.find_anchor("item", "name", "Drums 1").expect("a span on the drums' lane");
    assert!((y + h / 2.0 - drums_y).abs() < 70.0, "on the drums' own lane");
    assert!(
        view.anchor_of("item", "name", "Kick Intro").is_none(),
        "the kick's lane is folded away"
    );
}

/// The bands under the ruler are the canvas's, pressed through their
/// published anchors (the bands tool): a double-click on the tempo band
/// clear of its chips adds a tempo point there.
#[test]
fn a_double_click_on_the_tempo_band_adds_a_tempo_point() {
    let mut view = opened();
    let points = view.project().tempo.points().len();
    let (x, y, _, h) = view.anchor("band:tempo").expect("the tempo band");
    let at = (x + 600.0, y + h / 2.0);
    view.click(at).click(at);
    assert_eq!(view.project().tempo.points().len(), points + 1, "one tempo point added");
}

/// Every zoom and scroll is an action a script can send (`timeline.set_zoom`,
/// `scroll_to`, `scroll_tracks`, `set_rows`): each moves what's drawn as
/// the wheel would.
#[test]
fn every_zoom_and_scroll_is_an_action() {
    use timeline::TimelineAction::{ScrollTo, ScrollTracks, SetRows, SetZoom};
    let mut view = opened();
    let lane = format!("lane:{}", song::BASS.0);
    let height = |view: &Mounted| view.geometry().get(&lane).expect("the bass lane").rect.h;
    let before = height(&view);
    view.run(Edit::Timeline(SetRows { rows: 2.0 })).expect("the rows twice as tall");
    assert!(
        (height(&view) - (before - 1.0) * 2.0 - 1.0).abs() < 1.5,
        "twice as tall: {} from {before}",
        height(&view)
    );
    view.run(Edit::Timeline(SetZoom { zoom: 50.0 })).expect("zoomed out");
    assert_eq!(
        view.at(10.0, song::BASS).0 - view.at(0.0, song::BASS).0,
        500.0,
        "50 pixels a second"
    );
    view.run(Edit::Timeline(ScrollTo { at: 4.0 })).expect("scrolled across");
    view.run(Edit::Timeline(ScrollTracks { top: 100.0 })).expect("scrolled down");
    let visible = view.geometry().visible;
    assert_eq!((visible.x, visible.y), (200.0, 100.0), "4 s across at 50 px a second, 100 px down");
    assert!(
        view.run(Edit::Timeline(SetRows { rows: 20.0 })).is_err(),
        "out of range (past 16): refused"
    );
}

#[test]
fn a_drag_let_go_outside_the_window_ends_at_the_next_move() {
    let mut view = opened();
    let (from, to, past) = (view.at(1.0, song::BASS), view.at(3.0, song::BASS), view.at(4.0, song::BASS));
    view.hold(Modifiers::CONTROL).down(from).move_to(to, true);
    // Let go where the window didn't see it: the next move has no button held.
    view.move_to(past, false);
    let areas = view.timeline().presence.razor;
    assert_eq!(areas.len(), 1, "the razor area made, let go where the pointer came back: {areas:?}");
    let range = areas[0].range;
    // Moving on with nothing held changes nothing: the drag is over.
    let further = view.at(6.0, song::BASS);
    view.hold(Modifiers::empty()).move_to(further, false);
    assert_eq!(
        view.timeline().presence.razor.first().map(|area| area.range),
        Some(range),
        "nothing still held"
    );
}

/// Holding Ctrl over the lanes shows the razor's cursor, and letting it go
/// the one before again, without the pointer moving.
#[test]
fn holding_ctrl_shows_the_razor_cursor() {
    let mut view = opened();
    let cursor = |view: &Mounted| {
        ["default", "crosshair", "grab", "ew-resize", "text"]
            .into_iter()
            .find(|cursor| view.find("data-cursor", cursor).is_some())
            .expect("the lanes' cursor")
    };
    let at = view.at(30.0, song::BASS);
    // Clicked first: the view has the keys.
    view.click(at);
    view.move_to(at, false);
    assert_eq!(cursor(&view), "grab", "over the bass's item, the hand that moves it");
    assert_eq!(view.cursor(), "Grab", "and the window shows it");
    view.key_down("Control", Modifiers::CONTROL);
    assert_eq!(cursor(&view), "crosshair", "Ctrl held: the razor");
    view.hold(Modifiers::CONTROL).move_to((at.0 + 1.0, at.1), false);
    assert_eq!(view.cursor(), "Crosshair", "the window shows the razor's");
    view.key_up("Control", Modifiers::empty());
    assert_eq!(cursor(&view), "grab", "let go: the hand again");
}

/// A track dragged in the panel shows where it would land as it goes
/// (everyone's `drag.tracks` page, this person's own included), and the
/// line is gone once it's let go.
#[test]
fn a_track_dragged_in_the_panel_shows_where_it_would_land() {
    let mut view = opened();
    let from = tcp_control(&view, "Bass", "number");
    let (x, y, _, _) = tcp_row(&view, "Kick");
    view.move_to(from, false).down(from);
    for step in 1..=4 {
        let t = step as f32 / 4.0;
        view.move_to((from.0 + (x + 4.0 - from.0) * t, from.1 + (y + 4.0 - from.1) * t), true);
    }
    let gesture = view.gesture();
    assert!(
        matches!(gesture, Some(timeline::Gesture::Tracks { .. })),
        "where it would land, as the gesture: {gesture:?}"
    );
    view.up((x + 4.0, y + 4.0));
    assert_eq!(view.gesture(), None, "let go: gone");
}

/// The golden fixture (a band with a "Lights" track, its one lighting item
/// from 0 to the end) at the owner's display size.
fn lit() -> Mounted {
    Mounted::sized(
        View::Arrangement,
        view_fixtures::named("golden").expect("the golden fixture"),
        (5120, 1440),
    )
}

fn lighting_item(view: &Mounted) -> item::Item {
    let id = view_fixtures::lighting::lights_item(&view.project()).expect("the fixture's lighting item");
    view.project().items.get(id).cloned().expect("there")
}

/// A lighting item is moved as any item is: dragged along its lane, by the
/// same tool, one `MoveItem`.
#[test]
fn a_lighting_item_dragged_along_its_lane_moves() {
    let mut view = lit();
    let before = lighting_item(&view);
    let (x, y, w, h) = view.find_anchor("item", "kind", "lighting").expect("the lighting item");
    let from = (x + w.min(400.0) / 2.0, y + h / 2.0);
    view.drag(from, (from.0 + 200.0, from.1));
    let moved = view.applied().iter().any(|edit| match edit {
        Edit::Project(project::ProjectAction::Item(ItemAction::PlaceItem { id, copy: None, .. })) => *id == before.id,
        _ => false,
    });
    assert!(moved, "a move of the lighting item: {:?}", view.applied());
    let after = lighting_item(&view);
    assert!(after.position > before.position, "{} then {}", before.position, after.position);
    assert_eq!(after.length, before.length, "moved, not trimmed");
}

/// A lighting item's start dragged in trims it, as any item's: its content
/// stays where it was in time (its offset takes up the trim), so the show
/// plays on from where it was.
#[test]
fn a_lighting_items_start_dragged_trims_it_and_its_show_stays_put() {
    let mut view = lit();
    let before = lighting_item(&view);
    let (x, y, _, h) = view.find_anchor("item", "kind", "lighting").expect("the lighting item");
    let from = (x + 2.0, y + h / 2.0);
    view.drag(from, (from.0 + 160.0, from.1));
    let after = lighting_item(&view);
    assert!(
        after.position > before.position,
        "its start moved in: {} then {}",
        before.position,
        after.position
    );
    assert!((after.end() - before.end()).abs() < 1e-6, "its end stayed");
    assert!(
        (after.offset - (after.position - before.position)).abs() < 1e-6,
        "the trim is taken up by its offset: {}",
        after.offset
    );
}

/// The golden fixture's "Lights" track as it's drawn: the lighting item
/// by the FTS pack's `item.lighting` page, named by what it plays, its
/// clips as swatches on their lanes in their cues' and colours' own
/// colours, its fade drawn.
#[test]
fn a_lighting_track_looks_as_its_picture() {
    let mut view = Mounted::sized(
        View::Arrangement,
        view_fixtures::named("golden").expect("the golden fixture"),
        (1280, 1440),
    );
    headless_window::assert_pixels("lighting-track", view.pixels(), 0.01);
}

/// A picture of one colour, every tile made at once.
struct Magenta;

impl arrangement_canvas::Tiles for Magenta {
    fn key(&self) -> u64 {
        1
    }
    fn columns(&self) -> usize {
        256
    }
    fn tile(&self, _level: i32, _n: usize) -> Option<(peniko::ImageData, bool)> {
        let pixels: Vec<u8> = [255, 0, 255, 255].repeat(256 * 4);
        Some((
            peniko::ImageData {
                data: peniko::Blob::new(std::sync::Arc::new(pixels)),
                format: peniko::ImageFormat::Rgba8,
                alpha_type: peniko::ImageAlphaType::Alpha,
                width: 256,
                height: 4,
            },
            true,
        ))
    }
}

/// How much of the golden fixture's lighting item is magenta, drawn by
/// `view`: a share of its pixels.
fn magenta_in_lighting_item(view: &mut crate::Mounted) -> f64 {
    let (x, y, w, h) = view.find_anchor("item", "kind", "lighting").expect("the lighting item");
    let (width, height, pixels) = view.pixels();
    let (x0, y0) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let (x1, y1) = (((x + w) as u32).min(width), ((y + h) as u32).min(height));
    let (mut magenta, mut all) = (0usize, 0usize);
    for py in y0..y1 {
        for px in x0..x1 {
            let at = ((py * width + px) * 4) as usize;
            all += 1;
            magenta += usize::from(pixels[at] > 230 && pixels[at + 1] < 40 && pixels[at + 2] > 230);
        }
    }
    magenta as f64 / all.max(1) as f64
}

/// A lighting item with a picture (#1144) draws it in its swatches' slot,
/// the host's maker asked for it; without one, its swatches.
#[test]
fn a_lighting_items_picture_is_drawn_where_its_swatches_were() {
    let maker = timeline_view::ItemPictures(std::sync::Arc::new(|_, _, _| {
        Some(arrangement_canvas::Picture::Strip(std::sync::Arc::new(Magenta), Vec::new()))
    }));
    let mut pictured = Mounted::with_item_pictures(
        View::Arrangement,
        view_fixtures::named("golden").expect("the golden fixture"),
        (1280, 1440),
        maker,
    );
    let share = magenta_in_lighting_item(&mut pictured);
    assert!(share > 0.5, "the picture fills most of the item: {share}");
    let mut plain = Mounted::sized(
        View::Arrangement,
        view_fixtures::named("golden").expect("the golden fixture"),
        (1280, 1440),
    );
    assert_eq!(magenta_in_lighting_item(&mut plain), 0.0, "its swatches");
}

/// How many pixels inside `rect` differ between two pictures of the window.
pub(super) fn changed_in(before: &(u32, u32, Vec<u8>), after: &(u32, u32, Vec<u8>), (x, y, w, h): (f32, f32, f32, f32)) -> usize {
    let width = before.0;
    let (x0, y0) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let (x1, y1) = (((x + w) as u32).min(width), ((y + h) as u32).min(before.1));
    (y0..y1)
        .flat_map(|py| (x0..x1).map(move |px| ((py * width + px) * 4) as usize))
        .filter(|at| before.2[*at..*at + 4] != after.2[*at..*at + 4])
        .count()
}

/// A track's header has its meter (the pack's `meter` slot, painted by the
/// canvas over the row): the window's levels for that strip move it, and
/// nothing in the other rows; silence again puts it back as it was.
#[test]
fn a_tracks_header_meter_moves_with_its_levels_and_nothing_else_does() {
    use dioxus::prelude::WritableExt as _;
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (1280, 800));
    let (kick, bass) = (tcp_row(&view, "Kick"), tcp_row(&view, "Bass"));
    let silent = view.pixels();
    let loud = mixer::Levels {
        peak_left: 0.9,
        peak_right: 0.5,
        hold_left: 0.9,
        hold_right: 0.5,
        ..mixer::Levels::default()
    };
    view.with_bench(|bench| {
        let mut levels = bench.strip_levels;
        levels.set(vec![
            (mixer::StripId::Track(song::KICK), loud),
            (mixer::StripId::Track(song::BASS), mixer::Levels::default()),
        ]);
    });
    let playing = view.pixels();
    let moved = changed_in(&silent, &playing, kick);
    assert!(moved > 40, "the kick's meter is drawn: {moved} px moved");
    assert_eq!(changed_in(&silent, &playing, bass), 0, "the bass is silent: its row as it was");
    view.with_bench(|bench| {
        let mut levels = bench.strip_levels;
        levels.set(vec![
            (mixer::StripId::Track(song::KICK), mixer::Levels::default()),
            (mixer::StripId::Track(song::BASS), mixer::Levels::default()),
        ]);
    });
    assert_eq!(
        changed_in(&silent, &view.pixels(), kick),
        0,
        "silent again: the kick's row as it was"
    );
}

// ── an agent's pointer (`session point`): the mouse's functions ──────────

fn target(words: &str) -> timeline_view_model::pointing::Target {
    timeline_view_model::pointing::Target::parse(words).expect("reads")
}

fn window(at: (f64, f64)) -> timeline_view_model::pointing::Target {
    timeline_view_model::pointing::Target::Window { x: at.0, y: at.1 }
}

/// An agent's drag: pressed, moved in four steps from where it pressed, let go.
fn agent_drag(view: &mut Mounted, from: &str, to: &str, held: tool::Held) -> Vec<timeline_view_model::tools::Act> {
    use timeline_view::PointerInput;
    let pressed = view
        .point(PointerInput::Press {
            at: target(from),
            held,
            button: tool::Button::Left,
            clicks: 1,
        })
        .expect("pressed");
    let end = view.point(PointerInput::Place { at: target(to) }).expect("placed").at;
    let mut committed = pressed.committed;
    for at in timeline_view_model::pointing::path(pressed.at, end, 4) {
        committed.extend(view.point(PointerInput::Move { to: window(at), held }).expect("moved").committed);
    }
    committed.extend(view.point(PointerInput::Release { at: None, held }).expect("let go").committed);
    committed
}

#[test]
fn an_agents_drag_in_timeline_terms_commits_what_the_mouse_drag_does() {
    let mut view = opened();
    let committed = agent_drag(&mut view, "t=2,track=Bass", "t=5,track=Bass", tool::Held::default());
    let placed = Edit::Project(
        ItemAction::PlaceItem {
            id: song::BASS_INTRO,
            track: song::BASS,
            position: 3.0,
            copy: None,
        }
        .into(),
    );
    assert_eq!(view.applied().as_slice(), std::slice::from_ref(&placed), "the mouse's one action");
    assert_eq!(
        committed,
        [timeline_view_model::tools::Act::Edit(placed)],
        "and the pointer says so"
    );
    assert_eq!(position(&view, song::BASS_INTRO), Some(3.0));
}

/// The window's pixels inside a box.
fn pixels_in(view: &mut Mounted, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> Vec<u8> {
    let (width, _, pixels) = view.pixels();
    let (left, right, top, bottom) = (x0.min(x1) as u32, x0.max(x1) as u32, y0.min(y1) as u32, y0.max(y1) as u32);
    (top..bottom)
        .flat_map(|y| (left..right).map(move |x| ((y * width + x) * 4) as usize))
        .flat_map(|at| pixels[at..at + 4].to_vec())
        .collect()
}

#[test]
fn an_agents_marquee_is_drawn_while_it_goes_and_selects_as_the_mouses() {
    use timeline_view::PointerInput;
    let mut view = opened();
    let held = tool::Held::default();
    let pressed = view
        .point(PointerInput::Press {
            at: target("t=6,track=Guitars"),
            held,
            button: tool::Button::Left,
            clicks: 1,
        })
        .expect("pressed");
    let to = view
        .point(PointerInput::Place {
            at: target("t=1,track=Kick"),
        })
        .expect("placed")
        .at;
    let before = pixels_in(&mut view, pressed.at, to);
    for at in timeline_view_model::pointing::path(pressed.at, to, 4) {
        view.point(PointerInput::Move { to: window(at), held }).expect("moved");
    }
    // In the middle of it: a marquee, said to the others and drawn.
    assert!(
        matches!(view.gesture(), Some(timeline::Gesture::Marquee { .. })),
        "a marquee: {:?}",
        view.gesture()
    );
    let during = pixels_in(&mut view, pressed.at, to);
    let changed = before.chunks(4).zip(during.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(
        changed * 10 > before.len() / 4,
        "the marquee drawn over a tenth of its box at least: {changed} of {}",
        before.len() / 4
    );
    view.point(PointerInput::Release { at: None, held }).expect("let go");
    let selected = view.timeline().presence.items;
    for id in [110, 210, 501] {
        assert!(selected.contains(&item::ItemId(id)), "{id} is selected: {selected:?}");
    }
    assert!(view.gesture().is_none(), "and it's over");
}

#[test]
fn an_agents_ctrl_drag_makes_a_razor_area() {
    let mut view = opened();
    agent_drag(
        &mut view,
        "t=1,track=Bass",
        "t=3,track=Bass",
        tool::Held {
            ctrl: true,
            ..tool::Held::default()
        },
    );
    assert_eq!(
        view.timeline().presence.razor.len(),
        1,
        "one razor area: {:?}",
        view.timeline().presence.razor
    );
}

#[test]
fn an_agents_target_the_view_doesnt_draw_is_refused() {
    let mut view = opened();
    let press = timeline_view::PointerInput::Press {
        at: target("item:999999"),
        held: tool::Held::default(),
        button: tool::Button::Left,
        clicks: 1,
    };
    let refused = view.point(press).expect_err("refused");
    assert!(refused.0.contains("item:999999"), "{refused}");
    assert!(view.applied().is_empty());
}
