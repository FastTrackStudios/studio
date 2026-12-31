//! An item edited where it lies in the arrangement (#895): the same editor
//! in the item's box, its gestures the editor's, and the arrangement's own
//! left alone. Mounted headless on the `midi-inline` fixture.

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use item::ItemId;
use midi_editor::{MidiEditorAction, PitchRange};
use midi_item::{MidiItem, Note, NoteId};
use tempo_map::TempoMap;
use timebase::Timebase;
use view_fixtures::midi::ids;
use view_shell::View;
use view_test::{At, Modifiers, Mounted};

use crate::model::bar::{self, Button};
use crate::model::inline::{Inline, rows_of, turned};

/// The arrangement with the item edited in it.
fn inlined() -> Mounted {
    let mut view = Mounted::new(View::Arrangement, view_fixtures::midi::midi_inline());
    enter(&mut view);
    view.applied();
    view
}

fn enter(view: &mut Mounted) {
    view.with_bench(|bench| {
        let mut shown = bench.midi_view;
        let action = MidiEditorAction::EditMidiInline { item: Some(ids::ITEM) };
        let next = shown.peek().apply(&action).expect("an item");
        shown.set(next);
    });
}

fn open(view: &mut Mounted) -> Option<ItemId> {
    view.with_bench(|bench| bench.midi_view.peek().inlined())
}

fn rows(view: &mut Mounted) -> Option<PitchRange> {
    view.with_bench(|bench| bench.midi_view.peek().inline.and_then(|inline| inline.rows))
}

fn note(view: &Mounted, id: NoteId) -> (f32, f32, f32, f32) {
    view.find("data-note", &id.0.to_string())
        .unwrap_or_else(|| panic!("note {} is drawn", id.0))
}

fn middle((x, y, w, h): (f32, f32, f32, f32)) -> At {
    (x + w / 2.0, y + h / 2.0)
}

fn placed(view: &Mounted) -> (f64, f64) {
    let project = view.project();
    let item = project.items.get(ids::ITEM).expect("the item");
    (item.position, item.length)
}

fn content(view: &Mounted) -> MidiItem {
    MidiItem::of(view.project().items.get(ids::ITEM).expect("the item")).expect("a MIDI item")
}

#[test]
fn its_notes_lie_where_the_arrangement_has_them() {
    let view = inlined();
    let (left, _, wide, _) = view.anchor("item:1").expect("the item");
    let (first, _, w, _) = note(&view, ids::EB_ROOT);
    // A bar of its four: a quarter of the item.
    assert!((first - left).abs() <= 1.5, "bar 1 starts at {first}, the item at {left}");
    assert!((w - wide / 4.0).abs() <= 2.0, "a bar is {w} of {wide}");
}

#[test]
fn a_note_gesture_inside_an_inline_item_does_not_move_the_item() {
    let mut view = inlined();
    let was = placed(&view);
    let from = middle(note(&view, ids::FIRST_MELODY));
    let (_, y, _, h) = note(&view, ids::FIRST_MELODY);
    view.drag(from, (from.0, y - h * 1.5));
    assert_eq!(content(&view).notes[&ids::FIRST_MELODY].pitch, 81, "two keys up");
    assert_eq!(placed(&view), was, "the item stays");
    assert_eq!(view.applied().len(), 1, "one edit, the note's");
    assert_eq!(view.gesture(), None, "and none of the arrangement's");
}

#[test]
fn the_items_name_moves_the_item_and_no_note() {
    let mut view = inlined();
    let (was, notes) = (placed(&view), content(&view).notes);
    let (x, y, _, _) = view.anchor("item:1").expect("the item");
    view.drag((x + 120.0, y + 6.0), (x + 210.0, y + 6.0));
    assert_eq!(content(&view).notes, notes);
    let now = placed(&view);
    assert!(now.0 > was.0 && now.1 == was.1, "{was:?} to {now:?}");
    assert_eq!(open(&mut view), Some(ids::ITEM), "still open where it went");
}

#[test]
fn the_same_gesture_inline_and_in_the_editor_gives_the_same_action() {
    // From one note onto the start and the row of another; then one longer.
    let to = NoteId(102);
    let done = |mut view: Mounted| {
        let (from, onto) = (note(&view, ids::FIRST_MELODY), note(&view, to));
        let grip = middle(from);
        view.drag(grip, (grip.0 + onto.0 - from.0, middle(onto).1));
        let (x, y, w, h) = note(&view, ids::EB_ROOT);
        view.drag((x + w - 1.0, y + h / 2.0), (x + w - 1.0 - w / 4.0, y + h / 2.0));
        view.applied()
    };
    let whole = done(Mounted::new(View::MidiEditor, view_fixtures::midi::midi_inline()));
    assert_eq!(whole.len(), 2, "a move and a length");
    assert_eq!(done(inlined()), whole);
}

#[test]
fn shift_e_and_escape_open_and_leave_it() {
    let mut view = Mounted::new(View::Arrangement, view_fixtures::midi::midi_inline());
    let item = view.anchor("item:1").expect("the item");
    view.click(middle(item));
    view.hold(Modifiers::SHIFT).key("E").hold(Modifiers::empty());
    assert_eq!(open(&mut view), Some(ids::ITEM));
    // The keys are the notes' now; Escape lets go of what's selected first.
    view.click(middle(note(&view, ids::FIRST_MELODY)));
    view.key("ArrowUp");
    assert_eq!(content(&view).notes[&ids::FIRST_MELODY].pitch, 80);
    view.key("Escape");
    assert_eq!(open(&mut view), Some(ids::ITEM), "only the selection");
    view.key("Escape");
    assert_eq!(open(&mut view), None);
    assert!(view.find("data-midi-editor", "1").is_none());
}

