//! The staff over the roll (#851): the same notes as the roll's, so the
//! same edit however it's made; steps in the written key; and what the
//! panel writes.

use std::{cell::RefCell, rc::Rc};

use item::ItemId;
use midi_editor::{Asks, MidiEditorAction, MidiView, Panel};
use midi_item::{Articulation, Body, Event, EventId, Mark, MidiItem, MidiItemAction, Note, NoteId};
use score_items::Inks;
use tool::{Held, Input, Out, Point, Tool};

use crate::model::bar::{self, Button, Says};
use crate::model::camera::Camera;
use crate::model::index::NoteIndex;
use crate::model::layout::{BAR_H, KEYS_W, Layout, RULER_H, VELOCITY_H};
use crate::model::measure::Measure;
use crate::model::pointer::{Act, Edit, MidiTool, Scene, SceneRef};
use crate::model::staff::{Agrees, Drawn, Engraver, Strip, height_of};

const ITEM: ItemId = ItemId(7);
const Q: i64 = 960;
const WIDTH: f64 = 1200.0;

const CAM: Camera = Camera {
    zoom: 80.0,
    row: 12.0,
    left: 0.0,
    top: 96.0,
    lines: 128.0,
    first: 0.0,
};

/// E4, F♯4, G4 and B4, a quarter each from the start, in the key of
/// `sharps`.
fn four(sharps: i8) -> MidiItem {
    let mut content = MidiItem::new();
    for (n, pitch) in [64, 66, 67, 71].into_iter().enumerate() {
        content.notes.insert(NoteId(n as u64 + 1), Note::new(n as i64 * Q, Q, pitch, 100));
    }
    let key = Body::Key { sharps, minor: false };
    content.events.insert(EventId(90), Event { at: 0, body: key });
    content
}

fn strip(content: &Rc<MidiItem>, track: &str) -> Strip {
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::new(4, 4));
    let item = content.item(ITEM, track::TrackId(1), 0.0, 8.0);
    let mut engraver = Engraver::default();
    engraver.instrument(content, track);
    let drawn = Drawn {
        content,
        preview: None,
        index: &NoteIndex::of(content),
    };
    let ink = theme::pages::paint_of(theme::Color::rgb(255, 255, 255));
    let inks = Inks { notes: ink, staff: ink };
    let (strip, pieces) = engraver
        .strip(&drawn, &Measure::of(&item, &tempo), (&CAM, WIDTH), inks)
        .expect("near enough to read");
    assert!(!pieces.is_empty());
    strip
}

/// `content` in an editor with its staff over the roll.
fn scene(content: MidiItem) -> SceneRef {
    let content = Rc::new(content);
    let strip = strip(&content, "Violin");
    let body = Layout {
        keys: KEYS_W,
        width: KEYS_W + WIDTH,
        height: 700.0,
        lanes: Vec::new(),
        bar: BAR_H,
        ruler: RULER_H,
        velocity: VELOCITY_H,
        bands: 0.0,
        staff: height_of(strip.staff.instrument),
    };
    Rc::new(RefCell::new(Scene {
        item: ITEM,
        content: content.clone(),
        real: content,
        body,
        cam: CAM,
        staff: Some(Rc::new(strip)),
        ..Scene::default()
    }))
}

