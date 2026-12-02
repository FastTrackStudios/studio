use item::{Item, ItemAction, ItemId};
use project::ProjectAction;
use tool::{Anchor, Axis, Rect, Value};
use track::{Track, TrackAction};

use super::*;

const GUITAR: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);
const RIFF: ItemId = ItemId(10);
/// 100 pixels a second; rows 70 tall.
const PPS: f64 = 100.0;

fn scene() -> SceneRef {
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack { track: Track::new(GUITAR, "Guitar") }.into(),
        TrackAction::AddTrack { track: Track::new(BASS, "Bass") }.into(),
        ItemAction::AddItem { item: Item::new(RIFF, GUITAR, "audio", 2.0, 4.0) }.into(),
    ];
    let project = ProjectState::default().apply_all(&actions).expect("builds");
    Rc::new(RefCell::new(Scene { project, pixels_per_second: PPS, ..Scene::default() }))
}

/// The geometry the view publishes for that scene: two lanes, the riff
/// with its edges (6 px inside), time across.
fn geometry() -> Geometry {
    let r = |x, y, w, h| Rect { x, y, w, h };
    Geometry {
        view: "arrangement".into(),
        anchors: vec![
            Anchor::new("lane:1", "lane", r(0.0, 0.0, 2000.0, 70.0)).with("track", Value::Num(1.0)),
            Anchor::new("lane:2", "lane", r(0.0, 70.0, 2000.0, 70.0)).with("track", Value::Num(2.0)),
            Anchor::new("item:10", "item", r(200.0, 1.0, 400.0, 67.0)).inside("lane:1"),
            Anchor::new("item:10@start", "item@start", r(200.0, 1.0, 6.0, 67.0)).inside("item:10"),
            Anchor::new("item:10@end", "item@end", r(594.0, 1.0, 6.0, 67.0)).inside("item:10"),
            Anchor::new("ruler", "ruler", r(0.0, -126.0, 2000.0, 26.0)),
        ],
        axes: vec![Axis { along: Along::X, unit: "seconds".into(), points: vec![(0.0, 0.0), (PPS, 1.0)] }],
        ..Geometry::default()
    }
}

fn commit(edits: Vec<Edit>) -> Out<Act> {
    Out::Commit(acts(edits))
}

fn press(at: Point, keys: tool::Held) -> Input {
    Input::Press { at, mark: None, anchors: Vec::new(), held: keys, button: tool::Button::Left, clicks: 1 }
}

#[test]
fn the_pointer_is_read_from_the_geometry() {
    let (at, take) = pointer_at(&geometry(), Point { x: 350.0, y: 105.0 });
    assert_eq!((at.seconds, at.track, at.across, take), (3.5, Some(BASS), 0.5, None));
}

#[test]
fn the_default_profile_is_the_bindings_in_their_priority() {
    let profile = profile(&Bindings::default());
    let first: Vec<&str> = profile.picks.iter().map(|pick| pick.over.as_str()).take(4).collect();
    assert_eq!(first, ["razor", "razor", "razor", "item@fade-in"], "razor areas first, then fade handles");
    let at = |x, y| Point { x, y };
    assert_eq!(profile.pick(&geometry(), at(400.0, 30.0), tool::Held::default()), Some(DRAG), "an item's body");
    assert_eq!(profile.pick(&geometry(), at(1000.0, 30.0), tool::Held::default()), Some(DRAG), "empty lane");
    assert_eq!(profile.pick(&geometry(), at(1000.0, 30.0), tool::Held { meta: true, ..tool::Held::default() }), None, "nothing bound to the Super key alone");
}

#[test]
fn a_drag_through_the_tool_commits_what_letting_go_asks_for_and_previews_on_the_way() {
    let scene = scene();
    let mut tool = Drag::new(scene.clone());
    let geometry = geometry();
    let none = tool::Held::default();
    assert_eq!(tool.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none)), Out::Nothing);
    let moving = tool.input(&geometry, &Input::Move { at: Point { x: 550.0, y: 105.0 }, held: none });
    let wanted = vec![Edit::Project(ItemAction::MoveItem { id: RIFF, track: BASS, position: 4.5 }.into())];
    assert_eq!(moving, Out::Preview { actions: acts(wanted.clone()), readout: None }, "what letting go here would do");
    assert!(matches!(scene.borrow().gesture, Some(Gesture::Item { track: BASS, .. })), "presence: the item on its way");
    assert_eq!(tool.input(&geometry, &Input::Release { at: Point { x: 550.0, y: 105.0 }, held: none }), commit(wanted));
    assert_eq!(scene.borrow().gesture, None, "let go: nothing on its way");
}

#[test]
fn a_press_let_go_on_the_spot_is_a_click_selecting_what_is_under_it() {
    let mut tool = Drag::new(scene());
    let geometry = geometry();
    let click = |tool: &mut Drag, at: Point, keys: tool::Held| {
        tool.input(&geometry, &press(at, keys));
        tool.input(&geometry, &Input::Release { at, held: keys })
    };
    let none = tool::Held::default();
    assert_eq!(click(&mut tool, Point { x: 300.0, y: 30.0 }, none), commit(vec![crate::gesture::select_item(Some(RIFF), false)]), "the riff, alone");
    assert_eq!(click(&mut tool, Point { x: 300.0, y: 30.0 }, tool::Held { ctrl: true, ..none }), commit(vec![crate::gesture::select_item(Some(RIFF), true)]), "ctrl adds it");
    assert_eq!(click(&mut tool, Point { x: 1000.0, y: 30.0 }, none), commit(vec![crate::gesture::select_item(None, false)]), "empty lane: nothing");
}

