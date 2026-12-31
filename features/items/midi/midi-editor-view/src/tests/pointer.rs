//! The MIDI editor's pointer as a tool, and its mouse map: each gesture as
//! a pure function of a scene, what a rebinding changes, and the tool
//! contract's promises (`tool_conformance`).

use std::{cell::RefCell, rc::Rc};

use item::ItemId;
use key_bindings::{Modifiers, MouseBinding, UNBOUND};
use midi_editor::{Asks, MidiEditorAction};
use midi_item::{MidiItem, MidiItemAction, Note, NoteId};
use tool::{Held, Input, Out, Point, Tool};

use crate::model::bar::{self, Button, Says};
use crate::model::camera::Camera;
use crate::model::gesture::selection_action;
use crate::model::layout::{BAR_H, KEYS_W, Layout, RULER_H, VELOCITY_H};
use crate::model::mouse::{Does, MidiBindings, MidiMap, Place};
use crate::model::pointer::{Act, Edit, MidiTool, Scene, SceneRef};

const ITEM: ItemId = ItemId(7);

/// One note, C4 for a quarter from the start, in an 800 by 600 editor
/// whose camera draws a quarter 80 pixels wide and a row 12 tall.
fn scene(mouse: MidiBindings) -> SceneRef {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
    Rc::new(RefCell::new(Scene {
        item: ITEM,
        content: Rc::new(content),
        mouse: MidiMap(Rc::new(RefCell::new((0, mouse)))),
        body: Layout {
            keys: KEYS_W,
            width: 800.0,
            height: 600.0 - BAR_H,
            lanes: Vec::new(),
            bar: BAR_H,
            ruler: RULER_H,
            velocity: VELOCITY_H,
            bands: 0.0,
            staff: 0.0,
        },
        cam: Camera {
            zoom: 80.0,
            row: 12.0,
            left: 0.0,
            top: 96.0,
            lines: 128.0,
            first: 0.0,
        },
        ..Scene::default()
    }))
}

/// The middle of C4's row at `x` pixels into the roll, in the editor's pixels.
fn on_c4(x: f64) -> Point {
    let cam = Camera {
        zoom: 80.0,
        row: 12.0,
        left: 0.0,
        top: 96.0,
        lines: 128.0,
        first: 0.0,
    };
    Point {
        x: KEYS_W + x,
        y: BAR_H + RULER_H + cam.y_of(60) + 6.0,
    }
}

fn press(at: Point, held: Held, clicks: u8) -> Input {
    Input::Press {
        at,
        mark: None,
        anchors: Vec::new(),
        held,
        button: tool::Button::Left,
        clicks,
    }
}

fn drag(tool: &mut MidiTool, from: Point, to: Point, held: Held) -> Out<Act> {
    let geometry = tool::Geometry::default();
    tool.input(&geometry, &press(from, held, 1));
    tool.input(&geometry, &Input::Move { at: to, held });
    tool.input(&geometry, &Input::Release { at: to, held })
}

fn mine(place: Place, held: Modifiers, does: &str) -> MouseBinding {
    MouseBinding {
        place: place.name().into(),
        held,
        does: does.into(),
    }
}

#[test]
fn a_note_dragged_a_beat_later_is_one_move_previewed_until_let_go() {
    let mut tool = MidiTool::new(scene(MidiBindings::default()));
    let geometry = tool::Geometry::default();
    let pressed = tool.input(&geometry, &press(on_c4(40.0), Held::NONE, 1));
    assert!(matches!(pressed, Out::Preview { .. }), "{pressed:?}");
    let moved = tool.input(
        &geometry,
        &Input::Move {
            at: on_c4(120.0),
            held: Held::NONE,
        },
    );
    assert!(
        matches!(&moved, Out::Preview { actions, .. } if matches!(actions.as_slice(), [Act::Drag(_)])),
        "{moved:?}"
    );
    let done = tool.input(
        &geometry,
        &Input::Release {
            at: on_c4(120.0),
            held: Held::NONE,
        },
    );
    let Out::Commit(acts) = done else { panic!("committed: {done:?}") };
    assert_eq!(
        acts.first(),
        Some(&Act::Edit(Edit::Item(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![NoteId(1)].into(),
            ticks: 960,
            semitones: 0
        })))
    );
}

