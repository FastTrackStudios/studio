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
        TrackAction::AddTrack {
            track: Track::new(GUITAR, "Guitar"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
        ItemAction::AddItem {
            item: Item::new(RIFF, GUITAR, "audio", 2.0, 4.0),
        }
        .into(),
    ];
    let project = ProjectState::default().apply_all(&actions).expect("builds");
    Rc::new(RefCell::new(Scene {
        project,
        pixels_per_second: PPS,
        ..Scene::default()
    }))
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
        axes: vec![Axis {
            along: Along::X,
            unit: "seconds".into(),
            points: vec![(0.0, 0.0), (PPS, 1.0)],
        }],
        ..Geometry::default()
    }
}

fn commit(edits: Vec<Edit>) -> Out<Act> {
    Out::Commit(acts(edits))
}

fn press(at: Point, keys: tool::Held) -> Input {
    Input::Press {
        at,
        mark: None,
        anchors: Vec::new(),
        held: keys,
        button: tool::Button::Left,
        clicks: 1,
    }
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
    assert_eq!(
        first,
        ["razor", "razor", "razor", "item@fade-in"],
        "razor areas first, then fade handles"
    );
    let at = |x, y| Point { x, y };
    assert_eq!(
        profile.pick(&geometry(), at(400.0, 30.0), tool::Held::default()),
        Some(DRAG),
        "an item's body"
    );
    assert_eq!(
        profile.pick(&geometry(), at(1000.0, 30.0), tool::Held::default()),
        Some(DRAG),
        "empty lane"
    );
    assert_eq!(
        profile.pick(
            &geometry(),
            at(1000.0, 30.0),
            tool::Held {
                meta: true,
                ..tool::Held::default()
            }
        ),
        None,
        "nothing bound to the Super key alone"
    );
}

#[test]
fn a_drag_through_the_tool_commits_what_letting_go_asks_for_and_previews_on_the_way() {
    let scene = scene();
    let mut tool = Drag::new(scene.clone());
    let geometry = geometry();
    let none = tool::Held::default();
    assert_eq!(tool.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none)), Out::Nothing);
    let moving = tool.input(
        &geometry,
        &Input::Move {
            at: Point { x: 550.0, y: 105.0 },
            held: none,
        },
    );
    let wanted = vec![Edit::Project(
        ItemAction::PlaceItem {
            id: RIFF,
            track: BASS,
            position: 4.5,
            copy: None,
        }
        .into(),
    )];
    assert_eq!(
        moving,
        Out::Preview {
            actions: acts(wanted.clone()),
            readout: None
        },
        "what letting go here would do"
    );
    assert!(
        matches!(scene.borrow().gesture, Some(Gesture::Item { track: BASS, .. })),
        "presence: the item on its way"
    );
    assert_eq!(
        tool.input(
            &geometry,
            &Input::Release {
                at: Point { x: 550.0, y: 105.0 },
                held: none
            }
        ),
        commit(wanted)
    );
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
    assert_eq!(
        click(&mut tool, Point { x: 300.0, y: 30.0 }, none),
        commit(vec![crate::gesture::select_item(Some(RIFF), false)]),
        "the riff, alone"
    );
    assert_eq!(
        click(&mut tool, Point { x: 300.0, y: 30.0 }, tool::Held { ctrl: true, ..none }),
        commit(vec![crate::gesture::select_item(Some(RIFF), true)]),
        "ctrl adds it"
    );
    assert_eq!(
        click(&mut tool, Point { x: 1000.0, y: 30.0 }, none),
        commit(vec![crate::gesture::select_item(None, false)]),
        "empty lane: nothing"
    );
}

/// The grid is on and the riff off it: only a drag takes it to a line.
#[test]
fn a_click_moves_and_trims_nothing_however_the_hand_shakes() {
    let scene = scene();
    {
        let mut scene = scene.borrow_mut();
        let off = ItemAction::PlaceItem {
            id: RIFF,
            track: GUITAR,
            position: 2.3,
            copy: None,
        };
        scene.project = scene.project.apply_all(&[off.into()]).expect("places");
        scene.timeline.view.snap = true;
        scene.timeline.view.grid = timeline::Grid::Bar;
    }
    let (geometry, none) = (geometry(), tool::Held::default());
    let picked = commit(vec![crate::gesture::select_item(Some(RIFF), false)]);
    for x in [300.0, 202.0, 597.0] {
        let mut tool = Drag::new(scene.clone());
        tool.input(&geometry, &press(Point { x, y: 30.0 }, none));
        assert_eq!(
            tool.input(
                &geometry,
                &Input::Move {
                    at: Point { x: x + 2.0, y: 31.0 },
                    held: none
                }
            ),
            Out::Nothing,
            "{x}"
        );
        assert!(scene.borrow().gesture.is_none(), "{x}");
        assert_eq!(
            tool.input(
                &geometry,
                &Input::Release {
                    at: Point { x: x + 1.0, y: 30.0 },
                    held: none
                }
            ),
            picked,
            "{x}"
        );
    }
    let mut tool = Drag::new(scene);
    tool.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none));
    tool.input(
        &geometry,
        &Input::Move {
            at: Point { x: 400.0, y: 30.0 },
            held: none,
        },
    );
    let back = tool.input(
        &geometry,
        &Input::Release {
            at: Point { x: 301.0, y: 30.0 },
            held: none,
        },
    );
    assert_ne!(back, picked, "a drag that comes back is still one");
}

/// The grid at bars (2 s), and the riff from 2.3 s to 6.3 s, off it.
fn off_the_grid() -> SceneRef {
    let scene = scene();
    {
        let mut scene = scene.borrow_mut();
        let off = ItemAction::MoveItem {
            id: RIFF,
            track: GUITAR,
            position: 2.3,
        };
        scene.project = scene.project.apply(&off.into()).expect("moves");
        scene.timeline.view.snap = true;
        scene.timeline.view.grid = timeline::Grid::Bar;
    }
    scene
}

/// What a drag from `from` to `to` says it would do on the way, and does.
fn dragged(scene: &SceneRef, (from, to): (f64, f64), keys: tool::Held) -> (Vec<Act>, Vec<Act>) {
    let (geometry, mut tool) = (geometry(), Drag::new(scene.clone()));
    let on = |x| Point { x, y: 30.0 };
    tool.input(&geometry, &press(on(from), keys));
    let Out::Preview { actions: going, .. } = tool.input(&geometry, &Input::Move { at: on(to), held: keys }) else {
        panic!("drawn on the way")
    };
    match tool.input(&geometry, &Input::Release { at: on(to), held: keys }) {
        Out::Commit(done) => (going, done),
        other => panic!("done: {other:?}"),
    }
}

/// Its own end, 4 pixels off, isn't an edge to snap to.
#[test]
fn an_edge_alt_dragged_a_little_stretches_to_the_grid() {
    let alt = tool::Held {
        alt: true,
        ..tool::Held::default()
    };
    let (going, done) = dragged(&off_the_grid(), (597.0, 626.0), alt);
    assert_eq!(going, done);
    let rate = done.iter().find_map(|act| match act {
        Act::Edit(Edit::Together(actions)) => actions.iter().find_map(|action| match action {
            ProjectAction::Item(ItemAction::SetRate { rate, .. }) => Some(*rate),
            _ => None,
        }),
        Act::Edit(Edit::Project(ProjectAction::Item(ItemAction::SetRate { rate, .. }))) => Some(*rate),
        _ => None,
    });
    let rate = rate.unwrap_or_else(|| panic!("stretched: {done:?}"));
    assert!((rate - 4.0 / 3.7).abs() < 1e-9, "its end at 6 s: {rate}");
}

#[test]
fn a_note_pulled_goes_where_its_drawn_going_the_grid_on_or_not() {
    let shift = tool::Held {
        shift: true,
        ..tool::Held::default()
    };
    let (going, done) = dragged(&off_the_grid(), (400.0, 408.0), shift);
    assert_eq!(going, done);
    let [Act::Edit(Edit::Together(actions))] = &done[..] else {
        panic!("one step: {done:?}")
    };
    // The riff starts at 2.3 s: the note there at 4 s goes to 4.08 s.
    let pulled = actions.iter().any(|action| {
        matches!(action, ProjectAction::Item(ItemAction::AddStretchMarker { marker, .. })
            if (marker.position - 1.78).abs() < 1e-9 && (marker.source - 1.7).abs() < 1e-9)
    });
    assert!(pulled, "8 pixels on, not to the grid: {actions:?}");
}

#[test]
fn a_plain_click_lets_go_of_the_razor_and_an_adding_one_keeps_it() {
    let scene = scene();
    scene.borrow_mut().timeline.presence.razor = vec![timeline::RazorArea {
        track: BASS,
        range: timeline::Range { start: 1.0, end: 2.0 },
    }];
    let (geometry, at) = (geometry(), Point { x: 300.0, y: 30.0 });
    let click = |keys: tool::Held| {
        let mut tool = Drag::new(scene.clone());
        tool.input(&geometry, &press(at, keys));
        tool.input(&geometry, &Input::Release { at, held: keys })
    };
    let none = tool::Held::default();
    let riff = |add| crate::gesture::select_item(Some(RIFF), add);
    assert_eq!(click(none), commit(vec![riff(false), timeline::TimelineAction::ClearRazor.into()]));
    assert_eq!(click(tool::Held { ctrl: true, ..none }), commit(vec![riff(true)]));
}

#[test]
fn a_razor_area_dragged_where_it_cant_go_stays() {
    let scene = scene();
    scene.borrow_mut().timeline.presence.razor = vec![timeline::RazorArea {
        track: GUITAR,
        range: timeline::Range { start: 0.0, end: 2.0 },
    }];
    let (mut geometry, held) = (geometry(), tool::Held::default());
    let area = Rect {
        x: 0.0,
        y: 0.0,
        w: 200.0,
        h: 70.0,
    };
    geometry.anchors.push(Anchor::new("razor:0", "razor", area).inside("lane:1"));
    let mut tool = Drag::new(scene.clone());
    tool.input(&geometry, &press(Point { x: 100.0, y: 30.0 }, held));
    let at = Point { x: 40.0, y: 30.0 };
    tool.input(&geometry, &Input::Move { at, held });
    assert_eq!(scene.borrow().gesture, None, "drawn where it is");
    assert_eq!(tool.input(&geometry, &Input::Release { at, held }), Out::Nothing);
}

#[test]
fn a_click_on_a_take_chooses_it_even_off_the_grid_and_a_hair_from_the_press() {
    use comping::{CompingAction, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    const TAKE: LaneId = LaneId(1);
    let add = LaneAction {
        owner: Owner::Track(GUITAR),
        action: CompingAction::AddLane {
            lane: Lane::new(TAKE, "Take 1"),
            at: None,
        },
    };
    let item = Item {
        lane: Some(TAKE),
        ..Item::new(ItemId(20), GUITAR, "audio", 2.0, 4.0)
    };
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(GUITAR, "Guitar"),
        }
        .into(),
        add.into(),
        ItemAction::AddItem { item }.into(),
    ];
    let project = ProjectState::default().apply_all(&actions).expect("builds");
    let r = |x, y, w, h| Rect { x, y, w, h };
    let geometry = Geometry {
        anchors: vec![
            Anchor::new("lane:1", "lane", r(0.0, 0.0, 2000.0, 70.0)).with("track", Value::Num(1.0)),
            Anchor::new("take-lane:1:1", "take-lane", r(0.0, 0.0, 2000.0, 70.0))
                .with("lane", Value::Num(1.0))
                .inside("lane:1"),
        ],
        ..geometry()
    };
    let from = 3.37;
    let at = PointerAt {
        seconds: from,
        track: Some(GUITAR),
        across: 0.5,
    };
    let swipe = Grab::Swipe {
        track: GUITAR,
        comp: drag::swipe_comp(&project, GUITAR),
        lane: TAKE,
        from,
    };
    let chosen = drag::release(&project, &Timeline::default(), swipe, at, Held::NONE, &Bindings::default());
    assert!(!chosen.is_empty());

    let mut tool = Drag::new(Rc::new(RefCell::new(Scene {
        project,
        pixels_per_second: PPS,
        ..Scene::default()
    })));
    let none = tool::Held::default();
    tool.input(&geometry, &press(Point { x: 337.0, y: 35.0 }, none));
    assert_eq!(
        tool.input(
            &geometry,
            &Input::Release {
                at: Point { x: 338.0, y: 35.0 },
                held: none
            }
        ),
        commit(chosen)
    );

    tool.input(&geometry, &press(Point { x: 337.0, y: 35.0 }, none));
    let to = Point { x: 405.0, y: 35.0 };
    let preview = tool.input(&geometry, &Input::Move { at: to, held: none });
    assert!(matches!(preview,Out::Preview { actions,.. } if actions.is_empty()));
    assert!(matches!(tool.scene.borrow().gesture, Some(Gesture::Swipe { track: GUITAR, .. })));
    let release = tool.input(&geometry, &Input::Release { at: to, held: none });
    assert!(matches!(release, Out::Commit(actions) if !actions.is_empty()));
}