/// The drag, checked against the tool contract's promises.
struct DragRig(Drag);

impl tool_conformance::Rig for DragRig {
    type Tool = Drag;
    fn tool(&mut self) -> &mut Drag {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        geometry()
    }
    fn start(&self) -> Vec<Input> {
        vec![press(Point { x: 300.0, y: 30.0 }, tool::Held::default()), Input::Move { at: Point { x: 550.0, y: 105.0 }, held: tool::Held::default() }]
    }
    fn finish(&self) -> Input {
        Input::Release { at: Point { x: 550.0, y: 105.0 }, held: tool::Held::default() }
    }
}

fn drag_rig() -> DragRig {
    DragRig(Drag::new(scene()))
}

tool_conformance::suite!(drag_rig);

#[test]
fn the_ruler_seeks_on_a_click_and_selects_time_on_a_drag() {
    let scene = scene();
    let mut ruler = Ruler::new(scene);
    let geometry = geometry();
    let none = tool::Held::default();
    let on_ruler = |x: f64| Point { x, y: -110.0 };
    ruler.input(&geometry, &press(on_ruler(300.0), none));
    assert_eq!(ruler.input(&geometry, &Input::Release { at: on_ruler(300.0), held: none }), commit(vec![crate::gesture::seek(300.0, PPS as f32)]), "a click seeks");
    ruler.input(&geometry, &press(on_ruler(200.0), none));
    let range = crate::gesture::ruler_drag(200.0, 600.0, PPS as f32).expect("a stretch");
    assert_eq!(ruler.input(&geometry, &Input::Release { at: on_ruler(600.0), held: none }), commit(vec![range]), "a drag selects that time, and doesn't seek");
    assert_eq!(profile(&Bindings::default()).pick(&geometry, on_ruler(300.0), tool::Held { shift: true, ..none }), Some(RULER), "whatever keys are held");
}

#[test]
fn a_lanes_drag_let_go_over_the_ruler_is_dropped() {
    let mut tool = Drag::new(scene());
    let geometry = geometry();
    let none = tool::Held::default();
    tool.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none));
    assert_eq!(tool.input(&geometry, &Input::Release { at: Point { x: 550.0, y: -110.0 }, held: none }), Out::Nothing, "no move, no click");
}

struct RulerRig(Ruler);

impl tool_conformance::Rig for RulerRig {
    type Tool = Ruler;
    fn tool(&mut self) -> &mut Ruler {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        geometry()
    }
    fn start(&self) -> Vec<Input> {
        vec![press(Point { x: 200.0, y: -110.0 }, tool::Held::default()), Input::Move { at: Point { x: 600.0, y: -110.0 }, held: tool::Held::default() }]
    }
    fn finish(&self) -> Input {
        Input::Release { at: Point { x: 600.0, y: -110.0 }, held: tool::Held::default() }
    }
}

mod ruler_conformance {
    use super::*;

    fn ruler_rig() -> RulerRig {
        RulerRig(Ruler::new(scene()))
    }

    tool_conformance::suite!(ruler_rig);
}

#[test]
fn the_arrangements_own_tool_splits_on_s_zooms_and_scrolls_on_the_wheel_and_passes_presses() {
    let scene = scene();
    scene.borrow_mut().page_px = 600.0;
    scene.borrow_mut().timeline.view.zoom = PPS;
    let mut arrange = Arrange::new(scene.clone());
    let geometry = geometry();
    let none = tool::Held::default();
    let key = |name: &str, keys: tool::Held| Input::Key { name: name.into(), held: keys };
    assert_eq!(arrange.input(&geometry, &key("s", none)), commit(drag::split_selected(&scene.borrow().project, &scene.borrow().timeline)));
    assert_eq!(arrange.input(&geometry, &key("s", tool::Held { ctrl: true, ..none })), Out::Pass, "ctrl+s isn't the split");
    assert_eq!(arrange.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none)), Out::Pass, "a press is the profile's");
    let wheel = |lines: f64, keys: tool::Held| Input::Wheel { at: Point { x: 300.0, y: 30.0 }, lines, across: 0.0, held: keys };
    let view = scene.borrow().timeline.view.clone();
    assert_eq!(arrange.input(&geometry, &wheel(2.0, none)), commit(vec![crate::gesture::wheel(&view, crate::gesture::WheelBy::Notches(2.0), 600.0, false)]), "the tracks scroll");
    assert_eq!(arrange.input(&geometry, &wheel(-1.0, tool::Held { ctrl: true, ..none })), commit(vec![drag::zoom_around(&view, 1.25, 3.0)]), "ctrl: zoom about the time under the pointer");
    assert_eq!(arrange.input(&geometry, &wheel(-1.0, tool::Held { alt: true, ..none })), Out::Commit(vec![Act::Rows(1.1)]), "alt: the rows' height");
}