/// The middle of note `id`'s head, in the editor's pixels, `up` lines and
/// spaces above it and `later` pixels after.
fn head(scene: &SceneRef, id: u64, (up, later): (i32, f64)) -> Point {
    let scene = scene.borrow();
    let strip = scene.staff.as_ref().expect("a staff");
    let head = strip.heads.iter().find(|head| head.note == NoteId(id)).expect("its head is drawn");
    let (left, top, right, bottom) = head.area;
    let (x0, y0, _, _) = scene.body.staff_area();
    Point {
        x: x0 + (left + right) / 2.0 + later,
        y: BAR_H + y0 + (top + bottom) / 2.0 - f64::from(up) * strip.geometry.spatium / 2.0,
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

/// The edit a drag from one point to the other commits first.
fn dragged(scene: &SceneRef, from: Point, to: Point, held: Held) -> Option<Edit> {
    let mut tool = MidiTool::new(scene.clone());
    let geometry = tool::Geometry::default();
    tool.input(&geometry, &press(from, held, 1));
    tool.input(&geometry, &Input::Move { at: to, held });
    first(tool.input(&geometry, &Input::Release { at: to, held }))
}

fn first(out: Out<Act>) -> Option<Edit> {
    match out {
        Out::Commit(acts) => acts.into_iter().find_map(|act| match act {
            Act::Edit(edit) => Some(edit),
            _ => None,
        }),
        _ => None,
    }
}

fn moved(ticks: i64, semitones: i32, note: u64) -> Option<Edit> {
    Some(Edit::Item(MidiItemAction::MoveNotes {
        id: ITEM,
        notes: vec![NoteId(note)].into(),
        ticks,
        semitones,
    }))
}

#[test]
fn every_note_has_a_head_where_it_plays() {
    let content = Rc::new(four(0));
    let strip = strip(&content, "Violin");
    let mut heads: Vec<_> = strip.heads.iter().map(|head| (head.note, head.area)).collect();
    heads.sort_by_key(|(note, _)| *note);
    assert_eq!(heads.iter().map(|(note, _)| note.0).collect::<Vec<_>>(), [1, 2, 3, 4]);
    for pair in heads.windows(2) {
        assert!(pair[1].1.0 > pair[0].1.2, "left to right: {heads:?}");
        assert!(pair[1].1.1 < pair[0].1.1, "each higher than the last: {heads:?}");
    }
    for (note, (left, top, right, bottom)) in heads {
        let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
        let real = content.notes[&note];
        assert_eq!(strip.head_at((x, y)), Some(note));
        assert_eq!(strip.ticks_at(x), real.start, "{note:?}");
        // By the line it's on, in the key: F♯ in C is written on F's.
        let natural = if real.pitch == 66 { 65 } else { real.pitch };
        assert_eq!(strip.pitch_at(y, real.start), Some(natural), "{note:?}");
    }
}

#[test]
fn a_head_dragged_is_the_move_the_roll_makes() {
    let scene = scene(four(0));
    let on = |up, later| (head(&scene, 1, (0, 0.0)), head(&scene, 1, (up, later)));
    let (from, to) = on(1, 0.0);
    assert_eq!(dragged(&scene, from, to, Held::NONE), moved(0, 1, 1), "E up a step is F");
    let (from, to) = on(0, 160.0);
    let staff = dragged(&scene, from, to, Held::NONE);
    assert_eq!(staff, moved(2 * Q, 0, 1), "two beats later");

    // The roll's own drag of the same note, two beats later.
    let row = |x: f64| Point {
        x: KEYS_W + x,
        y: BAR_H + scene.borrow().body.over_roll() + CAM.y_of(64) + 6.0,
    };
    assert_eq!(dragged(&scene, row(40.0), row(200.0), Held::NONE), staff);
}

#[test]
fn a_step_is_the_written_keys_and_an_accidental_stays_until_its_moved() {
    let in_g = scene(four(1));
    let up = |scene: &SceneRef, id, steps| dragged(scene, head(scene, id, (0, 0.0)), head(scene, id, (steps, 0.0)), Held::NONE);
    assert_eq!(up(&in_g, 1, 1), moved(0, 2, 1), "E up a step in G is F♯");
    assert_eq!(up(&in_g, 2, 1), moved(0, 1, 2), "F♯ up a step is G");
    let in_c = scene(four(0));
    let still = up(&in_c, 2, 0);
    assert!(!matches!(still, Some(Edit::Item(_))), "held still, F♯ stays: {still:?}");
    assert_eq!(up(&in_c, 2, -1), moved(0, -2, 2), "down a step from F♯ is E");
}

#[test]
fn a_double_click_writes_a_note_on_its_line_and_takes_one_off() {
    let scene = scene(four(0));
    let geometry = tool::Geometry::default();
    let mut tool = MidiTool::new(scene.clone());
    let off = first(tool.input(&geometry, &press(head(&scene, 2, (0, 0.0)), Held::NONE, 2)));
    assert!(matches!(&off, Some(Edit::Item(MidiItemAction::RemoveNotes { .. }))), "{off:?}");
    // Two lines above G4: D5, at its beat.
    let on = first(tool.input(&geometry, &press(head(&scene, 3, (4, 0.0)), Held::NONE, 2)));
    let Some(Edit::Item(MidiItemAction::AddNotes { notes, .. })) = &on else {
        panic!("{on:?}")
    };
    assert_eq!((notes[0].note.start, notes[0].note.pitch), (2 * Q, 74));
}

#[test]
fn a_drag_past_the_keyboard_stays_where_it_was() {
    let scene = scene(four(0));
    let from = head(&scene, 1, (0, 0.0));
    let far = Point {
        y: from.y - 4000.0,
        ..from
    };
    let edit = dragged(&scene, from, far, Held::NONE);
    assert!(!matches!(edit, Some(Edit::Item(_))), "{edit:?}");
}

#[test]
fn a_transposing_part_is_edited_as_it_is_written() {
    // A trumpet in B♭ in concert C is written in D: E4 is written F♯4, and a
    // step up from it is G4, which sounds F4.
    let content = Rc::new(four(0));
    let strip = strip(&content, "Trumpet");
    let head = strip.heads.iter().find(|head| head.note == NoteId(1)).expect("drawn");
    let (left, top, right, bottom) = head.area;
    let at = ((left + right) / 2.0, (top + bottom) / 2.0);
    let from = strip.pressed(at, Some((NoteId(1), content.notes[&NoteId(1)])));
    let up = strip
        .dragged(&from, (at.0, at.1 - strip.geometry.spatium / 2.0), &CAM)
        .expect("on the keyboard");
    assert_eq!((up.ticks, up.pitch), (0, 65));
}

#[test]
fn a_part_for_two_hands_has_two_staves_and_each_is_read() {
    let mut content = four(0);
    content.notes.insert(NoteId(9), Note::new(0, 4 * Q, 43, 90));
    let strip = strip(&Rc::new(content), "Piano");
    assert_eq!(strip.geometry.staves, 2);
    let head = strip.heads.iter().find(|head| head.note == NoteId(9)).expect("drawn");
    let y = (head.area.1 + head.area.3) / 2.0;
    assert_eq!(strip.pitch_at(y, 0), Some(43), "G2 on the lower staff's bottom line");
}

#[test]
fn the_marks_panel_writes_what_its_notes_agree_on() {
    let mut content = four(0);
    let staccato = Mark::Articulation(Articulation::Staccato);
    let mark = |notes: Vec<NoteId>| MidiItemAction::MarkNotes {
        id: ITEM,
        notes: notes.into(),
        mark: staccato,
        on: Some(true),
    };
    content = content.apply(&mark(vec![NoteId(1), NoteId(2)])).expect("marked");
    let both = Agrees::of(&content, &[NoteId(1), NoteId(2)], false);
    assert_eq!((both.voice, both.marks.as_slice()), (Some(1), &[staccato][..]));
    assert_eq!(both.length, Some(None), "written as played");
    let three = Agrees::of(&content, &[NoteId(1), NoteId(3)], false);
    assert!(three.marks.is_empty(), "one hasn't it");

    let view = MidiView {
        staff: true,
        panel: Some(Panel::Marks),
        ..MidiView::default()
    };
    let says = Says {
        written: Some(&both),
        selected: 2,
        ..Says::default()
    };
    let bar = bar::lay(&view, &Asks::Nothing, &says, 1280.0);
    let on = |button: Button| bar.buttons.iter().find(|placed| placed.button == button).map(|placed| placed.on);
    assert_eq!(on(Button::Mark(staccato)), Some(true));
    assert_eq!(on(Button::Voice(2)), Some(false));
    assert_eq!(on(Button::OnStaff(Some(2))), None, "one staff: no choice of two");

    let scene = scene(content);
    {
        let mut scene = scene.borrow_mut();
        scene.view = view;
        scene.body.bar = bar.height;
        scene.bar = bar.buttons.clone();
        scene.selection.notes = [NoteId(1), NoteId(2)].into();
    }
    let voice = bar
        .buttons
        .iter()
        .find(|placed| placed.button == Button::Voice(2))
        .expect("offered");
    let at = Point {
        x: voice.x + 2.0,
        y: voice.y + 2.0,
    };
    let mut tool = MidiTool::new(scene);
    assert_eq!(
        first(tool.input(&tool::Geometry::default(), &press(at, Held::NONE, 1))),
        Some(Edit::Item(MidiItemAction::SetNotesVoice {
            id: ITEM,
            notes: vec![NoteId(1), NoteId(2)].into(),
            voice: 2
        }))
    );
}

#[test]
fn putting_the_staff_away_puts_its_panel_away() {
    let on = MidiView::default().apply(&MidiEditorAction::SetMidiStaff { on: None }).expect("on");
    let open = on
        .apply(&MidiEditorAction::SetMidiPanel { panel: Some(Panel::Marks) })
        .expect("open");
    let off = open.apply(&MidiEditorAction::SetMidiStaff { on: Some(false) }).expect("off");
    assert_eq!((on.staff, off.staff, off.panel), (true, false, None));
}