#[test]
fn a_click_on_a_shut_folders_span_selects_the_items_it_was_made_from() {
    // Guitar a shut folder holding Bass: its lane draws the bass's two
    // items, which touch, as one span (`Guitar 1`).
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(GUITAR, "Guitar"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track {
                parent: Some(GUITAR),
                ..Track::new(BASS, "Bass")
            },
        }
        .into(),
        ItemAction::AddItem {
            item: Item::new(ItemId(20), BASS, "audio", 2.0, 2.0),
        }
        .into(),
        ItemAction::AddItem {
            item: Item::new(ItemId(21), BASS, "audio", 4.0, 2.0),
        }
        .into(),
    ];
    let mut scene = Scene {
        project: ProjectState::default().apply_all(&actions).expect("builds"),
        pixels_per_second: PPS,
        ..Scene::default()
    };
    scene.timeline.view.folded = vec![GUITAR];
    let mut tool = Drag::new(Rc::new(RefCell::new(scene)));
    let r = |x, y, w, h| Rect { x, y, w, h };
    let geometry = Geometry {
        view: "arrangement".into(),
        anchors: vec![
            Anchor::new("lane:1", "lane", r(0.0, 0.0, 2000.0, 70.0)).with("track", Value::Num(1.0)),
            Anchor::new("item:folded:1:1", "item", r(200.0, 1.0, 400.0, 67.0)).inside("lane:1"),
        ],
        axes: vec![Axis {
            along: Along::X,
            unit: "seconds".into(),
            points: vec![(0.0, 0.0), (PPS, 1.0)],
        }],
        ..Geometry::default()
    };
    let at = Point { x: 400.0, y: 30.0 };
    let none = tool::Held::default();
    tool.input(&geometry, &press(at, none));
    let both = vec![ItemId(20), ItemId(21)];
    let wanted = timeline::TimelineAction::SelectItems {
        items: both,
        how: timeline::Pick::Only,
    };
    assert_eq!(
        tool.input(&geometry, &Input::Release { at, held: none }),
        commit(vec![wanted.into()])
    );
    // A fresh drag, without applying the selection above.
    tool.input(&geometry, &press(at, none));
    let Out::Commit(actions) = tool.input(
        &geometry,
        &Input::Release {
            at: Point { x: 500.0, y: 30.0 },
            held: none,
        },
    ) else {
        panic!("a folded drag should commit");
    };
    let [Act::Edit(Edit::Together(changes))] = actions.as_slice() else {
        panic!("{actions:?}")
    };
    let after = tool.scene.borrow().project.apply_all(changes).unwrap();
    for (id, start) in [(20, 3.0), (21, 5.0)] {
        let item = after.items.get(ItemId(id)).unwrap();
        assert_eq!((item.track, item.position), (BASS, start));
    }
}

/// A kit's track cut in slices `long` seconds each, crossfaded over a fifth
/// of one, `shut` in its folder or not.
fn sliced(long: f64, shut: bool) -> (SceneRef, Geometry) {
    let slices = (0..40u32).map(|n| Item::new(ItemId(20 + u64::from(n)), BASS, "audio", 2.0 + f64::from(n) * long, long * 1.2));
    let actions: Vec<ProjectAction> = [
        TrackAction::AddTrack {
            track: Track::new(GUITAR, "Kit"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track {
                parent: Some(GUITAR),
                ..Track::new(BASS, "Snare")
            },
        }
        .into(),
    ]
    .into_iter()
    .chain(slices.map(|item| ItemAction::AddItem { item }.into()))
    .collect();
    let mut scene = Scene {
        project: ProjectState::default().apply_all(&actions).expect("builds"),
        pixels_per_second: PPS,
        ..Scene::default()
    };
    scene.timeline.presence.items = (0..40).map(|n| ItemId(20 + n)).collect();
    let r = |x, w| Rect { x, y: 1.0, w, h: 67.0 };
    let mut anchors = vec![Anchor::new("lane", "lane", r(0.0, 9000.0)).with("track", Value::Num(if shut { 1.0 } else { 2.0 }))];
    if shut {
        scene.timeline.view.folded = vec![GUITAR];
        anchors.push(Anchor::new("item:folded:1:1", "item", r(200.0, 40.2 * long * PPS)).inside("lane"));
    } else {
        for item in scene.project.items.on(BASS) {
            let (id, x, w) = (
                format!("item:{}", item.id.0),
                item.position * PPS,
                (item.end() - item.position) * PPS,
            );
            anchors.push(Anchor::new(id.clone(), "item", r(x, w)).inside("lane"));
            for (edge, x) in [("start", x), ("end", x + w - 6.0)] {
                anchors.push(Anchor::new(format!("{id}@{edge}"), format!("item@{edge}"), r(x, 6.0)).inside(id.clone()));
            }
        }
    }
    let geometry = Geometry {
        view: "arrangement".into(),
        anchors,
        axes: vec![Axis {
            along: Along::X,
            unit: "seconds".into(),
            points: vec![(0.0, 0.0), (PPS, 1.0)],
        }],
        ..Geometry::default()
    };
    (Rc::new(RefCell::new(scene)), geometry)
}

/// How many of the presses along the kit take hold of the whole of it, to
/// move it, and how many do anything else.
fn moved_of(long: f64, shut: bool) -> (usize, usize) {
    let (scene, geometry) = sliced(long, shut);
    let taken = (0..30).map(|n| {
        let at = Point {
            x: 200.0 + long * PPS * (3.0 + f64::from(n) * 1.1),
            y: 40.0,
        };
        let scene = scene.borrow();
        let grab = super::folded_grab(&scene, &geometry, at, crate::bindings::Held::NONE)
            .map(|(grab, _)| grab)
            .or_else(|| super::taken(&scene, &geometry, at, crate::bindings::Held::NONE));
        matches!(grab, Some(Grab::Move { .. }))
    });
    let moved = taken.filter(|moved| *moved).count();
    (moved, 30 - moved)
}

#[test]
fn a_cut_up_kit_is_moved_wherever_its_pressed_with_the_song_in_view() {
    for shut in [true, false] {
        // Slices under a pixel wide, and of 8.
        assert_eq!(moved_of(0.005, shut), (30, 0), "shut {shut}");
        assert_eq!(moved_of(0.08, shut), (30, 0), "shut {shut}");
    }
    // Closer, a slice has a middle to move by and edges to take.
    for long in [0.2, 1.0] {
        let (moved, edges) = moved_of(long, true);
        assert!(moved >= 8 && edges >= 4, "{long}: {moved} moved, {edges} edges");
    }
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
        vec![
            press(Point { x: 300.0, y: 30.0 }, tool::Held::default()),
            Input::Move {
                at: Point { x: 550.0, y: 105.0 },
                held: tool::Held::default(),
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 550.0, y: 105.0 },
            held: tool::Held::default(),
        }
    }
}

fn drag_rig() -> DragRig {
    DragRig(Drag::new(scene()))
}

tool_conformance::suite!(drag_rig);

#[test]
fn the_ruler_seeks_on_a_click_and_selects_time_on_a_drag() {
    let scene = scene();
    let mut ruler = Ruler::new(scene.clone());
    let geometry = geometry();
    let none = tool::Held::default();
    let on_ruler = |x: f64| Point { x, y: -110.0 };
    ruler.input(&geometry, &press(on_ruler(300.0), none));
    assert_eq!(
        ruler.input(
            &geometry,
            &Input::Release {
                at: on_ruler(300.0),
                held: none
            }
        ),
        commit(crate::gesture::seek(300.0, PPS)),
        "a click seeks"
    );
    ruler.input(&geometry, &press(on_ruler(200.0), none));
    let marked = crate::gesture::loop_drag(
        200.0,
        600.0,
        PPS,
        crate::snapping::Snapping::of(
            &timeline::View {
                zoom: PPS,
                ..scene.borrow().timeline.view.clone()
            },
            crate::ruler(&scene.borrow().project),
            false,
        )
        .step,
    );
    assert_eq!(marked.len(), 3, "the selection, the loop range, looping on");
    assert!(
        matches!(ruler.input(&geometry, &Input::Move { at: on_ruler(600.0), held: none }), Out::Preview { ref actions, .. } if actions.iter().all(Act::is_live) && actions.len() == marked.len()),
        "shown as it's dragged"
    );
    assert_eq!(
        ruler.input(
            &geometry,
            &Input::Release {
                at: on_ruler(600.0),
                held: none
            }
        ),
        commit(marked),
        "a drag marks the loop range and selects that time, and doesn't seek"
    );
    assert_eq!(
        profile(&Bindings::default()).pick(&geometry, on_ruler(300.0), tool::Held { shift: true, ..none }),
        Some(RULER),
        "whatever keys are held"
    );
}

#[test]
fn a_lanes_drag_let_go_over_the_ruler_is_dropped() {
    let mut tool = Drag::new(scene());
    let geometry = geometry();
    let none = tool::Held::default();
    tool.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none));
    assert_eq!(
        tool.input(
            &geometry,
            &Input::Release {
                at: Point { x: 550.0, y: -110.0 },
                held: none
            }
        ),
        Out::Nothing,
        "no move, no click"
    );
}

