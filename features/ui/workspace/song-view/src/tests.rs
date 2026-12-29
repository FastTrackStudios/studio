use dock_model::dockspace::{Dockspace, Place, Rect, Share, Shown, Side, Zone};
use timeline::{Range, Timeline};
use track::TrackId;

use super::*;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const KEYS: TrackId = TrackId(3);
const CHOIR: TrackId = TrackId(4);

const WINDOW: (f32, f32) = (1600.0, 1000.0);

/// A song's window as it was left: zoomed in, the drums open, the keys
/// shut, the kick's takes shown and the kick selected.
fn left() -> Timeline {
    let mut timeline = Timeline::default();
    let view = &mut timeline.view;
    (view.zoom, view.scroll, view.top, view.rows) = (120.0, 31.5, 640.0, 1.5);
    view.folded = vec![KEYS];
    view.heights = vec![(KICK, 90)];
    view.lanes_shown = vec![KICK];
    (view.automation, view.master) = (true, Some(true));
    let presence = &mut timeline.presence;
    presence.tracks = vec![KICK];
    presence.items = vec![item::ItemId(9)];
    presence.edit_cursor = 42.0;
    presence.time_selection = Some(Range { start: 40.0, end: 44.0 });
    timeline
}

/// The same song just opened: its folders shut, fitted across.
fn opened() -> Timeline {
    let mut timeline = Timeline::default();
    (timeline.view.zoom, timeline.view.scroll) = (4.0, 0.0);
    timeline.view.folded = vec![DRUMS, KEYS];
    timeline
}

fn kept(timeline: &Timeline) -> SongView {
    let view = SongView::new(vec![1, 2, 3], Arrangement::of(timeline, true, [KEYS, DRUMS]), None);
    SongView::read(&view.text().expect("a view is written")).expect("and read")
}

#[test]
fn a_song_opened_again_looks_as_it_was_left() {
    let mut now = opened();
    kept(&left()).arrangement.put_on(&mut now);
    let mut want = left();
    want.presence.items.clear();
    assert_eq!(now, want, "all of it but the items selected, which a Delete would take unseen");
}

#[test]
fn a_folder_that_came_since_opens_as_it_always_did() {
    let mut now = opened();
    now.view.folded.push(CHOIR);
    kept(&left()).arrangement.put_on(&mut now);
    assert_eq!(now.view.folded, [CHOIR, KEYS], "the new one shut, the drums open, the keys shut");
}

/// The whole song fitted to one window isn't the whole song in another.
#[test]
fn a_view_no_hand_moved_is_fitted_again() {
    let mut now = opened();
    let view = SongView::new(vec![1], Arrangement::of(&left(), false, []), None);
    view.arrangement.put_on(&mut now);
    assert_eq!((now.view.zoom, now.view.scroll), (4.0, 0.0), "left to the window's fit");
    assert_eq!((now.view.top, now.view.rows), (640.0, 1.5));
}

#[test]
fn what_changed_is_seen_and_what_did_not_is_not() {
    let timeline = left();
    let arrangement = Arrangement::of(&timeline, true, [DRUMS, KEYS]);
    assert!(arrangement.is_of(&timeline, true, 2));
    assert!(!arrangement.is_of(&timeline, false, 2), "fitted again");
    assert!(!arrangement.is_of(&timeline, true, 3), "a folder came");
    let changes: [fn(&mut Timeline); 9] = [
        |t| t.view.zoom += 1.0,
        |t| t.view.scroll += 1.0,
        |t| t.view.top += 1.0,
        |t| t.view.rows += 0.1,
        |t| t.view.folded.clear(),
        |t| t.view.heights.clear(),
        |t| t.view.lanes_shown.clear(),
        |t| t.presence.tracks.clear(),
        |t| t.presence.edit_cursor += 1.0,
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let mut changed = timeline.clone();
        change(&mut changed);
        assert!(!arrangement.is_of(&changed, true, 2), "change {n}");
    }
    let mut elsewhere = timeline.clone();
    elsewhere.presence.items.clear();
    assert!(arrangement.is_of(&elsewhere, true, 2), "the items selected aren't kept");
}