#[test]
fn a_rebinding_of_the_notes_plain_drag_to_copy_copies() {
    let (mouse, unapplied) = MidiBindings::default().with(&[mine(Place::Note, Modifiers::default(), "midi.copy_note")]);
    assert!(unapplied.is_empty(), "{unapplied:?}");
    let mut tool = MidiTool::new(scene(mouse));
    let Out::Commit(acts) = drag(&mut tool, on_c4(40.0), on_c4(120.0), Held::NONE) else {
        panic!("committed")
    };
    assert!(
        matches!(
            acts.first(),
            Some(Act::Edit(Edit::Item(MidiItemAction::CopyNotes { ticks: 960, .. })))
        ),
        "{acts:?}"
    );
}

#[test]
fn an_unbound_place_takes_nothing() {
    let (mouse, _) = MidiBindings::default().with(&[mine(Place::Empty, Modifiers::default(), UNBOUND)]);
    let mut tool = MidiTool::new(scene(mouse));
    let empty = on_c4(400.0);
    assert_eq!(
        tool.input(&tool::Geometry::default(), &press(empty, Held::NONE, 1)),
        Out::Nothing,
        "no marquee: the plain drag on the empty roll is unbound"
    );
}

#[test]
fn alt_drag_on_the_empty_roll_draws_and_alt_shift_draws_off_the_grid() {
    let alt = Held { alt: true, ..Held::NONE };
    let mut tool = MidiTool::new(scene(MidiBindings::default()));
    let Out::Commit(acts) = drag(&mut tool, on_c4(250.0), on_c4(320.0), alt) else {
        panic!("drew")
    };
    let Some(Act::Edit(Edit::Item(MidiItemAction::AddNotes { notes, .. }))) = acts.first() else {
        panic!("{acts:?}")
    };
    assert_eq!(
        (notes[0].note.start, notes[0].note.length),
        (2880, 960),
        "from the cell pressed, on the grid"
    );
    let free = Held { shift: true, ..alt };
    let Out::Commit(acts) = drag(&mut tool, on_c4(250.0), on_c4(330.0), free) else {
        panic!("drew")
    };
    let Some(Act::Edit(Edit::Item(MidiItemAction::AddNotes { notes, .. }))) = acts.first() else {
        panic!("{acts:?}")
    };
    assert_eq!(notes[0].note.start, 3000, "where it was pressed");
}

#[test]
fn a_double_click_on_a_note_erases_it_and_with_shift_selects_its_pitch() {
    let mut tool = MidiTool::new(scene(MidiBindings::default()));
    let geometry = tool::Geometry::default();
    let erased = tool.input(&geometry, &press(on_c4(40.0), Held::NONE, 2));
    assert!(
        matches!(&erased, Out::Commit(acts) if matches!(acts.first(), Some(Act::Edit(Edit::Item(MidiItemAction::RemoveNotes { .. }))))),
        "{erased:?}"
    );
    let similar = tool.input(&geometry, &press(on_c4(40.0), Held { shift: true, ..Held::NONE }, 2));
    assert!(
        matches!(&similar, Out::Commit(acts) if matches!(acts.as_slice(), [Act::Edit(Edit::Select(_))])),
        "{similar:?}"
    );
}