#[test]
fn a_click_on_a_comments_pin_in_the_ruler_goes_exactly_there() {
    let scene = scene();
    let by = comment::Writer::person(1, "Ada");
    let said = comment::Comment::new(by, 5, comment::Moment::at(3.0), "a little louder");
    scene.borrow_mut().project.comments = comment::Comments::from_parts([said]);
    let mut ruler = Ruler::new(scene);
    let mut clicked = |x: f64| {
        let (at, held) = (Point { x, y: -110.0 }, tool::Held::default());
        ruler.input(&geometry(), &press(at, held));
        ruler.input(&geometry(), &Input::Release { at, held })
    };
    let to = |x: f64| Out::Commit(acts(crate::gesture::seek(x, PPS)));
    let pin = 3.0 * PPS;
    assert_eq!(clicked(pin + 5.0), to(pin));
    assert_eq!(clicked(pin + 9.0), to(pin + 9.0), "beside it, where it is");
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
        vec![
            press(Point { x: 200.0, y: -110.0 }, tool::Held::default()),
            Input::Move {
                at: Point { x: 600.0, y: -110.0 },
                held: tool::Held::default(),
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 600.0, y: -110.0 },
            held: tool::Held::default(),
        }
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
fn the_arrangements_own_tool_zooms_and_scrolls_on_the_wheel_and_passes_keys_and_presses() {
    let scene = scene();
    scene.borrow_mut().page_px = 600.0;
    scene.borrow_mut().timeline.view.zoom = PPS;
    let mut arrange = Arrange::new(scene.clone());
    let geometry = geometry();
    let none = tool::Held::default();
    let key = |name: &str, keys: tool::Held| Input::Key {
        name: name.into(),
        held: keys,
    };
    // S splits through the keymap (`command.split_at_cursor`), never the tool.
    assert_eq!(arrange.input(&geometry, &key("s", none)), Out::Pass, "the keymap's, not the tool's");
    assert_eq!(
        arrange.input(&geometry, &press(Point { x: 300.0, y: 30.0 }, none)),
        Out::Pass,
        "a press is the profile's"
    );
    let wheel = |lines: f64, keys: tool::Held| Input::Wheel {
        at: Point { x: 300.0, y: 30.0 },
        lines,
        across: 0.0,
        held: keys,
    };
    let view = scene.borrow().timeline.view.clone();
    assert_eq!(
        arrange.input(&geometry, &wheel(2.0, none)),
        commit(vec![crate::gesture::wheel(
            &view,
            crate::gesture::WheelBy::Notches(2.0),
            600.0,
            false
        )]),
        "the tracks scroll"
    );
    assert_eq!(
        arrange.input(&geometry, &wheel(-1.0, tool::Held { ctrl: true, ..none })),
        commit(vec![drag::zoom_around(&view, 1.25, 3.0)]),
        "ctrl: zoom about the time under the pointer"
    );
    assert_eq!(
        arrange.input(&geometry, &wheel(-1.0, tool::Held { alt: true, ..none })),
        Out::Commit(vec![Act::Rows(1.1)]),
        "alt: the rows' height"
    );
    // A trackpad: two fingers move down and across at once, and a pinch
    // (Ctrl held, as a browser hands it on) turns a fraction of a notch.
    let swipe = Input::Wheel {
        at: Point { x: 300.0, y: 30.0 },
        lines: 0.5,
        across: 0.25,
        held: none,
    };
    assert_eq!(
        arrange.input(&geometry, &swipe),
        commit(vec![
            crate::gesture::wheel(&view, crate::gesture::WheelBy::Notches(0.5), 600.0, false),
            crate::gesture::wheel(&view, crate::gesture::WheelBy::Notches(0.25), 600.0, true)
        ]),
        "the tracks scroll down and the time on, together"
    );
    let sideways = Input::Wheel {
        at: Point { x: 300.0, y: 30.0 },
        lines: 0.0,
        across: 1.0,
        held: none,
    };
    assert_eq!(
        arrange.input(&geometry, &sideways),
        commit(vec![crate::gesture::wheel(
            &view,
            crate::gesture::WheelBy::Notches(1.0),
            600.0,
            true
        )]),
        "a sideways swipe scrolls the time alone"
    );
    assert_eq!(
        arrange.input(&geometry, &wheel(-0.1, tool::Held { ctrl: true, ..none })),
        commit(vec![drag::zoom_around(&view, 1.25f64.powf(0.1), 3.0)]),
        "a pinch's small turn zooms a little"
    );
}

#[test]
fn a_zoom_holds_still_what_the_settings_say() {
    let scene = scene();
    {
        let mut held = scene.borrow_mut();
        held.timeline.view.zoom = PPS;
        held.timeline.presence.edit_cursor = 7.0;
        held.lanes_px = 1000.0;
    }
    let mut arrange = Arrange::new(scene.clone());
    let geometry = geometry();
    let ctrl = tool::Held {
        ctrl: true,
        ..tool::Held::default()
    };
    let pinch = Input::Wheel {
        at: Point { x: 300.0, y: 30.0 },
        lines: -1.0,
        across: 0.0,
        held: ctrl,
    };
    let view = scene.borrow().timeline.view.clone();
    scene.borrow_mut().timeline.view.zoom = 2.0 * PPS;
    let zoomed = scene.borrow().timeline.view.clone();
    assert_eq!(
        arrange.input(&geometry, &pinch),
        commit(vec![drag::zoom_around(&zoomed, 1.25, 1.5)]),
        "the next wheel turn uses the live scale before geometry catches up"
    );
    scene.borrow_mut().timeline.view.zoom = PPS;
    scene.borrow_mut().zooming.time = ZoomCenter::EditCursor;
    assert_eq!(
        arrange.input(&geometry, &pinch),
        commit(vec![drag::zoom_around(&view, 1.25, 7.0)]),
        "about the edit cursor, wherever the pointer is"
    );
    scene.borrow_mut().zooming.time = ZoomCenter::ViewCenter;
    assert_eq!(
        arrange.input(&geometry, &pinch),
        commit(vec![drag::zoom_around(&view, 1.25, view.scroll + 500.0 / PPS)]),
        "about the middle of the lanes"
    );
    let over_panel = Input::Wheel {
        at: Point { x: -20.0, y: 30.0 },
        lines: -1.0,
        across: 0.0,
        held: ctrl,
    };
    assert_ne!(
        arrange.input(&geometry, &over_panel),
        Out::Nothing,
        "over the panel too: it isn't the pointer's time"
    );
    assert_eq!(RowsCenter::UnderPointer.anchor(120.0, 600.0), 120.0);
    assert_eq!(RowsCenter::ViewCenter.anchor(120.0, 600.0), 300.0);
    assert_eq!(RowsCenter::Top.anchor(120.0, 600.0), 0.0);
}

fn middle(at: Point) -> Input {
    Input::Press {
        at,
        mark: None,
        anchors: Vec::new(),
        held: tool::Held::default(),
        button: tool::Button::Middle,
        clicks: 1,
    }
}

#[test]
fn the_middle_button_pans_the_lanes_after_the_pointer() {
    let scene = scene();
    {
        let mut held = scene.borrow_mut();
        held.timeline.view.zoom = PPS;
        (held.across, held.down) = (300.0, 70.0);
    }
    let geometry = geometry();
    let none = tool::Held::default();
    assert_eq!(
        profile(&Bindings::default()).pick_on(
            &geometry,
            Point { x: 1000.0, y: 100.0 },
            none,
            &tool::Trigger::press(tool::Button::Middle, 1)
        ),
        Some(PAN)
    );
    let mut pan = Pan::new(scene.clone());
    pan.input(&geometry, &middle(Point { x: 1000.0, y: 100.0 }));
    // Dragged 100 px left and 30 up: the lanes follow, scrolled on as far.
    let moved = pan.input(
        &geometry,
        &Input::Move {
            at: Point { x: 900.0, y: 70.0 },
            held: none,
        },
    );
    let view = |left: f64, top: f64| {
        vec![
            Act::View(timeline::TimelineAction::ScrollTo { at: left / PPS }.into()),
            Act::View(timeline::TimelineAction::ScrollTracks { top }.into()),
        ]
    };
    assert_eq!(
        moved,
        Out::Preview {
            actions: view(400.0, 100.0),
            readout: None
        }
    );
    // The view scrolled as asked: the same screen point is further on in the lanes.
    (scene.borrow_mut().across, scene.borrow_mut().down) = (400.0, 100.0);
    assert_eq!(
        pan.input(
            &geometry,
            &Input::Move {
                at: Point { x: 1000.0, y: 100.0 },
                held: none
            }
        ),
        Out::Preview {
            actions: view(400.0, 100.0),
            readout: None
        },
        "the pointer still: the lanes stay"
    );
    assert_eq!(
        pan.input(
            &geometry,
            &Input::Release {
                at: Point { x: 1000.0, y: 100.0 },
                held: none
            }
        ),
        Out::Commit(view(400.0, 100.0)),
        "let go: the view where it was let go"
    );
}

#[test]
fn the_zoom_drag_zooms_time_right_and_rows_down_about_the_press() {
    let scene = scene();
    {
        let mut held = scene.borrow_mut();
        held.timeline.view.zoom = PPS;
        held.rows = 1.0;
    }
    let geometry = geometry();
    let none = tool::Held::default();
    let mut zoom = Zoom::new(scene.clone());
    assert_eq!(
        zoom.input(&geometry, &middle(Point { x: 300.0, y: 30.0 })),
        Out::Pass,
        "the middle button still pans"
    );
    zoom.input(&geometry, &press(Point { x: 300.0, y: 35.0 }, none));
    let Out::Preview { actions, .. } = zoom.input(
        &geometry,
        &Input::Move {
            at: Point {
                x: 300.0 + ZOOM_GAIN,
                y: 35.0,
            },
            held: none,
        },
    ) else {
        panic!("a preview")
    };
    let e = std::f64::consts::E;
    assert_eq!(
        actions[0],
        Act::View(timeline::TimelineAction::SetZoom { zoom: PPS * e }.into()),
        "a gain's width right: e times in"
    );
    // 3 s was under the press, 300 px from the lanes' left: still is.
    let Act::View(Edit::Timeline(timeline::TimelineAction::ScrollTo { at })) = actions[1] else {
        panic!("a scroll")
    };
    assert!((at - (3.0 - 300.0 / (PPS * e))).abs() < 1e-9);
    assert_eq!(actions[2], Act::RowsTo(1.0), "no move down: the rows as they were");
    let Out::Preview { actions, .. } = zoom.input(
        &geometry,
        &Input::Move {
            at: Point {
                x: 300.0,
                y: 35.0 + ZOOM_GAIN * 0.5,
            },
            held: none,
        },
    ) else {
        panic!("a preview")
    };
    assert_eq!(actions[2], Act::RowsTo(e.sqrt() as f32), "half a gain down: the rows e^0.5 taller");
    assert!(
        matches!(zoom.input(&geometry, &Input::Release { at: Point { x: 300.0, y: 135.0 }, held: none }), Out::Commit(acts) if acts.len() == 4),
        "let go: the view where it was let go"
    );
}

#[test]
fn an_alt_zoom_sweep_frames_the_box_and_a_click_frames_nothing() {
    let scene = scene();
    {
        let mut held = scene.borrow_mut();
        held.timeline.view.zoom = PPS;
        (held.rows, held.lanes_px, held.page_px) = (1.0, 1000.0, 280.0);
    }
    let geometry = geometry();
    let alt = tool::Held {
        alt: true,
        ..tool::Held::default()
    };
    let mut zoom = Zoom::new(scene);
    zoom.input(&geometry, &press(Point { x: 200.0, y: 0.0 }, alt));
    let framed = zoom.input(
        &geometry,
        &Input::Release {
            at: Point { x: 700.0, y: 140.0 },
            held: alt,
        },
    );
    assert_eq!(
        framed,
        Out::Commit(vec![
            Act::View(timeline::TimelineAction::SetZoom { zoom: PPS * 2.0 }.into()),
            Act::View(timeline::TimelineAction::ScrollTo { at: 2.0 }.into()),
            Act::RowsTo(2.0),
            Act::View(timeline::TimelineAction::ScrollTracks { top: 0.0 }.into()),
        ]),
        "5 s across 1000 px, two rows down 280"
    );
    zoom.input(&geometry, &press(Point { x: 200.0, y: 10.0 }, alt));
    assert_eq!(
        zoom.input(
            &geometry,
            &Input::Release {
                at: Point { x: 202.0, y: 11.0 },
                held: alt
            }
        ),
        Out::Nothing,
        "a click"
    );
}

#[test]
fn the_zoom_wheel_zooms_time_and_with_shift_the_rows() {
    let scene = scene();
    {
        let mut held = scene.borrow_mut();
        held.timeline.view.zoom = PPS;
        held.rows = 1.0;
    }
    let geometry = geometry();
    let mut zoom = Zoom::new(scene.clone());
    let wheel = |lines: f64, held: tool::Held| Input::Wheel {
        at: Point { x: 300.0, y: 30.0 },
        lines,
        across: 0.0,
        held,
    };
    let view = scene.borrow().timeline.view.clone();
    assert_eq!(
        zoom.input(&geometry, &wheel(-1.0, tool::Held::default())),
        Out::Commit(vec![Act::View(drag::zoom_around(&view, 1.25, 3.0))])
    );
    assert_eq!(
        zoom.input(
            &geometry,
            &wheel(
                -1.0,
                tool::Held {
                    shift: true,
                    ..tool::Held::default()
                }
            )
        ),
        Out::Commit(vec![Act::RowsTo(1.25)])
    );
}

struct PanRig(Pan);

impl tool_conformance::Rig for PanRig {
    type Tool = Pan;
    fn tool(&mut self) -> &mut Pan {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        geometry()
    }
    fn start(&self) -> Vec<Input> {
        vec![
            middle(Point { x: 1000.0, y: 100.0 }),
            Input::Move {
                at: Point { x: 900.0, y: 70.0 },
                held: tool::Held::default(),
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 900.0, y: 70.0 },
            held: tool::Held::default(),
        }
    }
}

mod pan_conformance {
    use super::*;

    fn pan_rig() -> PanRig {
        let scene = scene();
        scene.borrow_mut().timeline.view.zoom = PPS;
        PanRig(Pan::new(scene))
    }

    tool_conformance::suite!(pan_rig);
}

struct ZoomRig(Zoom);

impl tool_conformance::Rig for ZoomRig {
    type Tool = Zoom;
    fn tool(&mut self) -> &mut Zoom {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        geometry()
    }
    fn start(&self) -> Vec<Input> {
        vec![
            press(Point { x: 300.0, y: 35.0 }, tool::Held::default()),
            Input::Move {
                at: Point { x: 400.0, y: 60.0 },
                held: tool::Held::default(),
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 400.0, y: 60.0 },
            held: tool::Held::default(),
        }
    }
}

mod zoom_conformance {
    use super::*;

    fn zoom_rig() -> ZoomRig {
        let scene = scene();
        scene.borrow_mut().timeline.view.zoom = PPS;
        ZoomRig(Zoom::new(scene))
    }

    tool_conformance::suite!(zoom_rig);
}

/// The track panel left of the lanes (x negative), as the view publishes
/// it: the guitar's row (armed) with its name, volume, mute, envelopes,
/// monitoring and input hit areas,
/// the bass's row, and the empty panel under them.
fn panel_geometry() -> Geometry {
    let r = |x, y, w, h| Rect { x, y, w, h };
    let mut geometry = geometry();
    geometry.anchors.extend([
        Anchor::new("tcp:1", "tcp-row", r(-280.0, 0.0, 280.0, 70.0))
            .with("track", Value::Num(1.0))
            .with("name", Value::Text("Guitar harmony left".into())),
        Anchor::new("tcp:1@name", "tcp-row@name", r(-240.0, 4.0, 100.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@volume", "tcp-row@volume", r(-120.0, 4.0, 20.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@fx", "tcp-row@fx", r(-86.0, 4.0, 20.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@routing", "tcp-row@routing", r(-26.0, 4.0, 20.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@mute", "tcp-row@mute", r(-60.0, 4.0, 20.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@envelopes", "tcp-row@envelopes", r(-260.0, 40.0, 20.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@monitor", "tcp-row@monitor", r(-224.0, 34.0, 34.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:1@input", "tcp-row@input", r(-189.0, 34.0, 150.0, 20.0)).inside("tcp:1"),
        Anchor::new("tcp:2", "tcp-row", r(-280.0, 70.0, 280.0, 70.0)).with("track", Value::Num(2.0)),
        Anchor::new("tcp-empty", "tcp-empty", r(-280.0, 140.0, 280.0, 400.0)),
    ]);
    geometry
}

fn press_n(at: Point, keys: tool::Held, clicks: u8) -> Input {
    Input::Press {
        at,
        mark: None,
        anchors: Vec::new(),
        held: keys,
        button: tool::Button::Left,
        clicks,
    }
}

#[test]
fn track_name_hover_leaves_controls_and_other_rows_alone() {
    let panel = panel_geometry();
    let at = |x, y| track_name_at(&panel, Point { x, y });
    assert_eq!(at(-210., 14.), Some("Guitar harmony left"));
    assert_eq!(at(-110., 14.), None);
    assert_eq!(at(-50., 14.), None);
    assert_eq!(at(-210., 84.), None);
    assert_eq!(at(-210., 200.), None);
    assert_eq!(at(50., 14.), None);
}

#[test]
fn a_press_on_a_panel_toggle_or_button_is_its_edit_at_once() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let none = tool::Held::default();
    let mute = panel.input(&panel_geometry(), &press(Point { x: -50.0, y: 14.0 }, none));
    let Out::Commit(acts) = mute else { panic!("committed: {mute:?}") };
    let muted = scene.borrow().project.apply_all(
        &acts
            .iter()
            .filter_map(|act| match act {
                Act::Edit(Edit::Project(action)) => Some(action.clone()),
                _ => None,
            })
            .collect::<Vec<_>>(),
    );
    assert!(muted.expect("applies").mixer.strip(GUITAR).muted, "the guitar muted: {acts:?}");
    let at = Point { x: -250.0, y: 50.0 };
    assert_eq!(
        panel.input(&panel_geometry(), &press(at, none)),
        Out::Commit(vec![Act::Menu {
            target: super::Target::Automation(GUITAR.into()),
            at,
            rename: false
        }])
    );
    let shown = panel.input(&panel_geometry(), &press(at, tool::Held { shift: true, ..none }));
    assert_eq!(
        shown,
        Out::Commit(vec![Act::Edit(
            crate::envelope::show_envelopes(&scene.borrow().project, GUITAR).expect("shown")
        )])
    );
}

#[test]
fn an_armed_rows_input_field_opens_its_list_and_its_monitor_steps() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let none = tool::Held::default();
    let field = Rect {
        x: -189.0,
        y: 34.0,
        w: 150.0,
        h: 20.0,
    };
    assert_eq!(
        panel.input(&panel_geometry(), &press(Point { x: -100.0, y: 44.0 }, none)),
        Out::Commit(vec![Act::ChooseInput { track: GUITAR, field }]),
        "the list, under the field"
    );
    let stepped = panel.input(&panel_geometry(), &press(Point { x: -210.0, y: 44.0 }, none));
    assert!(
        matches!(&stepped, Out::Commit(acts) if matches!(acts.as_slice(), [Act::Edit(_)])),
        "monitoring stepped: {stepped:?}"
    );
    let profile = profile(&Bindings::default());
    let on = |x, y| {
        profile.pick_on(
            &panel_geometry(),
            Point { x, y },
            none,
            &tool::Trigger::press(tool::Button::Left, 1),
        )
    };
    assert_eq!(
        (on(-100.0, 44.0), on(-210.0, 44.0)),
        (Some(PANEL), Some(PANEL)),
        "the panel tool takes both"
    );
}

#[test]
fn a_knob_shows_the_drag_without_writing_and_clears_on_cancel_or_release() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let held = tool::Held::default();
    let knobs = scene.borrow().knobs.clone();
    let at = Point { x: -110., y: 33. };
    let gain = scene.borrow().project.mixer.strip(GUITAR).gain;
    for end in [Input::Cancel, Input::Release { at, held }] {
        panel.input(&panel_geometry(), &press(Point { x: -110., y: 14. }, held));
        panel.input(&panel_geometry(), &Input::Move { at, held });
        let shown = knobs.take().unwrap();
        assert_eq!(shown[0].0, mixer::StripId::Track(GUITAR));
        assert_ne!(shown[0].2, gain);
        assert_eq!(scene.borrow().project.mixer.strip(GUITAR).gain, gain);
        panel.input(&panel_geometry(), &end);
        assert_eq!(knobs.take(), Some(Vec::new()));
    }
}

#[test]
fn a_knob_dragged_is_one_edit_when_let_go() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let none = tool::Held::default();
    assert_eq!(
        panel.input(&panel_geometry(), &press(Point { x: -110.0, y: 14.0 }, none)),
        Out::Nothing,
        "nothing while it's held"
    );
    let gain = scene.borrow().project.mixer.strip(GUITAR).gain;
    let wanted = crate::gesture::knob_release(
        crate::gesture::Knob::Volume,
        mixer::StripId::Track(GUITAR),
        gain,
        14.0,
        -16.0,
        false,
    );
    assert_eq!(
        panel.input(
            &panel_geometry(),
            &Input::Release {
                at: Point { x: -110.0, y: -16.0 },
                held: none
            }
        ),
        Out::Commit(vec![Act::Edit(wanted)])
    );
    assert_eq!(
        panel.input(
            &panel_geometry(),
            &Input::Release {
                at: Point { x: -110.0, y: -16.0 },
                held: none
            }
        ),
        Out::Nothing,
        "let go once"
    );
}

/// The guitar and the bass a group: the guitar's mute and its volume take
/// the bass along, and with Alt they don't.
#[test]
fn a_panel_button_and_knob_take_the_tracks_group_along_unless_alt_is_held() {
    use group::{GroupAction, GroupId, Role};
    let scene = scene();
    let id = GroupId(1);
    let join = |track| {
        ProjectAction::from(GroupAction::AddMember {
            id,
            track,
            role: Role::Both,
        })
    };
    let make = GroupAction::CreateGroup {
        id,
        name: "Band".into(),
        linked: None,
    };
    let grouped = scene
        .borrow()
        .project
        .apply_all(&[make.into(), join(GUITAR), join(BASS)])
        .expect("groups");
    scene.borrow_mut().project = grouped.clone();
    let after = |out: Out<Act>| match out {
        Out::Commit(acts) => match acts.as_slice() {
            [Act::Edit(Edit::Project(action))] => grouped.apply(action).expect("applies"),
            other => panic!("one edit: {other:?}"),
        },
        other => panic!("committed: {other:?}"),
    };
    let mut panel = Panel::new(scene.clone());
    let (none, alt) = (
        tool::Held::default(),
        tool::Held {
            alt: true,
            ..tool::Held::default()
        },
    );
    for (held, together) in [(none, true), (alt, false)] {
        let muted = after(panel.input(&panel_geometry(), &press(Point { x: -50.0, y: 14.0 }, held)));
        assert_eq!([GUITAR, BASS].map(|track| muted.mixer.strip(track).muted), [true, together]);
        panel.input(&panel_geometry(), &press(Point { x: -110.0, y: 14.0 }, held));
        let turned = after(panel.input(
            &panel_geometry(),
            &Input::Release {
                at: Point { x: -110.0, y: 34.0 },
                held,
            },
        ));
        let [guitar, bass] = [GUITAR, BASS].map(|track| turned.mixer.strip(track).gain);
        assert!(guitar < 1.0, "turned down: {guitar}");
        assert_eq!(bass, if together { guitar } else { 1.0 });
    }
    // The press says which: Alt let go of, or taken up, in the middle of the
    // drag changes nothing.
    for (pressed, let_go, together) in [(alt, none, false), (none, alt, true)] {
        panel.input(&panel_geometry(), &press(Point { x: -110.0, y: 14.0 }, pressed));
        let turned = after(panel.input(
            &panel_geometry(),
            &Input::Release {
                at: Point { x: -110.0, y: 34.0 },
                held: let_go,
            },
        ));
        assert_eq!(turned.mixer.strip(BASS).gain < 1.0, together);
    }
}

#[test]
fn a_click_on_a_row_selects_its_track_and_a_double_click_on_its_name_types_it() {
    let mut panel = Panel::new(scene());
    let (none, ctrl) = (
        tool::Held::default(),
        tool::Held {
            ctrl: true,
            ..tool::Held::default()
        },
    );
    // Selected when it's let go without a drag (a press may be a drag's).
    let click = |panel: &mut Panel, at: Point, held: tool::Held| {
        assert_eq!(
            panel.input(&panel_geometry(), &press(at, held)),
            Out::Nothing,
            "held: it may be a drag"
        );
        panel.input(&panel_geometry(), &Input::Release { at, held })
    };
    let no_items = Act::Edit(crate::Edit::Timeline(timeline::TimelineAction::SelectItems {
        items: Vec::new(),
        how: timeline::Pick::Only,
    }));
    let toggled = |track| {
        Act::Edit(crate::Edit::Timeline(timeline::TimelineAction::SelectTracks {
            tracks: vec![track],
            how: timeline::Pick::Toggle,
        }))
    };
    assert_eq!(
        click(&mut panel, Point { x: -200.0, y: 100.0 }, none),
        Out::Commit(vec![no_items.clone(), Act::Edit(crate::gesture::select_track(BASS, false))])
    );
    assert_eq!(
        click(&mut panel, Point { x: -200.0, y: 30.0 }, ctrl),
        Out::Commit(vec![no_items, toggled(GUITAR)]),
        "Ctrl toggles it"
    );
    assert_eq!(
        panel.input(&panel_geometry(), &press_n(Point { x: -200.0, y: 14.0 }, none, 2)),
        Out::Commit(vec![Act::Rename(GUITAR)])
    );
}

#[test]
fn a_double_click_under_the_last_track_adds_one_and_a_single_press_there_does_nothing() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let none = tool::Held::default();
    assert_eq!(
        panel.input(&panel_geometry(), &press(Point { x: -100.0, y: 300.0 }, none)),
        Out::Nothing
    );
    assert_eq!(
        panel.input(&panel_geometry(), &press_n(Point { x: -100.0, y: 300.0 }, none, 2)),
        Out::Commit(vec![Act::NewTrack(crate::gesture::add_track(&scene.borrow().project))])
    );
}

#[test]
fn the_profile_hands_the_panel_to_the_panel_tool_and_its_number_to_the_reorder_tool() {
    let profile = profile(&Bindings::default());
    let geometry = panel_geometry();
    let none = tool::Held::default();
    let on = |x, y, clicks| profile.pick_on(&geometry, Point { x, y }, none, &tool::Trigger::press(tool::Button::Left, clicks));
    assert_eq!(on(-50.0, 14.0, 1), Some(PANEL), "a toggle");
    assert_eq!(on(-200.0, 100.0, 1), Some(PANEL), "a row");
    assert_eq!(on(-200.0, 14.0, 2), Some(PANEL), "a name, twice");
    assert_eq!(on(-100.0, 300.0, 2), Some(PANEL), "the empty panel, twice");
    assert_eq!(on(-100.0, 300.0, 1), None, "the empty panel, once: nothing");
}

/// The bands under the ruler, as the view publishes them: markers, tempo
/// (the song's own mark at 0: its tempo chip, then its meter's), key.
fn bands_geometry() -> Geometry {
    let r = |x, y, w, h| Rect { x, y, w, h };
    let mut geometry = geometry();
    geometry.anchors.extend([
        Anchor::new("band:markers", "band", r(0.0, -80.0, 2000.0, 20.0)).with("band", Value::Text("markers".into())),
        Anchor::new("band:tempo", "band", r(0.0, -60.0, 2000.0, 20.0)).with("band", Value::Text("tempo".into())),
        Anchor::new("band:tempo@tempo:0", "band@tempo", r(0.0, -60.0, 28.0, 20.0))
            .inside("band:tempo")
            .with("index", Value::Num(-1.0)),
        Anchor::new("band:tempo@signature:0", "band@signature", r(30.0, -60.0, 28.0, 20.0))
            .inside("band:tempo")
            .with("index", Value::Num(-1.0)),
        Anchor::new("band:key", "band", r(0.0, -40.0, 2000.0, 20.0)).with("band", Value::Text("key".into())),
    ]);
    geometry
}

#[test]
fn a_click_on_the_markers_band_seeks_and_double_clicks_on_the_song_bands_type_or_add() {
    let scene = scene();
    let mut bands = Bands::new(scene.clone());
    let none = tool::Held::default();
    let geometry = bands_geometry();
    assert_eq!(
        bands.input(&geometry, &press(Point { x: 350.0, y: -70.0 }, none)),
        commit(crate::gesture::seek(350.0, PPS))
    );
    let typing = |out: Out<Act>| match out {
        Out::Commit(acts) => match acts.as_slice() {
            [Act::Retype(typing)] => Some(typing.what.clone()),
            _ => None,
        },
        _ => None,
    };
    assert_eq!(
        typing(bands.input(&geometry, &press_n(Point { x: 40.0, y: -50.0 }, none, 2))),
        Some(crate::song_lanes::Retype::Signature { index: None }),
        "the song's meter"
    );
    let project = scene.borrow().project.clone();
    let bar = crate::gesture::bar_seconds(crate::ruler(&project).bpm, crate::ruler(&project).beats_per_bar);
    assert_eq!(
        bands.input(&geometry, &press_n(Point { x: 900.0, y: -50.0 }, none, 2)),
        Out::Commit(vec![Act::Edit(crate::song_lanes::add_tempo_point(
            &project,
            crate::song_lanes::on_bar(9.0, bar)
        ))]),
        "a tempo point on the bar"
    );
    assert_eq!(
        typing(bands.input(&geometry, &press_n(Point { x: 900.0, y: -30.0 }, none, 2))),
        Some(crate::song_lanes::Retype::Key {
            at: crate::song_lanes::on_bar(9.0, bar)
        })
    );
    assert_eq!(
        bands.input(&geometry, &press(Point { x: 900.0, y: -30.0 }, none)),
        Out::Nothing,
        "a single click on the key band does nothing"
    );
}

#[test]
fn a_double_click_opens_the_item_or_the_folder_it_lands_on() {
    let scene = scene();
    let in_a_folder = scene
        .borrow()
        .project
        .apply_all(&[TrackAction::AddTrack {
            track: Track {
                parent: Some(BASS),
                ..Track::new(TrackId(9), "DI")
            },
        }
        .into()])
        .expect("builds");
    scene.borrow_mut().project = in_a_folder;
    let none = tool::Held::default();
    let (item, folder, inside) = {
        let project = &scene.borrow().project;
        let item = project.items.all().first().expect("an item").id;
        let inside = project
            .tracks
            .all()
            .iter()
            .find_map(|track| Some((track.parent?, track.id)))
            .expect("a track in a folder");
        (item, inside.0, inside.1)
    };
    let r = |x, y, w, h| Rect { x, y, w, h };
    let lane = |y, track: TrackId| {
        Anchor::new(format!("lane:{}", track.0), "lane", r(0.0, y, 2000.0, 50.0)).with("track", Value::Num(track.0 as f64))
    };
    let row = |y, track: TrackId| {
        Anchor::new(format!("tcp-row:{}", track.0), "tcp-row", r(-300.0, y, 300.0, 50.0)).with("track", Value::Num(track.0 as f64))
    };
    let geometry = Geometry {
        anchors: vec![
            lane(0.0, folder),
            lane(50.0, inside),
            Anchor::new(format!("item:{}", item.0), "item", r(100.0, 50.0, 50.0, 50.0)).inside(format!("lane:{}", inside.0)),
            row(0.0, folder),
            row(50.0, inside),
        ],
        ..geometry()
    };
    let twice = |tool: &mut dyn Tool<Action = Act>, x: f64, y: f64| tool.input(&geometry, &press_n(Point { x, y }, none, 2));
    let mut open = Open::new(scene.clone());
    assert_eq!(twice(&mut open, 120.0, 70.0), Out::Commit(vec![Act::Open(Opens::Item(item))]));
    assert_eq!(
        twice(&mut open, 400.0, 20.0),
        Out::Commit(vec![Act::Open(Opens::Folder(folder))]),
        "a folder's lane"
    );
    assert_eq!(twice(&mut open, 400.0, 70.0), Out::Nothing, "an empty lane");
    let mut panel = Panel::new(scene.clone());
    assert_eq!(
        twice(&mut panel, -100.0, 20.0),
        Out::Commit(vec![Act::Open(Opens::Folder(folder))]),
        "its row in the track panel"
    );
    assert_eq!(twice(&mut panel, -100.0, 70.0), Out::Nothing);
}

#[test]
fn a_pan_dragged_over_the_ruler_or_the_track_panel_follows_the_pointer_without_a_jump() {
    let scene = scene();
    {
        let mut held = scene.borrow_mut();
        held.timeline.view.zoom = PPS;
        (held.across, held.down) = (300.0, 70.0);
    }
    let geometry = geometry();
    let none = tool::Held::default();
    let view = |left: f64, top: f64| {
        vec![
            Act::View(timeline::TimelineAction::ScrollTo { at: left / PPS }.into()),
            Act::View(timeline::TimelineAction::ScrollTracks { top }.into()),
        ]
    };
    let mut pan = Pan::new(scene.clone());
    // Pressed 30 px below the first lane's top on screen (70 scrolled), 700 px in.
    pan.input(&geometry, &middle(Point { x: 1000.0, y: 100.0 }));
    // Up 50 px, into the ruler (unscrolled: 20 px above the lanes): the lanes follow 50 px.
    assert_eq!(
        pan.input(
            &geometry,
            &Input::Move {
                at: Point { x: 1000.0, y: -20.0 },
                held: none
            }
        ),
        Out::Preview {
            actions: view(300.0, 120.0),
            readout: None
        }
    );
    // Left 750 px, into the track panel (unscrolled: 50 px left of the lanes): 750 px along.
    assert_eq!(
        pan.input(
            &geometry,
            &Input::Move {
                at: Point { x: -50.0, y: 100.0 },
                held: none
            }
        ),
        Out::Preview {
            actions: view(1050.0, 70.0),
            readout: None
        }
    );
}

#[test]
fn a_knob_double_clicked_is_reset_and_nothing_is_held() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let none = tool::Held::default();
    let strip = {
        let scene = scene.borrow();
        mixer_view_model::strips(&scene.project, Some(&scene.timeline))
            .into_iter()
            .find(|strip| strip.id == mixer::StripId::Track(GUITAR))
            .expect("the guitar's strip")
    };
    let reset = mixer_view_model::gesture::reset(mixer_view_model::hit::Drag::Volume, &strip).expect("a fader resets");
    assert_eq!(
        panel.input(&panel_geometry(), &press_n(Point { x: -110.0, y: 14.0 }, none, 2)),
        Out::Commit(vec![Act::Edit(reset.into())])
    );
    assert_eq!(
        panel.input(
            &panel_geometry(),
            &Input::Release {
                at: Point { x: -110.0, y: -16.0 },
                held: none
            }
        ),
        Out::Nothing,
        "no drag left held"
    );
    let profile = profile(&Bindings::default());
    assert_eq!(
        profile.pick_on(
            &panel_geometry(),
            Point { x: -110.0, y: 14.0 },
            none,
            &tool::Trigger::press(tool::Button::Left, 2)
        ),
        Some(PANEL),
        "the panel tool takes it"
    );
}