/// Half a file, another program's, a later version's, numbers no window
/// could show: the song opens as one never opened here.
#[test]
fn a_file_that_makes_no_sense_is_no_view() {
    fn looped(v: &mut serde_json::Value, start: f64, end: f64) {
        v["looped"] = serde_json::json!({"start": start, "end": end, "on": true});
    }
    let text = kept(&left()).text().unwrap();
    assert!(SongView::read(&text).is_some());
    for cut in [0, 1, text.len() / 2, text.len() - 1] {
        assert_eq!(SongView::read(&text[..cut]), None, "cut at {cut}");
    }
    assert_eq!(SongView::read(b"[1,2,3]"), None);
    assert_eq!(SongView::read(&vec![b' '; AT_MOST + 1]), None);
    let says = |change: fn(&mut serde_json::Value)| {
        let mut value: serde_json::Value = serde_json::from_slice(&text).unwrap();
        change(&mut value);
        SongView::read(value.to_string().as_bytes())
    };
    assert_eq!(says(|v| v["format"] = 2.into()), None);
    assert_eq!(says(|v| v["held"] = serde_json::json!([])), None);
    assert_eq!(says(|v| v["seconds"] = (-1.0).into()), None);
    let chorus = Some(Some(crate::Looped {
        start: 80.0,
        end: 100.0,
        on: true,
    }));
    assert_eq!(says(|v| looped(v, 80.0, 100.0)).map(|view| view.looped), chorus);
    assert_eq!(says(|v| looped(v, 100.0, 80.0)), None, "a loop that ends before it starts");
    assert_eq!(says(|v| looped(v, -1.0, 80.0)), None);
    assert_eq!(says(|v| v["arrangement"]["across"]["zoom"] = 0.0.into()), None);
    assert_eq!(says(|v| v["arrangement"]["across"]["zoom"] = serde_json::Value::Null), None);
    assert_eq!(says(|v| v["arrangement"]["rows"] = 1e9.into()), None);
    assert_eq!(says(|v| v["arrangement"]["top"] = (-3.0).into()), None);
    assert_eq!(
        says(|v| v["arrangement"]["time_selection"]["end"] = 1.0.into()),
        None,
        "a stretch that ends before it starts"
    );
    assert!(
        says(|v| v["later"] = true.into()).is_some(),
        "more than this version knows is no harm"
    );
}

#[test]
fn each_folder_has_a_file_of_its_own() {
    let name = |path: &str| file_name(std::path::Path::new(path));
    assert_eq!(name("/songs/River"), name("/songs/River"));
    assert_ne!(name("/songs/River"), name("/songs/Shore"));
    assert!(name("/songs/River").ends_with(".json"));
}

/// The Session's own screen: the arrangement, the editor and the mixer in
/// one group along the bottom, shut.
fn made() -> Dockspace {
    let mut space = Dockspace::empty();
    space.open("arrangement", Place::Center).unwrap();
    space.open("midi editor", Place::Edge(Side::Bottom)).unwrap();
    space.open("mixer", Place::Edge(Side::Bottom)).unwrap();
    space.set_edge_size(Side::Bottom, 340.0);
    space.set_shown(Side::Bottom, Shown::Hidden);
    space
}

/// [`made`] with the mixer open and higher, and an effect's window.
fn mixing() -> Dockspace {
    let mut space = made();
    let mixer = space.of_kind("mixer").next().unwrap().id;
    space.activate(mixer).unwrap();
    space.set_shown(Side::Bottom, Shown::Open);
    space.set_edge_size(Side::Bottom, 512.0);
    let effect = space.open("effect", Place::Float(Rect::new(900.0, 80.0, 480.0, 360.0))).unwrap();
    space.panel_mut(effect).unwrap().state = "77".into();
    space
}

fn put_back(now: &Dockspace, on: &Dockspace, window: (f32, f32)) -> Option<Dockspace> {
    let panels = Panels::of("Session", &made(), now, &[77]).expect("a layout is written");
    let view = SongView::new(vec![1], Arrangement::of(&left(), true, []), Some(panels));
    let view = SongView::read(&view.text().unwrap()).unwrap();
    view.panels.unwrap().layout(on, |_| true, window)
}

#[test]
fn the_mixer_is_open_and_as_high_and_the_effects_window_where_it_was() {
    let now = mixing();
    assert_eq!(put_back(&now, &made(), WINDOW), Some(now));
}