#[test]
fn its_buttons_leave_it_and_open_the_whole_editor() {
    let mut view = inlined();
    view.click(view.middle("data-control", "leave").expect("×"));
    assert_eq!(open(&mut view), None);
    enter(&mut view);
    view.click(view.middle("data-control", "full").expect("Editor"));
    assert_eq!(open(&mut view), None);
    assert_eq!(*view.bench.midi_opened.borrow(), [ids::ITEM]);
}

#[test]
fn a_note_is_made_louder_where_theres_no_velocity_lane() {
    let mut view = inlined();
    let was = content(&view).notes[&ids::FIRST_MELODY];
    let from = middle(note(&view, ids::FIRST_MELODY));
    view.hold(Modifiers::ALT).drag(from, (from.0, from.1 - 20.0));
    let now = content(&view).notes[&ids::FIRST_MELODY];
    assert!(now.velocity > was.velocity, "{} to {}", was.velocity, now.velocity);
    assert_eq!(
        Note {
            velocity: was.velocity,
            ..now
        },
        was,
        "nothing else of it"
    );
}

#[test]
fn over_its_keys_the_wheel_turns_its_rows_and_elsewhere_the_arrangement() {
    let mut view = inlined();
    let shown = rows_of(&content(&view));
    let keys = view.middle("data-key", "60").expect("middle C");
    view.wheel(keys, 1.0);
    let lower = rows(&mut view).expect("chosen");
    assert!(lower.low < shown.low && lower.rows() == shown.rows(), "{shown:?} to {lower:?}");
    // Twice pressed, its notes fit again.
    view.click(keys).click(keys);
    assert_eq!(rows(&mut view), None);
    let over = middle(note(&view, ids::FIRST_MELODY));
    view.wheel(over, 1.0);
    assert_eq!(rows(&mut view), None, "over the notes it's the arrangement's");
}

// ── the arithmetic ──────────────────────────────────────────────────────

fn of(pitches: &[u8]) -> MidiItem {
    let notes = pitches.iter().map(|pitch| Note::new(0, 960, *pitch, 90));
    MidiItem {
        notes: (1..).map(NoteId).zip(notes).collect(),
        length: 3840,
        ..MidiItem::new()
    }
}

#[test]
fn it_shows_its_notes_and_room_for_the_next() {
    let range = |low, high| PitchRange { low, high };
    assert_eq!(rows_of(&of(&[48, 72])), range(46, 74));
    assert_eq!(rows_of(&of(&[60])).rows(), 12, "an octave at least");
    assert_eq!(rows_of(&of(&[])), range(60, 71));
    assert_eq!(rows_of(&of(&[0, 40])), range(0, 44), "none under the lowest");
}

#[test]
fn the_wheel_goes_up_and_down_and_shows_more_or_fewer() {
    let rows = PitchRange { low: 48, high: 71 };
    assert_eq!(turned(rows, 1.0, false), PitchRange { low: 45, high: 68 });
    assert_eq!(turned(rows, -1.0, false), PitchRange { low: 51, high: 74 });
    assert_eq!(turned(rows, 1.0, true).rows(), 30);
    assert_eq!(turned(rows, -1.0, true).rows(), 18);
    assert_eq!(turned(PitchRange { low: 0, high: 23 }, 1.0, false).low, 0, "no lower than there is");
}

#[test]
fn it_looks_where_the_arrangement_does() {
    // At 120, a quarter is half a second: at 100 px a second, 50 px.
    let tempo = TempoMap::constant(120.0, tempo_map::TimeSignature::new(4, 4));
    let item = of(&[60]).item(ItemId(1), track::TrackId(1), 2.0, 2.0);
    let at = |from: f64, width: f64| Inline::of((&item, &tempo, Timebase::Beats), (from, 0.01), (width, 200.0), 20.0);
    let whole = at(2.0, 220.0).expect("all of it");
    assert!((whole.zoom - 50.0).abs() < 1e-6 && whole.left.abs() < 1e-6, "{whole:?}");
    let scrolled = at(3.0, 120.0).expect("its second half");
    assert!(
        (scrolled.zoom - 50.0).abs() < 1e-6 && (scrolled.left - 1920.0).abs() < 1e-3,
        "{scrolled:?}"
    );
    assert_eq!(at(9.0, 120.0), None, "past its end");
    let camera = whole.camera(PitchRange { low: 60, high: 69 }, None, 200.0);
    assert_eq!((camera.row, camera.top), (20.0, 70.0), "ten rows in 200 px");
}

#[test]
fn its_buttons_take_half_of_it_at_most() {
    let buttons = |width: f64| bar::inline(ItemId(3), width, None).buttons;
    let wide = buttons(400.0);
    assert_eq!(wide.len(), 2);
    assert_eq!(wide[0].button, Button::Full(ItemId(3)));
    assert_eq!(wide[1].button, Button::Leave);
    assert!((wide[1].x + wide[1].w) <= 400.0);
    assert!(buttons(60.0).len() < 2, "the notes first");
}