/// The guitar's pan lane 60 px tall under its row, points at 1 s (centre)
/// and 3 s (half right), and the tool on it.
fn pan_lane() -> (SceneRef, Geometry, Envelope) {
    use automation::{AutomationAction, EnvelopeId, Target};
    let scene = scene();
    let mut envelope = automation::Envelope::new(EnvelopeId(7), Target::Pan(GUITAR));
    envelope.points = vec![curve::Point::new(1.0, 0.0), curve::Point::new(3.0, 0.5)];
    envelope.visible = true;
    let project = scene
        .borrow()
        .project
        .apply(&ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
        .expect("an envelope");
    scene.borrow_mut().project = project;
    let mut geometry = geometry();
    geometry.anchors.push(
        Anchor::new(
            "envelope:7",
            "envelope-lane",
            Rect {
                x: 0.0,
                y: 200.0,
                w: 2000.0,
                h: 64.0,
            },
        )
        .with("envelope", Value::Num(7.0)),
    );
    let tool = Envelope::new(scene.clone());
    (scene, geometry, tool)
}

/// The pan lane's points after what `out` commits.
fn pan_after(scene: &SceneRef, out: &Out<Act>) -> Vec<(f64, f64)> {
    let Out::Commit(acts) = out else { panic!("committed: {out:?}") };
    let actions: Vec<ProjectAction> = acts
        .iter()
        .filter_map(|act| match act {
            Act::Edit(Edit::Project(action)) => Some(action.clone()),
            _ => None,
        })
        .collect();
    let after = scene.borrow().project.apply_all(&actions).expect("applies");
    after
        .automation
        .get(automation::EnvelopeId(7))
        .expect("the lane")
        .points
        .iter()
        .map(|point| (point.at, (point.value * 100.0).round() / 100.0))
        .collect()
}

#[test]
fn bending_a_segment_previews_the_curve_then_writes_only_its_shape() {
    let (scene, geometry, mut tool) = pan_lane();
    let held = tool::Held {
        alt: true,
        ..Default::default()
    };
    let at = Point { x: 2. * PPS, y: 224.5 };
    tool.input(&geometry, &press(at, held));
    let up = Point { y: at.y - 15., ..at };
    let Out::Preview { actions, .. } = tool.input(&geometry, &Input::Move { at: up, held }) else {
        panic!("preview")
    };
    let [Act::Draft(draft)] = actions.as_slice() else { panic!("draft") };
    assert_eq!(draft.envelope.points[0].shape, curve::Shape::Bezier);
    assert!(draft.envelope.value_at(2.).unwrap() > 0.25);
    let out = tool.input(&geometry, &Input::Release { at: up, held });
    assert_eq!(pan_after(&scene, &out), [(1., 0.), (3., 0.5)]);
}

/// The curve inside the time selection goes up and down as one, the rest
/// stays; clicked there, it still takes a point.
#[test]
fn the_curve_in_the_time_selection_is_dragged_as_one() {
    let (scene, geometry, mut tool) = pan_lane();
    scene.borrow_mut().timeline.presence.time_selection = Some(timeline::Range { start: 2.0, end: 4.0 });
    let none = tool::Held::default();
    // 3.5 s: after the last point the curve holds 0.5, 15 px above centre.
    let on = Point { x: 3.5 * PPS, y: 217.0 };
    let down = Point { x: on.x, y: 226.0 };
    assert_eq!(tool.input(&geometry, &press(on, none)), Out::Nothing);
    let Out::Preview { actions, readout } = tool.input(&geometry, &Input::Move { at: down, held: none }) else {
        panic!("drawn as it goes")
    };
    assert_eq!(readout.as_deref(), Some("-15 %"));
    assert!(
        matches!(actions.as_slice(), [Act::Draft(draft)] if draft.envelope.points.len() > 2),
        "{actions:?}"
    );
    let out = tool.input(&geometry, &Input::Release { at: down, held: none });
    assert_eq!(
        pan_after(&scene, &out),
        [(1.0, 0.0), (2.0, 0.25), (2.0, -0.05), (3.0, 0.2), (4.0, 0.2), (4.0, 0.5)]
    );

    let _ = tool.input(&geometry, &press(on, none));
    let clicked = tool.input(&geometry, &Input::Release { at: on, held: none });
    assert_eq!(pan_after(&scene, &clicked), [(1.0, 0.0), (3.0, 0.5), (3.5, 0.5)]);

    // Ctrl+Shift: its moves get smaller, about the middle of them.
    let both = tool::Held {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    let _ = tool.input(&geometry, &press(on, both));
    let half = Point { x: on.x, y: 232.0 };
    let out = tool.input(&geometry, &Input::Release { at: half, held: both });
    let scaled = pan_after(&scene, &out);
    assert_eq!((scaled[1], scaled[2], scaled[3]), ((2.0, 0.25), (2.0, 0.31), (3.0, 0.44)));

    // Outside it, a press on the curve makes a point, as ever.
    let outside = Point { x: 5.0 * PPS, y: 217.0 };
    let _ = tool.input(&geometry, &press(outside, none));
    let out = tool.input(&geometry, &Input::Release { at: outside, held: none });
    assert_eq!(pan_after(&scene, &out).last(), Some(&(5.0, 0.5)));
}

/// A ride's points are a few pixels apart: a drag inside the time selection
/// that lands on one takes the stretch, never that one out of the curve. A
/// click still selects it, and one with room around it still goes alone.
#[test]
fn a_ride_dragged_in_the_time_selection_goes_as_one_wherever_its_taken() {
    let (scene, geometry, mut tool) = pan_lane();
    let end = 2.0 + 80.0 / PPS;
    let ride = (0..=10).map(|n| curve::Point::new(2.0 + f64::from(n) * 8.0 / PPS, 0.5)).collect();
    let ridden = automation::AutomationAction::WritePoints {
        id: automation::EnvelopeId(7),
        points: ride,
    };
    let project = scene.borrow().project.apply(&ProjectAction::Automation(ridden)).expect("a ride");
    scene.borrow_mut().project = project;
    scene.borrow_mut().timeline.presence.time_selection = Some(timeline::Range { start: 1.5, end });
    let none = tool::Held::default();
    // On the sixth point, at 0.5: 15 px above the middle.
    let on = Point { x: 2.4 * PPS, y: 217.0 };
    let down = Point { x: on.x, y: 226.0 };
    let _ = tool.input(&geometry, &press(on, none));
    let out = tool.input(&geometry, &Input::Release { at: down, held: none });
    let after = pan_after(&scene, &out);
    let inside: Vec<_> = after
        .iter()
        .filter(|(at, _)| (2.0..end - 0.01).contains(at))
        .map(|(_, value)| *value)
        .collect();
    assert_eq!(inside, [0.2; 10], "all of it: {after:?}");

    let _ = tool.input(&geometry, &press(on, none));
    let clicked = tool.input(&geometry, &Input::Release { at: on, held: none });
    assert!(
        matches!(&clicked, Out::Commit(acts) if matches!(acts.as_slice(), [Act::Edit(Edit::Timeline(timeline::TimelineAction::SelectEnvelopePoints { set, .. }))] if set.ids.len() == 1)),
        "a click selects: {clicked:?}"
    );
}

#[test]
fn an_envelope_point_dragged_is_drawn_as_it_goes_then_written_once() {
    let (scene, geometry, mut tool) = pan_lane();
    let none = tool::Held::default();
    // Half way up the lane (y 200 to 264, 2 px in at each end) is centre.
    let on = Point { x: PPS, y: 232.0 };
    assert_eq!(tool.input(&geometry, &press(on, none)), Out::Nothing);
    let down = Point { x: PPS, y: 247.0 };
    let Out::Preview { actions, readout } = tool.input(&geometry, &Input::Move { at: down, held: none }) else {
        panic!("drawn as it goes")
    };
    assert_eq!(readout.as_deref(), Some("50 L"));
    assert!(
        matches!(actions.as_slice(), [act @ Act::Draft(draft)] if act.is_live() && draft.envelope.points[0].value == -0.5),
        "{actions:?}"
    );
    let out = tool.input(&geometry, &Input::Release { at: down, held: none });
    assert_eq!(pan_after(&scene, &out), [(1.0, -0.5), (3.0, 0.5)], "its time kept");
}

/// A press takes hold of a point from a few pixels off: let go there, or
/// dragged from there, the point goes only as far as the hand did.
#[test]
fn an_envelope_point_taken_off_its_middle_does_not_jump_to_the_pointer() {
    let (scene, geometry, mut tool) = pan_lane();
    let none = tool::Held::default();
    let off = Point { x: PPS + 2.0, y: 235.0 };
    assert_eq!(tool.input(&geometry, &press(off, none)), Out::Nothing);
    let let_go = tool.input(&geometry, &Input::Release { at: off, held: none });
    assert!(
        matches!(&let_go, Out::Commit(acts) if matches!(acts.as_slice(),[Act::Edit(Edit::Timeline(timeline::TimelineAction::SelectEnvelopePoints{..}))])),
        "a click moves nothing: {let_go:?}"
    );

    let _ = tool.input(&geometry, &press(off, none));
    let down = Point { x: off.x, y: off.y + 15.0 };
    let _ = tool.input(&geometry, &Input::Move { at: down, held: none });
    let out = tool.input(&geometry, &Input::Release { at: down, held: none });
    assert_eq!(pan_after(&scene, &out), [(1.0, -0.5), (3.0, 0.5)]);
}

/// Another person's point arrives before the one held: the one held is the
/// one that moves. Deleted by them, nothing does.
#[test]
fn an_envelope_point_dragged_stays_the_one_held_whoever_edits_the_lane() {
    use automation::{AutomationAction, EnvelopeId, PointId};
    let theirs = |scene: &SceneRef, action: AutomationAction| {
        let after = scene.borrow().project.apply(&ProjectAction::Automation(action)).expect("theirs");
        scene.borrow_mut().project = after;
    };
    let none = tool::Held::default();
    let (on, down) = (Point { x: PPS, y: 232.0 }, Point { x: PPS, y: 247.0 });
    let id = EnvelopeId(7);

    let (scene, geometry, mut tool) = pan_lane();
    assert_eq!(tool.input(&geometry, &press(on, none)), Out::Nothing);
    let point = curve::Point::new(0.5, 1.0);
    theirs(&scene, AutomationAction::AddPoint { id, point });
    let out = tool.input(&geometry, &Input::Release { at: down, held: none });
    assert_eq!(pan_after(&scene, &out), [(0.5, 1.0), (1.0, -0.5), (3.0, 0.5)]);

    let (scene, geometry, mut tool) = pan_lane();
    let held: PointId = scene.borrow().project.automation.get(id).expect("the lane").point_ids[0];
    assert_eq!(tool.input(&geometry, &press(on, none)), Out::Nothing);
    theirs(&scene, AutomationAction::DeletePoint { id, point: held });
    assert_eq!(tool.input(&geometry, &Input::Release { at: down, held: none }), Out::Nothing);
}

#[test]
fn a_press_on_the_curve_makes_a_point_alt_deletes_one_and_a_double_click_resets_it() {
    let (scene, geometry, mut tool) = pan_lane();
    let none = tool::Held::default();
    // After the last point the curve holds 0.5: 15 px above centre.
    let on = Point { x: 5.0 * PPS, y: 217.0 };
    assert_eq!(tool.input(&geometry, &press(on, none)), Out::Nothing);
    let out = tool.input(&geometry, &Input::Release { at: on, held: none });
    assert_eq!(pan_after(&scene, &out), [(1.0, 0.0), (3.0, 0.5), (5.0, 0.5)]);
    let point = Point { x: 3.0 * PPS, y: 217.0 };
    let gone = tool.input(
        &geometry,
        &press(
            point,
            tool::Held {
                alt: true,
                shift: true,
                ..none
            },
        ),
    );
    assert_eq!(pan_after(&scene, &gone), [(1.0, 0.0)]);
    let reset = tool.input(&geometry, &press_n(point, none, 2));
    assert_eq!(pan_after(&scene, &reset), [(1.0, 0.0), (3.0, 0.0)]);
    // Off the curve a press takes nothing, and a double-click adds.
    let off = Point { x: 5.0 * PPS, y: 255.0 };
    assert_eq!(tool.input(&geometry, &press(off, none)), Out::Nothing);
    assert_eq!(pan_after(&scene, &tool.input(&geometry, &press_n(off, none, 2))).len(), 3);
}

#[test]
fn mouse_import_draws_on_the_pressed_track_and_respects_click_only_and_disabled_modifiers() {
    let scene = scene();
    let binding = |place: &str, held: Held, does: &str| key_bindings::MouseBinding {
        place: place.into(),
        held: held.modifiers(),
        does: does.into(),
    };
    let click = Held {
        alt: true,
        shift: true,
        ctrl: false,
    };
    let (bindings, refused) = Bindings::default().with(&[
        binding("empty_lane", Held::CTRL, "drag.draw_midi"),
        binding("empty_lane.click", click, "click.cursor_free"),
        binding("ruler", Held::CTRL, "drag.ignore"),
        binding("item_lower", Held::NONE, "drag.razor"),
    ]);
    assert!(refused.is_empty());
    let g = geometry();
    let from = Point { x: 810., y: 30. };
    let to = Point { x: 914., y: 95. };
    let ctrl = tool::Held {
        ctrl: true,
        ..Default::default()
    };
    let shift_alt = tool::Held {
        shift: true,
        alt: true,
        ..Default::default()
    };
    assert_eq!(profile(&bindings).pick(&g, from, shift_alt), Some(DRAG));
    scene.borrow_mut().bindings = bindings;
    let mut drag = Drag::new(scene.clone());
    drag.input(&g, &press(from, ctrl));
    drag.input(&g, &Input::Move { at: to, held: ctrl });
    let Out::Commit(edits) = drag.input(&g, &Input::Release { at: to, held: ctrl }) else {
        panic!("expected MIDI item")
    };
    assert!(
        matches!(edits.as_slice(), [Act::Edit(Edit::Project(ProjectAction::Item(ItemAction::AddItem { item })))] if item.track == GUITAR && item.kind == midi_item::KIND)
    );
    drag.input(&g, &press(from, shift_alt));
    let Out::Commit(clicks) = drag.input(&g, &Input::Release { at: from, held: shift_alt }) else {
        panic!("expected cursor")
    };
    assert!(clicks.contains(&Act::Edit(Edit::Timeline(timeline::TimelineAction::SetEditCursor { at: 8.1 }))));
    let body = |y| taken(&scene.borrow(), &g, Point { x: 310., y }, Held::NONE);
    assert!(matches!(body(15.), Some(Grab::Move { .. })));
    assert!(matches!(body(54.), Some(Grab::Razor { .. })));
    let mut ruler = Ruler::new(scene);
    let at = Point { x: 310., y: -110. };
    ruler.input(&g, &press(at, ctrl));
    assert_eq!(ruler.input(&g, &Input::Release { at, held: ctrl }), Out::Nothing);
}

#[test]
fn a_comp_head_selects_only_the_passage_and_moves_it_on_both_nested_tracks() {
    let inner = TrackId(3);
    let right = TrackId(4);
    let mut actions = Vec::<ProjectAction>::new();
    for (id, parent) in [(GUITAR, None), (inner, Some(GUITAR)), (BASS, Some(inner)), (right, Some(inner))] {
        actions.push(
            TrackAction::AddTrack {
                track: Track {
                    parent,
                    ..Track::new(id, "part")
                },
            }
            .into(),
        );
    }
    for track in [BASS, right] {
        actions.push(
            ItemAction::AddItem {
                item: Item::new(ItemId(track.0), track, "audio", 2., 8.),
            }
            .into(),
        );
    }
    let mut scene = Scene {
        project: ProjectState::default().apply_all(&actions).unwrap(),
        pixels_per_second: PPS,
        ..Scene::default()
    };
    scene.timeline.view.folded = vec![GUITAR];
    let mut tool = Drag::new(Rc::new(RefCell::new(scene)));
    let geometry = Geometry {
        view: "arrangement".into(),
        anchors: vec![
            Anchor::new(
                "lane:1",
                "lane",
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 1200.,
                    h: 70.,
                },
            )
            .with("track", Value::Num(1.)),
            Anchor::new(
                "item:folded:1:1:passage:2",
                "item",
                Rect {
                    x: 400.,
                    y: 1.,
                    w: 200.,
                    h: 67.,
                },
            )
            .inside("lane:1")
            .with("start", Value::Num(4.))
            .with("end", Value::Num(6.)),
        ],
        axes: vec![Axis {
            along: Along::X,
            unit: "seconds".into(),
            points: vec![(0., 0.), (PPS, 1.)],
        }],
        ..Geometry::default()
    };
    let at = Point { x: 450., y: 25. };
    let held = tool::Held::default();
    tool.input(&geometry, &press(at, held));
    let areas = [GUITAR, BASS, right]
        .into_iter()
        .map(|track| timeline::RazorArea {
            track,
            range: timeline::Range { start: 4., end: 6. },
        })
        .collect();
    let only = timeline::Pick::Only;
    assert_eq!(
        tool.input(&geometry, &Input::Release { at, held }),
        commit(vec![
            timeline::TimelineAction::SelectItems { items: vec![], how: only }.into(),
            timeline::TimelineAction::SetRazor { areas, how: only }.into()
        ])
    );
    tool.input(&geometry, &press(at, held));
    let Out::Commit(actions) = tool.input(
        &geometry,
        &Input::Release {
            at: Point { x: 1150., y: 25. },
            held,
        },
    ) else {
        panic!("no move")
    };
    let Act::Edit(Edit::Together(batch)) = &actions[0] else {
        panic!("{actions:?}")
    };
    let after = tool.scene.borrow().project.apply_all(batch).unwrap();
    for track in [BASS, right] {
        let mut clips: Vec<_> = after.items.on(track).map(|i| (i.position, i.end())).collect();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(clips, [(2., 4.), (6., 10.), (11., 13.)]);
    }
}

#[test]
fn ruler_edits_preview_snap_and_commit_only_the_mark_on_release() {
    use marker::{MarkId, Marker, MarkerAction as M, Region};
    let scene = scene();
    let flag = MarkId(1);
    let id = MarkId(2);
    let song = scene
        .borrow()
        .project
        .apply_all(&[
            M::AddMarker {
                marker: Marker::new(flag, 1., "In"),
            }
            .into(),
            M::AddRegion {
                region: Region::new(id, 2., 6., "Verse"),
            }
            .into(),
        ])
        .unwrap();
    scene.borrow_mut().project = song.clone();
    scene.borrow_mut().timeline.view.snap = true;
    scene.borrow_mut().timeline.view.grid = timeline::Grid::Note { value: 4, triplet: false };
    let mut bands = Bands::new(scene.clone());
    let mut g = bands_geometry();
    g.anchors.push(
        Anchor::new(
            "band:regions",
            "band",
            Rect {
                x: 0.,
                y: -100.,
                w: 2000.,
                h: 20.,
            },
        )
        .with("band", Value::Text("regions".into())),
    );
    let none = tool::Held::default();
    for (x, y, dx, free, change) in [
        (101., -70., 91., false, M::MoveMarker { id: flag, at: 2. }),
        (101., -70., 25., true, M::MoveMarker { id: flag, at: 1.25 }),
        (201., -90., 101., false, M::SetRegionBounds { id, start: 3., end: 6. }),
        (599., -90., -97., false, M::SetRegionBounds { id, start: 2., end: 5. }),
        (310., -90., 97., false, M::SetRegionBounds { id, start: 3., end: 7. }),
    ] {
        let held = tool::Held { shift: free, ..none };
        assert_eq!(bands.input(&g, &press(Point { x, y }, held)), Out::Nothing);
        let at = Point { x: x + dx, y };
        assert_eq!(
            bands.input(&g, &Input::Move { at, held }),
            Out::Preview {
                actions: vec![Act::MarkDraft(change.clone())],
                readout: None
            }
        );
        assert_eq!(
            bands.input(&g, &Input::Release { at, held }),
            commit(vec![Edit::Project(change.clone().into())])
        );
        assert_eq!(song.items, song.apply(&change.into()).unwrap().items);
    }
    // A level of the section's own goes with it, in the same step.
    let guitar = mixer::StripId::MASTER;
    let level = song.set_fader_over(guitar, Some(0.5), &[automation::Span { from: 2., to: 6. }]);
    let leveled = song.apply(&level.into()).unwrap();
    scene.borrow_mut().project = leveled.clone();
    bands.input(&g, &press(Point { x: 310., y: -90. }, none));
    let at = Point { x: 407., y: -90. };
    let change = M::SetRegionBounds { id, start: 3., end: 7. };
    let rides = leveled.rides_carried(std::slice::from_ref(&change)).expect("its level goes too");
    assert_eq!(
        bands.input(&g, &Input::Release { at, held: none }),
        commit(vec![Edit::Together(vec![change.into(), rides.into()])])
    );
    scene.borrow_mut().project = song.clone();
    let at = Point { x: 310., y: -90. };
    bands.input(&g, &press(at, none));
    assert_eq!(bands.input(&g, &Input::Cancel), Out::Cancel);
    assert_eq!(bands.input(&g, &Input::Release { at, held: none }), Out::Nothing);
    assert_eq!(
        bands.input(&g, &press_n(at, none, 2)),
        Out::Commit(vec![Act::Menu {
            target: Target::Region(id),
            at,
            rename: true
        }])
    );
    g.anchors.retain(|a| a.kind != "band" || a.text("band") != "markers");
    let at = Point { x: 101., y: -90. };
    let mut right = press(at, none);
    if let Input::Press { button, .. } = &mut right {
        *button = tool::Button::Right
    }
    assert_eq!(
        bands.input(&g, &right),
        Out::Commit(vec![Act::Menu {
            target: Target::Marker(flag),
            at,
            rename: false
        }])
    );
}

#[test]
fn envelope_marquee_group_drag_scale_and_copy_keep_point_ids() {
    use automation::{EnvelopeId, PointId};
    let (scene, geometry, mut tool) = pan_lane();
    let none = tool::Held::default();
    let start = Point { x: PPS / 2., y: 207. };
    let end = Point { x: 3.5 * PPS, y: 245. };
    tool.input(&geometry, &press(start, none));
    let Out::Commit(actions) = tool.input(&geometry, &Input::Release { at: end, held: none }) else {
        panic!("selection")
    };
    let [Act::Edit(Edit::Timeline(select))] = actions.as_slice() else {
        panic!("presence only")
    };
    let timeline = scene.borrow().timeline.apply(select).unwrap();
    let set = timeline.presence.envelope_points.clone().unwrap();
    assert_eq!(set.ids, [PointId(1), PointId(2)]);
    scene.borrow_mut().timeline = timeline;
    let on = Point { x: PPS, y: 232. };
    let down = Point { x: PPS, y: 247. };
    tool.input(&geometry, &press(on, none));
    let out = tool.input(&geometry, &Input::Release { at: down, held: none });
    assert_eq!(pan_after(&scene, &out), [(1., -0.5), (3., 0.)]);
    let scene = scene.borrow();
    let project = &scene.project;
    let scale = crate::envelope::key(project, &set, "ArrowDown", tool::Held { shift: true, ..none }).unwrap();
    let scaled = crate::envelope::draft(project, EnvelopeId(7), &scale, 0.).unwrap();
    assert!((scaled.envelope.points[1].value - 0.45).abs() < 1e-6);
    let copy = crate::envelope::Copied::of(project, &set).unwrap();
    let paste = Edit::Project(copy.paste(project, 8.).unwrap().into());
    let pasted = crate::envelope::draft(project, EnvelopeId(7), &paste, 0.).unwrap();
    assert_eq!(pasted.envelope.points.iter().map(|p| p.at).collect::<Vec<_>>(), [1., 3., 8., 10.]);
    let delete = crate::envelope::key(project, &set, "Delete", none).unwrap();
    assert!(
        crate::envelope::draft(project, EnvelopeId(7), &delete, 0.)
            .unwrap()
            .envelope
            .points
            .is_empty()
    );
}

#[test]
fn envelope_keys_start_at_the_cursor_and_extend_in_time_order() {
    use automation::{EnvelopeId, PointId};
    let (scene, _, _) = pan_lane();
    let scene = scene.borrow();
    let project = &scene.project;
    let mut timeline = scene.timeline.clone();
    timeline.presence.edit_cursor = 2.9;
    let Some(Edit::Timeline(start)) = crate::envelope::next_lane(project, &timeline.presence, GUITAR.into()) else {
        panic!("select a lane")
    };
    timeline = timeline.apply(&start).unwrap();
    let set = timeline.presence.envelope_points.as_ref().unwrap();
    assert_eq!(set.ids, [PointId(2)]);
    let Some(Edit::Timeline(extend)) = crate::envelope::key(
        project,
        set,
        "{",
        tool::Held {
            shift: true,
            ..Default::default()
        },
    ) else {
        panic!("extend")
    };
    timeline = timeline.apply(&extend).unwrap();
    let set = timeline.presence.envelope_points.as_ref().unwrap();
    assert_eq!(set.ids, [PointId(2), PointId(1)]);
    let shape = crate::envelope::key(project, set, "3", Default::default()).unwrap();
    let shaped = crate::envelope::draft(project, EnvelopeId(7), &shape, 0.).unwrap();
    assert!(shaped.envelope.points.iter().all(|p| p.shape == curve::Shape::SlowStartEnd));
    assert!(crate::envelope::reveal(project, shaped.envelope.target, None).is_none());
}

#[test]
fn armed_panel_rides_send_the_same_values_as_the_mixer_without_setting_the_balance() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner};
    use mixer_view_model::{gang, gesture, hit::Drag, rides::Rides};
    for (id, target, owner) in [
        (
            mixer::StripId::Track(GUITAR),
            automation::Target::Volume(GUITAR),
            ModeOwner::Track(GUITAR),
        ),
        (mixer::StripId::MASTER, automation::Target::MasterVolume, ModeOwner::Master),
    ] {
        for mode in [Mode::Touch, Mode::Latch, Mode::Write] {
            let scene = scene();

            let envelope = Envelope {
                points: vec![curve::Point::new(0., 0.5)],
                armed: true,
                ..Envelope::new(EnvelopeId(1), target.clone())
            };
            let song = scene
                .borrow()
                .project
                .apply_all(&[
                    ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }),
                    ProjectAction::Automation(AutomationAction::SetTrackMode { owner, mode }),
                ])
                .unwrap();
            let rides = Rides::on(&song, None).at(0.);
            let received = Rc::new(RefCell::new(Vec::new()));
            let points = received.clone();
            let project = song.clone();
            let playing = rides.clone();
            scene.borrow_mut().project = song.clone();
            scene.borrow_mut().writer = Some(PanelWriter {
                playing: Rc::new(move || playing.clone()),
                touch: Rc::new(move |values| {
                    let values = values.unwrap();
                    let written = values
                        .iter()
                        .filter_map(|&(strip, drag, _)| {
                            let at = mixer_view_model::faders::address(&project, None, strip, drag)?;
                            mixer_view_model::modes::is_written(&project, &at).then_some(strip)
                        })
                        .collect();
                    points.borrow_mut().push(values);
                    written
                }),
            });
            let mut panel = Panel::new(scene);
            let mut geometry = panel_geometry();
            if id == mixer::StripId::MASTER {
                let row = geometry.anchors.iter_mut().find(|a| a.kind == "tcp-row").unwrap();
                *row = Anchor::new("tcp:1", "tcp-row", row.rect).with("master", Value::Flag(true));
            }
            let held = tool::Held::default();
            let at = |y| Point { x: -110., y };
            panel.input(&geometry, &press(at(14.), held));
            let mut expected = Vec::new();
            for y in [19., 24., 29.] {
                let value = gesture::drag_gain(0.5, 14., y as f32, false, gesture::Feel::DEFAULT);
                let moved = gang::held_selection(&song, &rides, id, Drag::Volume, value, false, &[]);
                expected.push(vec![(id, Drag::Volume, moved[0].told.unwrap())]);
                if y == 29. {
                    assert_eq!(
                        panel.input(&geometry, &Input::Release { at: at(y), held }),
                        Out::Commit(vec![Act::ReleaseKnob])
                    );
                } else {
                    panel.input(&geometry, &Input::Move { at: at(y), held });
                }
            }
            assert_eq!(*received.borrow(), expected, "{mode:?}");
        }
    }
}