#[test]
fn the_wheel_does_what_the_map_says() {
    let mut tool = MidiTool::new(scene(MidiBindings::default()));
    let wheel = |held| Input::Wheel {
        at: on_c4(100.0),
        lines: -1.0,
        across: 0.0,
        held,
    };
    let zoom_of = |out: Out<Act>| match out {
        Out::Commit(acts) => match acts.as_slice() {
            [Act::Edit(Edit::View(MidiEditorAction::SetMidiCamera { camera: Some(camera) }))] => (camera.zoom, camera.top),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let (zoom, _) = zoom_of(tool.input(&tool::Geometry::default(), &wheel(Held { ctrl: true, ..Held::NONE })));
    assert_eq!(zoom, 100.0, "ctrl: zoomed across");
    let (zoom, top) = zoom_of(tool.input(&tool::Geometry::default(), &wheel(Held::NONE)));
    assert_eq!((zoom, top), (80.0, 99.0), "plain: up three rows");
    let (mouse, _) = MidiBindings::default().with(&[mine(Place::Wheel, Modifiers::default(), "midi.zoom_time")]);
    let mut rebound = MidiTool::new(scene(mouse));
    assert_eq!(
        zoom_of(rebound.input(&tool::Geometry::default(), &wheel(Held::NONE))).0,
        100.0,
        "rebound: the plain wheel zooms"
    );
}

#[test]
fn a_tool_bar_button_is_a_view_action() {
    let scene = scene(MidiBindings::default());
    let shown = midi_editor::MidiView::default();
    scene.borrow_mut().bar = bar::lay(&shown, &Asks::Nothing, &Says::default(), 1280.0).buttons;
    let middle = |button: Button| {
        let scene = scene.borrow();
        let placed = scene.bar.iter().find(|placed| placed.button == button).expect("on the bar");
        placed.x + placed.w / 2.0
    };
    let (eighth, snap) = (middle(Button::Grid(480)), middle(Button::Snap));
    let mut tool = MidiTool::new(scene.clone());
    let at = |x| press(Point { x, y: BAR_H / 2.0 }, Held::NONE, 1);
    assert_eq!(
        tool.input(&tool::Geometry::default(), &at(eighth)),
        Out::Commit(vec![Act::Edit(Edit::View(MidiEditorAction::SetMidiGrid { ticks: 480 }))])
    );
    assert_eq!(
        tool.input(&tool::Geometry::default(), &at(snap)),
        Out::Commit(vec![Act::Edit(Edit::View(MidiEditorAction::ToggleMidiSnap))])
    );
}

#[test]
fn a_change_the_editor_cannot_do_is_said_and_another_surfaces_place_is_left_alone() {
    let (mouse, unapplied) = MidiBindings::default().with(&[
        mine(Place::Velocity, Modifiers::default(), "midi.draw_note"),
        mine(Place::Note, Modifiers::default(), "drag.razor"),
        MouseBinding {
            place: "item_edge".into(),
            held: Modifiers::default(),
            does: "drag.trim".into(),
        },
    ]);
    assert_eq!(unapplied.len(), 2, "{unapplied:?}");
    assert_eq!(
        mouse.find(Place::Note, Default::default()),
        None,
        "your change took the factory's away, even unapplied"
    );
    assert!(!MidiBindings::owns("item_edge") && MidiBindings::owns("midi.note_edge"));
}

#[test]
fn every_place_offers_what_the_factory_binds_there_and_every_name_reads_back() {
    let factory = MidiBindings::default();
    for binding in &factory.bindings {
        assert!(binding.place.offers().contains(&binding.does), "{binding:?}");
    }
    for does in Does::ALL {
        assert_eq!(Does::named(does.name()), Some(does));
    }
    for place in Place::ALL {
        assert_eq!(Place::named(place.name()), Some(place));
        // In an item what isn't bound of its own is as in the editor.
        let plain = if place == Place::InlineNote { Place::Note } else { place };
        assert!(
            factory.find(plain, Default::default()).is_some(),
            "{} has a plain gesture",
            place.name()
        );
    }
    assert_eq!(MidiBindings::places().len(), Place::ALL.len());
    assert_eq!(factory.rows().len(), factory.bindings.len());
}

/// Two notes on C4 a beat each, the second straight after the first, and
/// one on D4 over both; `with` changes what the editor shows.
fn drawn(with: impl FnOnce(&mut midi_editor::MidiView)) -> SceneRef {
    let scene = scene(MidiBindings::default());
    {
        let mut scene = scene.borrow_mut();
        let mut content = MidiItem::new();
        content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
        content.notes.insert(NoteId(2), Note::new(960, 960, 60, 100));
        content.notes.insert(NoteId(3), Note::new(0, 1920, 62, 100));
        scene.content = Rc::new(content);
        with(&mut scene.view);
    }
    scene
}

/// What a drag of `drawn` with `tool` in hand asks for of the item.
fn stroked(tool: midi_editor::MidiTool, from: Point, to: Point) -> Vec<Act> {
    let mut pointer = MidiTool::new(drawn(|view| view.tool = tool));
    match drag(&mut pointer, from, to, Held::NONE) {
        Out::Commit(acts) => acts,
        Out::Nothing => Vec::new(),
        other => panic!("let go: {other:?}"),
    }
}

/// `at` moved `rows` up.
fn up(at: Point, rows: f64) -> Point {
    Point {
        y: at.y - 12.0 * rows,
        ..at
    }
}

fn edit(acts: &[Act]) -> MidiItemAction {
    match acts.first() {
        Some(Act::Edit(Edit::Item(action))) => action.clone(),
        other => panic!("one edit: {other:?}"),
    }
}

#[test]
fn a_tool_drawn_over_the_roll_is_one_edit_of_every_note_it_went_over() {
    use midi_editor::MidiTool as T;
    let (from, to) = (on_c4(20.0), on_c4(120.0));
    let both: midi_item::filter::Target = vec![NoteId(1), NoteId(2)].into();
    assert_eq!(
        edit(&stroked(T::Erase, from, to)),
        MidiItemAction::RemoveNotes {
            id: ITEM,
            notes: both.clone()
        }
    );
    assert_eq!(
        edit(&stroked(T::Mute, from, to)),
        MidiItemAction::SetNotesMuted {
            id: ITEM,
            notes: both.clone(),
            muted: true
        }
    );
    assert!(matches!(edit(&stroked(T::Glue, from, to)), MidiItemAction::GlueNotes { notes, .. } if notes == both));
    assert!(
        matches!(edit(&stroked(T::Glue, from, from)), MidiItemAction::GlueNotes { notes, .. } if notes == both),
        "a click joins the next on its pitch"
    );
    assert!(
        stroked(T::Erase, on_c4(300.0), on_c4(400.0)).is_empty(),
        "nothing there, nothing asked"
    );
}

#[test]
fn the_knife_cuts_every_row_it_goes_down_at_one_time() {
    use midi_editor::MidiTool as T;
    let cut = edit(&stroked(T::Split, on_c4(41.0), up(on_c4(41.0), 2.0)));
    let MidiItemAction::SplitNotesAt { notes, at, .. } = cut else {
        panic!("{cut:?}")
    };
    assert_eq!((notes, at), (vec![NoteId(1), NoteId(3)].into(), vec![480]), "on the grid");
}

#[test]
fn paint_fills_each_cell_once_and_keeps_to_the_scale() {
    use midi_editor::{Dial, MidiTool as T};
    let painted = edit(&stroked(T::Paint, up(on_c4(5.0), 5.0), up(on_c4(75.0), 5.0)));
    let MidiItemAction::AddNotes { notes, .. } = painted else {
        panic!("{painted:?}")
    };
    let starts: Vec<i64> = notes.iter().map(|new| new.note.start).collect();
    assert_eq!(starts, vec![0, 240, 480, 720], "a sixteenth a cell");
    assert!(notes.iter().all(|new| new.note.pitch == 65));
    let mut tool = MidiTool::new(drawn(|view| {
        view.tool = T::Paint;
        view.dials.insert(Dial::ScaleLock, 1.0);
    }));
    // C#4's row in C major: the C below it, where there's already a note.
    let on_c_sharp = up(on_c4(200.0), 1.0);
    let Out::Commit(acts) = drag(&mut tool, on_c_sharp, on_c_sharp, Held::NONE) else {
        panic!("painted")
    };
    let MidiItemAction::AddNotes { notes, .. } = edit(&acts) else {
        panic!("{acts:?}")
    };
    assert_eq!(notes[0].note.pitch, 60, "the nearest in the scale");
}

#[test]
fn the_loudness_tool_dragged_up_is_louder_and_the_lasso_holds_what_it_goes_round() {
    use midi_editor::MidiTool as T;
    let louder = edit(&stroked(T::Loudness, on_c4(20.0), up(on_c4(20.0), 5.0)));
    assert!(
        matches!(&louder, MidiItemAction::NudgeVelocity { notes, by: 20, .. } if *notes == vec![NoteId(1)].into()),
        "{louder:?}"
    );
    let mut tool = MidiTool::new(drawn(|view| view.tool = T::Lasso));
    let geometry = tool::Geometry::default();
    // Round the first C4, over empty roll only.
    tool.input(&geometry, &press(up(on_c4(1.0), 1.0), Held::NONE, 1));
    for at in [up(on_c4(76.0), 1.0), up(on_c4(76.0), -1.0), up(on_c4(1.0), -1.0)] {
        tool.input(&geometry, &Input::Move { at, held: Held::NONE });
    }
    let done = tool.input(
        &geometry,
        &Input::Release {
            at: up(on_c4(1.0), 1.0),
            held: Held::NONE,
        },
    );
    assert_eq!(
        done,
        Out::Commit(vec![Act::Edit(Edit::Select(selection_action(ITEM, &[NoteId(1)].into())))])
    );
}

#[test]
fn a_tool_held_is_in_hand_over_the_one_picked() {
    use midi_editor::MidiTool as T;
    let mut tool = MidiTool::new(drawn(|view| view.held_tool = Some(T::Erase)));
    let Out::Commit(acts) = drag(&mut tool, on_c4(20.0), on_c4(20.0), Held::NONE) else {
        panic!("erased")
    };
    assert!(matches!(edit(&acts), MidiItemAction::RemoveNotes { .. }));
}

#[test]
fn the_ruler_dragged_selects_what_starts_there() {
    let mut tool = MidiTool::new(drawn(|_| {}));
    let on_ruler = |x: f64| Point {
        x: KEYS_W + x,
        y: BAR_H + RULER_H / 2.0,
    };
    let done = drag(&mut tool, on_ruler(80.0), on_ruler(160.0), Held::NONE);
    assert_eq!(
        done,
        Out::Commit(vec![Act::Edit(Edit::Select(selection_action(ITEM, &[NoteId(2)].into())))])
    );
}

#[test]
fn a_dial_dragged_turns_and_twice_pressed_goes_back() {
    use midi_editor::{Dial, Panel};
    let scene = drawn(|view| view.panel = Some(Panel::Transpose));
    let at = {
        let mut scene = scene.borrow_mut();
        let laid = bar::lay(&scene.view, &Asks::Nothing, &Says::default(), 800.0);
        assert_eq!(laid.height, 2.0 * BAR_H, "the panel's row under the bar");
        scene.body.bar = laid.height;
        scene.bar = laid.buttons;
        let placed = scene
            .bar
            .iter()
            .find(|placed| placed.button == Button::Dial(Dial::TransposeSemitones))
            .expect("the panel's dial");
        Point {
            x: placed.x + 4.0,
            y: placed.y + 6.0,
        }
    };
    let mut tool = MidiTool::new(scene);
    let Out::Commit(acts) = drag(&mut tool, at, Point { x: at.x + 40.0, ..at }, Held::NONE) else {
        panic!("turned")
    };
    assert!(
        matches!(acts.as_slice(), [Act::Edit(Edit::View(MidiEditorAction::SetMidiDial { dial: Dial::TransposeSemitones, value: Some(by) }))] if *by > 0.0),
        "{acts:?}"
    );
    assert_eq!(
        tool.input(&tool::Geometry::default(), &press(at, Held::NONE, 2)),
        Out::Commit(vec![Act::Edit(Edit::View(MidiEditorAction::SetMidiDial {
            dial: Dial::TransposeSemitones,
            value: None
        }))])
    );
}

#[test]
fn the_bar_fits_a_phone_as_it_does_a_window() {
    use midi_editor::Panel;
    for panel in [None]
        .into_iter()
        .chain([Panel::Tools, Panel::Grids, Panel::Edits].into_iter().chain(Panel::EDITS).map(Some))
    {
        for width in [402.0, 700.0, 1280.0] {
            let view = midi_editor::MidiView {
                panel,
                ..midi_editor::MidiView::default()
            };
            let laid = bar::lay(&view, &Asks::Nothing, &Says::default(), width);
            for (n, one) in laid.buttons.iter().enumerate() {
                assert!(
                    one.x >= 0.0 && one.x + one.w <= width && one.y + BAR_H <= laid.height,
                    "{} fits in {width}: {panel:?}",
                    one.label
                );
                for other in &laid.buttons[..n] {
                    assert!(
                        other.y != one.y || other.x + other.w <= one.x || one.x + one.w <= other.x,
                        "{} and {} apart",
                        one.label,
                        other.label
                    );
                }
            }
        }
    }
}

/// A note dragged, checked against the tool contract's promises.
struct NoteRig(MidiTool);

impl tool_conformance::Rig for NoteRig {
    type Tool = MidiTool;
    fn tool(&mut self) -> &mut MidiTool {
        &mut self.0
    }
    fn geometry(&self) -> tool::Geometry {
        tool::Geometry::default()
    }
    fn start(&self) -> Vec<Input> {
        vec![
            press(on_c4(40.0), Held::NONE, 1),
            Input::Move {
                at: on_c4(120.0),
                held: Held::NONE,
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: on_c4(120.0),
            held: Held::NONE,
        }
    }
}

fn note_rig() -> NoteRig {
    NoteRig(MidiTool::new(scene(MidiBindings::default())))
}

tool_conformance::suite!(note_rig);

/// Three notes a beat apart, velocities 40, 60 and 80, all selected.
fn three_selected(multi_tool: bool) -> SceneRef {
    let scene = scene(MidiBindings::default());
    {
        let mut scene = scene.borrow_mut();
        let mut content = MidiItem::new();
        for (n, velocity) in [(1, 40), (2, 60), (3, 80)] {
            content
                .notes
                .insert(NoteId(n), Note::new(960 * (n as i64), 480, 60 + n as u8, velocity));
        }
        scene.selection.notes = content.notes.keys().copied().collect();
        scene.content = Rc::new(content);
        scene.multi_tool = multi_tool;
    }
    scene
}

/// The middle of `zone`, and the press on it.
fn on_zone(tool: &MidiTool, zone: &str) -> (Point, Input) {
    let mark = tool
        .marks(&tool::Geometry::default())
        .into_iter()
        .find(|mark| mark.name.ends_with(zone))
        .expect(zone);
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
    } = press(at, Held::NONE, 1)
    else {
        unreachable!()
    };
    let pressed = Input::Press {
        at,
        mark: Some(mark.name),
        anchors,
        held,
        button,
        clicks,
    };
    (at, pressed)
}

/// `zone` dragged by (`dx`, `dy`): each note's start, length and velocity
/// after the one edit it commits.
fn zone_dragged(zone: &str, dx: f64, dy: f64) -> Vec<(i64, i64, u8)> {
    let scene = three_selected(true);
    let mut tool = MidiTool::new(scene.clone());
    let geometry = tool::Geometry::default();
    let (from, pressed) = on_zone(&tool, zone);
    tool.input(&geometry, &pressed);
    let at = Point {
        x: from.x + dx,
        y: from.y + dy,
    };
    let Out::Preview { actions, .. } = tool.input(&geometry, &Input::Move { at, held: Held::NONE }) else {
        panic!("a preview")
    };
    let Out::Commit(acts) = tool.input(&geometry, &Input::Release { at, held: Held::NONE }) else {
        panic!("committed")
    };
    let [Act::Edit(Edit::Item(action))] = acts.as_slice() else {
        panic!("one edit: {acts:?}")
    };
    assert_eq!(actions, [Act::Shape(action.clone())], "what was shown is what's written");
    let after = scene.borrow().content.apply(action).expect("applies");
    after.notes.values().map(|note| (note.start, note.length, note.velocity)).collect()
}

#[test]
fn the_multi_tools_zones_shape_the_velocities_and_times_selected() {
    let up = -32.0;
    assert_eq!(
        zone_dragged("tilt-right", 0.0, up),
        [(960, 480, 40), (1920, 480, 92), (2880, 480, 127)]
    );
    assert_eq!(
        zone_dragged("scale-top", 0.0, up),
        [(960, 480, 40), (1920, 480, 70), (2880, 480, 100)]
    );
    assert_eq!(
        zone_dragged("stretch-right", 80.0, 0.0),
        [(960, 720, 40), (2400, 720, 60), (3840, 720, 80)],
        "the notes get longer with the space between them"
    );
    assert_eq!(zone_dragged("move", 40.0, 0.0), [(1440, 480, 40), (2400, 480, 60), (3360, 480, 80)]);
}

#[test]
fn off_the_multi_tool_is_not_there_and_a_stem_is_painted_as_before() {
    let mut off = MidiTool::new(three_selected(false));
    assert!(off.marks(&tool::Geometry::default()).is_empty());
    // The zones start at the first note's stem.
    let (middle, _) = on_zone(&MidiTool::new(three_selected(true)), "tilt-left");
    let first = three_selected(false).borrow().cam.x_of(960.0) + three_selected(false).borrow().body.velocity().0;
    let at = Point { x: first, ..middle };
    let pressed = off.input(&tool::Geometry::default(), &press(at, Held::NONE, 1));
    assert!(
        matches!(&pressed, Out::Preview { actions, .. } if matches!(actions.as_slice(), [Act::Drag(_)])),
        "{pressed:?}"
    );
    let on = MidiTool::new(three_selected(true));
    on.scene().borrow_mut().selection.notes = [NoteId(1)].into();
    assert!(on.marks(&tool::Geometry::default()).is_empty(), "one note has no shape");
}

/// A zone dragged, checked against the tool contract's promises.
struct ZoneRig(MidiTool);

impl tool_conformance::Rig for ZoneRig {
    type Tool = MidiTool;
    fn tool(&mut self) -> &mut MidiTool {
        &mut self.0
    }
    fn geometry(&self) -> tool::Geometry {
        tool::Geometry::default()
    }
    fn start(&self) -> Vec<Input> {
        let (at, pressed) = on_zone(&self.0, "scale-top");
        vec![
            pressed,
            Input::Move {
                at: Point { y: at.y - 10.0, ..at },
                held: Held::NONE,
            },
        ]
    }
    fn finish(&self) -> Input {
        let (at, _) = on_zone(&self.0, "scale-top");
        Input::Release {
            at: Point { y: at.y - 10.0, ..at },
            held: Held::NONE,
        }
    }
}

mod zones {
    use super::*;

    fn zone_rig() -> ZoneRig {
        ZoneRig(MidiTool::new(three_selected(true)))
    }

    tool_conformance::suite!(zone_rig);
}