#[test]
fn an_effect_the_song_no_longer_has_has_no_window() {
    let panels = Panels::of("Session", &made(), &mixing(), &[]).unwrap();
    let back = panels.layout(&made(), |panel| panel.state != "77", WINDOW).unwrap();
    assert!(back.floats.is_empty());
    let bottom = &back.edges.bottom;
    assert_eq!((bottom.size, bottom.shown), (512.0, Shown::Open), "the mixer all the same");
}

/// An update that makes the screen of other panels: its layout is shown,
/// or a panel it brought would never be seen. A new size alone is nothing.
#[test]
fn a_screen_made_of_other_panels_now_is_shown_as_it_is_made() {
    let mut more = made();
    more.open("fx-row", Place::Edge(Side::Bottom)).unwrap();
    assert_eq!(put_back(&mixing(), &more, WINDOW), None);
    let mut beside = made();
    let (_, stack) = beside.locate(beside.of_kind("arrangement").next().unwrap().id).unwrap();
    beside
        .open("mixer", Place::Stack(stack, Zone::Split(Side::Right, Share::Second(1070.0))))
        .unwrap();
    assert_eq!(
        put_back(&mixing(), &beside, WINDOW),
        None,
        "an ultrawide's mixer beside the arrangement"
    );
    let mut higher = made();
    higher.set_edge_size(Side::Bottom, 400.0);
    assert!(put_back(&mixing(), &higher, WINDOW).is_some());
}

/// Left on the studio's big screen, opened on a laptop.
#[test]
fn on_a_smaller_screen_everything_is_within_reach() {
    let mut now = mixing();
    now.set_edge_size(Side::Bottom, 1200.0);
    now.floats[0].bounds = Rect::new(4200.0, 1300.0, 900.0, 700.0);
    let back = put_back(&now, &made(), (1280.0, 720.0)).unwrap();
    assert_eq!(back.edges.bottom.size, 560.0, "the arrangement keeps its room");
    let bounds = back.floats[0].bounds;
    assert!(bounds.x >= 0.0 && bounds.x + bounds.w <= 1280.0, "{bounds:?}");
    assert!(bounds.y >= 0.0 && bounds.y + bounds.h <= 720.0, "{bounds:?}");
}

/// What was written before windows were told apart says nothing of a hand.
#[test]
fn what_a_hand_did_to_an_effects_window_is_kept() {
    let mut panels = Panels::of("Session", &made(), &mixing(), &[]).unwrap();
    let by_hand = ByHand {
        placed: vec![77],
        sized: Vec::new(),
    };
    panels.by_hand = Some(by_hand.clone());
    let mut value = serde_json::to_value(&panels).unwrap();
    let read = |value| serde_json::from_value::<Panels>(value).unwrap().by_hand;
    assert_eq!(read(value.clone()), Some(by_hand));
    value.as_object_mut().unwrap().remove("by_hand");
    assert_eq!(read(value), None);
}

/// An effect's window wider than the whole window: as wide as fits, and
/// less high too, or its face had empty bands above and under it.
#[test]
fn an_effects_window_too_big_keeps_its_shape() {
    let mut now = mixing();
    now.floats[0].bounds = Rect::new(160.0, 12.0, 1120.0, 760.0);
    let bounds = put_back(&now, &made(), (788.0, 900.0)).unwrap().floats[0].bounds;
    assert_eq!((bounds.x, bounds.w), (6.0, 776.0));
    assert!((bounds.w / bounds.h - 1120.0 / 760.0).abs() < 0.01, "{bounds:?}");
}

#[test]
fn a_layout_that_makes_no_sense_is_none() {
    let mut value = serde_json::to_value(Panels::of("Session", &made(), &mixing(), &[]).unwrap()).unwrap();
    value["layout"] = serde_json::json!({ "center": 7 });
    let panels: Panels = serde_json::from_value(value).unwrap();
    assert_eq!(panels.layout(&made(), |_| true, WINDOW), None);
    let nothing = Panels::of("Session", &made(), &Dockspace::empty(), &[]).unwrap();
    assert_eq!(nothing.layout(&made(), |_| true, WINDOW), None, "no arrangement in it");
}