#[test]
fn panel_fx_and_sends_open_without_changing_the_route() {
    let scene = scene();
    let mut panel = Panel::new(scene.clone());
    let down = |x| press(Point { x, y: 12. }, tool::Held::default());
    let field = Rect {
        x: -86.0,
        y: 4.0,
        w: 20.0,
        h: 20.0,
    };
    assert_eq!(
        panel.input(&panel_geometry(), &down(-76.)),
        Out::Commit(vec![Act::AddEffect { track: GUITAR, field }]),
        "none yet: the ones to add, under the button"
    );
    let owner = effect_chains::Owner::Track(GUITAR);
    let (_, added) = mixer_view_model::inserts::add(&scene.borrow().project, owner, "fts:eq").expect("an EQ to add");
    let mixer_view_model::Edit::Project(added) = added else {
        panic!("the project's own: {added:?}")
    };
    let with = scene.borrow().project.apply(&added).expect("added");
    scene.borrow_mut().project = with;
    assert_eq!(
        panel.input(&panel_geometry(), &down(-76.)),
        Out::Commit(vec![Act::Open(Opens::Effects(GUITAR))]),
        "with one, its window"
    );
    assert_eq!(
        panel.input(&panel_geometry(), &down(-16.)),
        Out::Commit(vec![Act::Menu {
            target: Target::Sends(GUITAR),
            at: Point { x: -16., y: 12. },
            rename: false
        }])
    );
}

#[test]
fn lane_header_buttons_arm_bypass_and_hide_without_editing_points() {
    let (scene, mut g, mut tool) = pan_lane();
    let head = Rect {
        x: -343.,
        y: 200.,
        w: 343.,
        h: 64.,
    };
    g.anchors
        .push(Anchor::new("env", "envelope-head", head).with("envelope", Value::Num(7.)));
    let original = scene.borrow().project.automation.get(automation::EnvelopeId(7)).unwrap().clone();
    for (label, x) in [("arm", -310.), ("bypass", -290.), ("hide", -18.)] {
        g.anchors.push(
            Anchor::new(
                label,
                format!("envelope-head@{label}"),
                Rect {
                    x: x - 5.,
                    y: 222.,
                    w: 10.,
                    h: 20.,
                },
            )
            .inside("env"),
        );
        let at = Point { x, y: 232. };
        let keys = tool::Held::default();
        assert_eq!(
            profile(&Bindings::default()).pick_on(&g, at, keys, &tool::Trigger::press(tool::Button::Left, 1)),
            Some(ENVELOPE)
        );
        let Out::Commit(acts) = tool.input(&g, &press(at, keys)) else {
            panic!("{label}")
        };
        let [Act::Edit(Edit::Project(action))] = acts.as_slice() else {
            panic!("{acts:?}")
        };
        let next = scene.borrow().project.apply(action).unwrap();
        let env = next.automation.get(original.id).unwrap();
        assert_eq!(env.points, original.points);
        assert_eq!(env.armed, !original.armed);
        assert_eq!(env.bypassed, if label == "arm" { original.bypassed } else { !original.bypassed });
        assert_eq!(env.visible, label != "hide");
        scene.borrow_mut().project = next;
    }
}

#[test]
fn shift_drag_shows_and_commits_a_tenth_of_the_move() {
    let (scene, geometry, mut tool) = pan_lane();
    let held = tool::Held {
        shift: true,
        ..Default::default()
    };
    let on = Point { x: PPS, y: 232.0 };
    assert_eq!(tool.input(&geometry, &press(on, held)), Out::Nothing);
    let at = Point { x: PPS, y: 247.0 };
    let Out::Preview { readout, .. } = tool.input(&geometry, &Input::Move { at, held }) else {
        panic!("missing preview")
    };
    assert_eq!(readout.as_deref(), Some("5.0 L"));
    let out = tool.input(&geometry, &Input::Release { at, held });
    assert!((pan_after(&scene, &out)[0].1 + 0.05).abs() < 1e-10);
}

#[test]
fn shift_click_at_either_lane_edge_reaches_full_scale() {
    for (y, value) in [(200.5, 1.0), (263.5, -1.0)] {
        let (scene, geometry, mut tool) = pan_lane();
        let held = tool::Held {
            shift: true,
            ..Default::default()
        };
        let at = Point { x: 2.0 * PPS, y };
        tool.input(&geometry, &press(at, held));
        let out = tool.input(&geometry, &Input::Release { at, held });
        assert_eq!(pan_after(&scene, &out)[1], (2.0, value));
    }
}

fn right(at: Point) -> Input {
    let mut press = press(at, tool::Held::default());
    if let Input::Press { button, .. } = &mut press {
        *button = tool::Button::Right;
    }
    press
}

#[test]
fn a_right_click_on_a_clip_selects_it_and_opens_its_menu_there() {
    let scene = scene();
    {
        let mut scene = scene.borrow_mut();
        scene.timeline.presence.edit_cursor = 7.0;
        scene.timeline.view.snap = false;
    }
    let mut tool = Clips::new(scene.clone());
    let geometry = geometry();
    let at = Point { x: 345.0, y: 30.0 };
    let menu = |target, at| Act::Menu { target, at, rename: false };
    let clip = menu(Target::Clip(RIFF, 3.45), at);
    assert_eq!(
        tool.input(&geometry, &right(at)),
        Out::Commit(vec![Act::Edit(crate::gesture::select_item(Some(RIFF), false)), clip.clone()]),
        "selected as by a click, the cursor left alone"
    );
    scene.borrow_mut().timeline.presence.items = vec![RIFF];
    assert_eq!(
        tool.input(&geometry, &right(at)),
        Out::Commit(vec![clip]),
        "selected already: just the menu"
    );
    let empty = Point { x: 345.0, y: 100.0 };
    assert_eq!(
        tool.input(&geometry, &right(empty)),
        Out::Commit(vec![menu(Target::Lane(BASS, 3.45), empty)]),
        "an empty lane: its own, and what's selected stays"
    );
    // What a right press picks up there, by the mouse map's own profile.
    let profile = profile(&Bindings::default());
    let press = tool::Trigger::press(tool::Button::Right, 1);
    for at in [at, empty, Point { x: 201.0, y: 30.0 }] {
        assert_eq!(profile.pick_on(&geometry, at, tool::Held::default(), &press), Some(CLIPS));
    }
}

#[test]
fn a_right_click_near_a_clips_edge_is_never_put_outside_it_by_the_grid() {
    let scene = off_the_grid();
    let mut tool = Clips::new(scene.clone());
    let mut geometry = geometry();
    let clip = geometry.anchors.iter_mut().find(|anchor| anchor.id == "item:10");
    clip.expect("the riff").rect.x = 230.0;
    let (start, end) = {
        let scene = scene.borrow();
        let item = scene.project.items.get(RIFF).expect("the riff");
        (item.position, item.end())
    };
    for seconds in [start + 0.02, end - 0.02] {
        let Out::Commit(asked) = tool.input(&geometry, &right(Point { x: seconds * PPS, y: 30.0 })) else {
            panic!("a menu")
        };
        let Some(Act::Menu {
            target: Target::Clip(RIFF, at),
            ..
        }) = asked.last()
        else {
            panic!("{asked:?}")
        };
        assert!(start < *at && *at < end, "{at} in {start}..{end}");
    }
}

#[test]
fn a_horizontal_slice_takes_every_point_in_time_on_just_this_lane() {
    let (scene, geometry, mut tool) = pan_lane();
    let keys = tool::Held {
        ctrl: true,
        alt: true,
        ..Default::default()
    };
    let at = Point { x: 0.5 * PPS, y: 250. };
    let to = Point { x: 3.5 * PPS, y: 250. };
    for (from, to) in [(at, to), (to, at)] {
        tool.input(&geometry, &press(from, keys));
        let Out::Commit(actions) = tool.input(&geometry, &Input::Release { at: to, held: keys }) else {
            panic!("points")
        };
        let [Act::Edit(Edit::Timeline(select))] = actions.as_slice() else {
            panic!("a selection must not draw a line")
        };
        let after = scene.borrow().timeline.apply(select).unwrap();
        let points = after.presence.envelope_points.unwrap();
        assert_eq!(points.envelope, automation::EnvelopeId(7));
        assert_eq!(points.ids, [automation::PointId(1), automation::PointId(2)]);
        assert!(after.presence.razor.is_empty());
    }
}

#[test]
fn pencil_keeps_the_bend_and_writes_one_ride() {
    let (scene, geometry, mut tool) = pan_lane();
    scene.borrow_mut().timeline.view.snap = false;
    let held = tool::Held {
        ctrl: true,
        ..Default::default()
    };
    let at = |second, y| Point { x: second * PPS, y };
    tool.input(&geometry, &press(at(4., 247.), held));
    for p in [at(4.5, 232.), at(5., 217.), at(5.5, 232.)] {
        let out = tool.input(&geometry, &Input::Move { at: p, held });
        assert!(matches!(out, Out::Preview { .. }));
    }
    let out = tool.input(&geometry, &Input::Release { at: at(6., 247.), held });
    assert!(matches!(&out,Out::Commit(actions) if actions.len()==1));
    assert_eq!(pan_after(&scene, &out), [(1., 0.), (3., 0.5), (4., -0.5), (5., 0.5), (6., -0.5)]);
}

#[test]
fn a_control_drag_on_a_point_stays_on_its_first_axis() {
    let (scene, geometry, mut tool) = pan_lane();
    let held = tool::Held {
        ctrl: true,
        ..Default::default()
    };
    let at = Point { x: PPS, y: 232. };
    tool.input(&geometry, &press(at, held));
    tool.input(
        &geometry,
        &Input::Move {
            at: Point { x: PPS + 1., y: 241. },
            held,
        },
    );
    let out = tool.input(
        &geometry,
        &Input::Release {
            at: Point { x: 2. * PPS, y: 247. },
            held,
        },
    );
    assert_eq!(pan_after(&scene, &out), [(1., -0.5), (3., 0.5)]);
}

#[test]
fn the_pencil_fills_grid_lines_and_replaces_what_it_crosses_going_back() {
    let (scene, geometry, mut tool) = pan_lane();
    {
        let mut scene = scene.borrow_mut();
        scene.timeline.view.snap = true;
        scene.timeline.view.grid = timeline::Grid::Note { value: 4, triplet: false };
    }
    let held = tool::Held {
        ctrl: true,
        ..Default::default()
    };
    let at = |second, y| Point { x: second * PPS, y };
    tool.input(&geometry, &press(at(4., 247.), held));
    tool.input(&geometry, &Input::Move { at: at(6., 217.), held });
    let out = tool.input(&geometry, &Input::Release { at: at(5., 247.), held });
    let result = pan_after(&scene, &out);
    assert_eq!(&result[2..], &[(4., -0.5), (4.5, -0.25), (5., -0.5), (5.5, 0.), (6., 0.5)]);
}

#[test]
fn the_straight_line_ignores_a_wobble_and_cancel_drops_the_pencil() {
    let (scene, geometry, mut tool) = pan_lane();
    let at = |second, y| Point { x: second * PPS, y };
    let held = tool::Held {
        ctrl: true,
        ..Default::default()
    };
    tool.input(&geometry, &press(at(4., 247.), held));
    tool.input(&geometry, &Input::Move { at: at(5., 217.), held });
    assert_eq!(tool.input(&geometry, &Input::Cancel), Out::Cancel);
    assert_eq!(tool.input(&geometry, &Input::Release { at: at(6., 247.), held }), Out::Nothing);
    let held = tool::Held { shift: true, ..held };
    tool.input(&geometry, &press(at(4., 247.), held));
    tool.input(&geometry, &Input::Move { at: at(5., 217.), held });
    let out = tool.input(&geometry, &Input::Release { at: at(6., 247.), held });
    assert_eq!(pan_after(&scene, &out), [(1., 0.), (3., 0.5), (4., -0.5), (6., -0.5)]);
}

#[test]
fn raising_a_segment_moves_both_ends_without_adding_a_point() {
    let (scene, geometry, mut tool) = pan_lane();
    let held = tool::Held {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    let at = Point { x: 2. * PPS, y: 224.5 };
    tool.input(&geometry, &press(at, held));
    let out = tool.input(
        &geometry,
        &Input::Release {
            at: Point {
                x: at.x + 20.,
                y: at.y - 6.,
            },
            held,
        },
    );
    assert_eq!(pan_after(&scene, &out), [(1., 0.2), (3., 0.7)]);
}

#[test]
fn the_shared_edge_moves_both_sides_unless_alt_is_held() {
    use marker::{MarkId, Marker, MarkerAction as M, Region};
    let scene = scene();
    let song = scene
        .borrow()
        .project
        .apply_all(&[
            M::AddRegion {
                region: Region::new(MarkId(5), 1., 3., "A"),
            }
            .into(),
            M::AddRegion {
                region: Region::new(MarkId(6), 3., 6., "B"),
            }
            .into(),
            M::AddMarker {
                marker: Marker::new(MarkId(7), 1., "In"),
            }
            .into(),
        ])
        .unwrap();
    scene.borrow_mut().project = song.clone();
    let mut bands = Bands::new(scene);
    let mut g = bands_geometry();
    g.anchors.push(
        Anchor::new(
            "band:regions",
            "band",
            Rect {
                x: 0.,
                y: -100.,
                w: 2000.,
                h: 20.,
            },
        )
        .with("band", Value::Text("regions".into())),
    );
    for alt in [false, true] {
        let held = tool::Held {
            alt,
            shift: true,
            ..Default::default()
        };
        bands.input(&g, &press(Point { x: 300., y: -90. }, held));
        let Out::Commit(acts) = bands.input(
            &g,
            &Input::Release {
                at: Point { x: 400., y: -90. },
                held,
            },
        ) else {
            panic!("edge edit")
        };
        let after = match &acts[..] {
            [Act::Edit(Edit::Together(actions))] => song.apply_all(actions).unwrap(),
            [Act::Edit(Edit::Project(action))] => song.apply(action).unwrap(),
            _ => panic!("one step"),
        };
        assert_eq!(after.marks.region(MarkId(5)).unwrap().end, if alt { 3. } else { 4. });
        assert_eq!(after.marks.region(MarkId(6)).unwrap().start, 4.);
    }
    let held = tool::Held {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    bands.input(&g, &press(Point { x: 100., y: -70. }, held));
    assert_eq!(
        bands.input(
            &g,
            &Input::Release {
                at: Point { x: 200., y: -70. },
                held
            }
        ),
        commit(vec![Edit::Project(
            M::AddMarker {
                marker: Marker::new(MarkId(8), 2., "In")
            }
            .into()
        )])
    );
}

#[test]
fn a_control_drag_of_a_row_copies_it_at_the_drop_in_one_step() {
    let scene = scene();
    let held = tool::Held {
        ctrl: true,
        ..Default::default()
    };
    let geometry = panel_geometry();
    let mut panel = Panel::new(scene.clone());
    panel.input(&geometry, &press(Point { x: -199., y: 10. }, held));
    panel.input(
        &geometry,
        &Input::Move {
            at: Point { x: -199., y: 350. },
            held,
        },
    );
    let Out::Commit(acts) = panel.input(
        &geometry,
        &Input::Release {
            at: Point { x: -199., y: 390. },
            held,
        },
    ) else {
        panic!("a copy")
    };
    let Act::Edit(Edit::Together(actions)) = &acts[0] else {
        panic!("one undo")
    };
    let song = scene.borrow().project.apply_all(actions).unwrap();
    assert_eq!(song.tracks.all().len(), 3);
    assert_eq!(song.tracks.all()[2].name, "Guitar 2");
    assert_eq!(song.items.on(song.tracks.all()[2].id).count(), 1);
}

#[test]
fn theme_edge_margin_follows_the_declared_reach() {
    let mut geo = geometry();
    geo.anchors[3].rect.x = 185.;
    geo.anchors[3].rect.w = 30.;
    assert_eq!(edge_margin(&geo.anchors[2], &geo.anchors[3]), 15.);
    assert_eq!(edge_margin(&geo.anchors[2], &geo.anchors[4]), 6.);
    geo.anchors[4].rect.x = 598.;
    geo.anchors[4].rect.w = 4.;
    assert_eq!(edge_margin(&geo.anchors[2], &geo.anchors[4]), 2.);
}

#[test]
fn every_factory_binding_reaches_its_tool_with_the_declared_modifiers_and_count() {
    let bindings = Bindings::default();
    let map = profile(&bindings);
    for row in &bindings.drags {
        assert_eq!(bindings.does(row.place, row.held), Some(row.does));
        for kind in kinds(row.place) {
            let keys = tool::Held {
                shift: row.held.shift,
                ctrl: row.held.ctrl,
                alt: row.held.alt,
                meta: false,
            };
            assert!(
                map.picks.iter().any(|pick| pick.over == *kind
                    && pick.held == Some(keys)
                    && pick.on == tool::Trigger::press(tool::Button::Left, 1)
                    && pick.tool == DRAG),
                "{row:?}"
            );
        }
    }
    let at = Point { x: 2., y: 2. };
    for row in &map.picks {
        let geo = Geometry {
            anchors: vec![Anchor::new(
                "target",
                row.over.clone(),
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 10.,
                    h: 10.,
                },
            )],
            ..Default::default()
        };
        let mut inputs = vec![row.on.clone()];
        if let tool::Trigger::Press { button, clicks: None } = row.on {
            inputs = vec![tool::Trigger::press(button, 1), tool::Trigger::press(button, 2)];
        }
        for input in inputs {
            let keys = row.held.unwrap_or_default();
            assert_eq!(map.pick_on(&geo, at, keys, &input), Some(row.tool.as_str()), "{row:?}");
        }
    }
}

/// The riff held and moved to `x`: what the drag does.
fn dragged_against(tool: &mut Drag, x: f64) -> Out<Act> {
    tool.input(
        &geometry(),
        &Input::Move {
            at: Point { x, y: 30.0 },
            held: tool::Held::default(),
        },
    )
}

fn in_sams_hand(scene: &SceneRef, key: &str) {
    scene.borrow_mut().in_hand = vec![crate::people::InHand {
        item: RIFF,
        by: "Sam".to_owned(),
        key: key.to_owned(),
    }];
}

#[test]
fn an_item_someone_else_drags_isnt_dragged_here() {
    let scene = scene();
    scene.borrow_mut().me = "1-1".to_owned();
    in_sams_hand(&scene, "2-1");
    let mut tool = Drag::new(scene.clone());
    let at = Point { x: 300.0, y: 30.0 };
    tool.input(&geometry(), &press(at, tool::Held::default()));
    assert_eq!(
        dragged_against(&mut tool, 350.0),
        Out::Cancel,
        "they had it first, whoever they are"
    );
    assert_eq!(scene.borrow_mut().refused.take().map(|held| held.by).as_deref(), Some("Sam"));
    assert_eq!(scene.borrow().gesture, None, "nothing of it is told or drawn");
    assert_eq!(dragged_against(&mut tool, 400.0), Out::Nothing);
    // A click on it still selects it.
    tool.input(&geometry(), &press(at, tool::Held::default()));
    let clicked = tool.input(
        &geometry(),
        &Input::Release {
            at,
            held: tool::Held::default(),
        },
    );
    assert!(matches!(clicked, Out::Commit(_)), "{clicked:?}");
}

#[test]
fn of_two_who_take_an_item_at_once_every_window_leaves_it_to_the_same_one() {
    let after_both_hear = |me: &str, them: &str| {
        let scene = scene();
        scene.borrow_mut().me = me.to_owned();
        let mut tool = Drag::new(scene.clone());
        tool.input(&geometry(), &press(Point { x: 300.0, y: 30.0 }, tool::Held::default()));
        assert!(
            matches!(dragged_against(&mut tool, 350.0), Out::Preview { .. }),
            "neither has heard"
        );
        in_sams_hand(&scene, them);
        matches!(dragged_against(&mut tool, 360.0), Out::Preview { .. })
    };
    assert_eq!((after_both_hear("1-1", "2-1"), after_both_hear("2-1", "1-1")), (true, false));
}

/// The pan lane with the multi-tool on, over 1 s to 3 s.
fn zoned_lane() -> (SceneRef, Geometry, Envelope) {
    let (scene, geometry, tool) = pan_lane();
    {
        let mut scene = scene.borrow_mut();
        scene.multi_tool = true;
        scene.timeline.presence.time_selection = Some(timeline::Range { start: 1.0, end: 3.0 });
    }
    (scene, geometry, tool)
}

/// The middle of `zone`, and the press on it.
fn on_zone(tool: &Envelope, geometry: &Geometry, zone: &str) -> (Point, Input) {
    let mark = tool.marks(geometry).into_iter().find(|mark| mark.name.ends_with(zone)).expect(zone);
    let at = Point {
        x: mark.rect.x + mark.rect.w / 2.0,
        y: mark.rect.y + mark.rect.h / 2.0,
    };
    let Input::Press {
        anchors,
        held,
        button,
        clicks,
        ..
    } = press(at, tool::Held::default())
    else {
        unreachable!()
    };
    let mark = Some(mark.name);
    (
        at,
        Input::Press {
            at,
            mark,
            anchors,
            held,
            button,
            clicks,
        },
    )
}

/// `zone` dragged by (`dx`, `dy`): what it shows on the way and what it
/// commits.
fn zone_dragged(tool: &mut Envelope, geometry: &Geometry, zone: &str, (dx, dy): (f64, f64)) -> (Out<Act>, Out<Act>) {
    let (from, pressed) = on_zone(tool, geometry, zone);
    tool.input(geometry, &pressed);
    let (at, held) = (
        Point {
            x: from.x + dx,
            y: from.y + dy,
        },
        tool::Held::default(),
    );
    (
        tool.input(geometry, &Input::Move { at, held }),
        tool.input(geometry, &Input::Release { at, held }),
    )
}

#[test]
fn the_multi_tools_zones_shape_the_curve_in_the_time_selected() {
    let (scene, geometry, mut tool) = zoned_lane();
    // A quarter of the lane is half a pan's side.
    let (shown, done) = zone_dragged(&mut tool, &geometry, "tilt-left", (0.0, -16.0));
    assert_eq!(
        pan_after(&scene, &done),
        [(1.0, 0.0), (1.0, 0.5), (3.0, 0.5)],
        "up to the selection the curve is as it was"
    );
    let Out::Preview { actions, readout } = shown else {
        panic!("shown")
    };
    let [Act::Draft(draft)] = actions.as_slice() else {
        panic!("drawn: {actions:?}")
    };
    assert_eq!(draft.envelope.value_at(1.0), Some(0.5), "the lane as letting go would leave it");
    assert_eq!(readout.as_deref(), Some("Tilt +25 %"));
    let (_, done) = zone_dragged(&mut tool, &geometry, "stretch-right", (-1.0 * PPS, 0.0));
    assert_eq!(
        pan_after(&scene, &done),
        [(1.0, 0.0), (2.0, 0.5), (3.0, 0.5)],
        "drawn in, the curve still leaves the selection where it did"
    );
}

#[test]
fn a_zone_never_runs_over_points_outside_what_it_holds() {
    let (scene, geometry, mut tool) = zoned_lane();
    let further = automation::AutomationAction::AddPoint {
        id: automation::EnvelopeId(7),
        point: curve::Point::new(3.5, -0.5),
    };
    let project = scene.borrow().project.apply(&further.into()).expect("a point");
    scene.borrow_mut().project = project;
    let (_, done) = zone_dragged(&mut tool, &geometry, "move", (PPS, 0.0));
    assert_eq!(done, Out::Cancel, "it would land on the point at 3.5 s");
    let (_, done) = zone_dragged(&mut tool, &geometry, "tilt-left", (0.0, -16.0));
    assert_eq!(pan_after(&scene, &done), [(1.0, 0.0), (1.0, 0.5), (3.0, 0.5), (3.5, -0.5)]);
}

#[test]
fn points_selected_one_by_one_are_moved_and_stay_themselves() {
    let (scene, geometry, mut tool) = zoned_lane();
    let ids = scene
        .borrow()
        .project
        .automation
        .get(automation::EnvelopeId(7))
        .expect("it")
        .point_ids
        .clone();
    assert_eq!(ids.len(), 2, "both have an id");
    scene.borrow_mut().timeline.presence.envelope_points = Some(automation::PointSet {
        envelope: automation::EnvelopeId(7),
        ids: ids.clone(),
    });
    let (_, done) = zone_dragged(&mut tool, &geometry, "move", (PPS, 0.0));
    let Out::Commit(acts) = done else { panic!("committed: {done:?}") };
    let [Act::Edit(Edit::Together(actions))] = acts.as_slice() else {
        panic!("one step of undo: {acts:?}")
    };
    let after = scene.borrow().project.apply_all(actions).expect("applies");
    let lane = after.automation.get(automation::EnvelopeId(7)).expect("it");
    assert_eq!(lane.point_ids, ids);
    assert_eq!(lane.points.iter().map(|point| point.at).collect::<Vec<_>>(), [2.0, 4.0]);
}

#[test]
fn off_the_multi_tool_is_not_there_and_a_switch_has_none() {
    let (scene, geometry, tool) = zoned_lane();
    scene.borrow_mut().multi_tool = false;
    assert!(tool.marks(&geometry).is_empty());
    scene.borrow_mut().multi_tool = true;
    scene.borrow_mut().timeline.presence.time_selection = None;
    assert!(tool.marks(&geometry).is_empty(), "nothing selected, nothing to take hold of");
}

/// A zone dragged, checked against the tool contract's promises.
struct ZoneRig(Envelope, Geometry);

impl tool_conformance::Rig for ZoneRig {
    type Tool = Envelope;
    fn tool(&mut self) -> &mut Envelope {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        self.1.clone()
    }
    fn start(&self) -> Vec<Input> {
        let (at, pressed) = on_zone(&self.0, &self.1, "scale-top");
        let held = tool::Held::default();
        vec![
            pressed,
            Input::Move {
                at: Point { y: at.y - 9.0, ..at },
                held,
            },
        ]
    }
    fn finish(&self) -> Input {
        let (at, _) = on_zone(&self.0, &self.1, "scale-top");
        Input::Release {
            at: Point { y: at.y - 9.0, ..at },
            held: tool::Held::default(),
        }
    }
}

mod zones {
    use super::*;

    fn zone_rig() -> ZoneRig {
        let (_, geometry, tool) = zoned_lane();
        ZoneRig(tool, geometry)
    }

    tool_conformance::suite!(zone_rig);
}
