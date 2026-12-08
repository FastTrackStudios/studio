//! The editor in a look: a pack draws it, and a press takes hold of what
//! the pack drew, with no code change (`tests/packs/absurd`); a pack that
//! draws none of it is drawn by FTS's pages, never by code
//! (`tests/packs/bare`).

use std::{path::Path, sync::Arc};

use midi_item::{MidiItem, NoteId};
use theme::Look;
use view_fixtures::midi::ids;
use view_shell::View;
use view_test::Mounted;

/// F5, bar 2: two quarters long.
const F5: NoteId = NoteId(105);

fn pack(name: &str) -> Arc<Look> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/packs").join(name);
    Arc::new(Look::open(&folder, None, Some(&Look::fts())).unwrap_or_else(|why| panic!("the {name} pack reads: {why:?}")))
}

fn opened() -> Mounted {
    Mounted::sized(View::MidiEditor, view_fixtures::midi::midi(), (960, 540))
}

fn note_box(view: &Mounted, id: NoteId) -> (f32, f32, f32, f32) {
    view.find("data-note", &id.0.to_string())
        .unwrap_or_else(|| panic!("note {} is drawn", id.0))
}

fn rgb(view: &mut Mounted, (x, y): (f32, f32)) -> (u8, u8, u8) {
    let (width, _, pixels) = view.pixels();
    let i = ((y as u32 * width + x as u32) * 4) as usize;
    (pixels[i], pixels[i + 1], pixels[i + 2])
}

fn magenta((r, g, b): (u8, u8, u8)) -> bool {
    r > 230 && g < 40 && b > 230
}

/// Press at `across` (0 to 1) of F5 and drag a quarter note left.
fn drag_a_beat_left_from(view: &mut Mounted, across: f32) -> midi_item::Note {
    let (x, y, w, h) = note_box(view, F5);
    let beat = {
        let (one, ..) = view.find("data-roll-beat", "2.1").expect("bar 2's first beat");
        let (two, ..) = view.find("data-roll-beat", "2.2").expect("bar 2's second beat");
        two - one
    };
    let from = (x + w * across, y + h / 2.0);
    view.drag(from, (from.0 - beat, from.1));
    let project = view.project();
    let content = MidiItem::of(project.items.get(ids::ITEM).expect("the item")).expect("a MIDI item");
    content.notes.get(&F5).expect("F5 is still there").clone()
}

#[test]
fn a_pack_redraws_notes_and_where_they_are_taken_hold_of() {
    // FTS: a note is its pitch's colour; 30% in is its body, so the drag
    // moves it.
    let mut view = opened();
    let (x, y, w, h) = note_box(&view, F5);
    let middle = (x + w * 0.25, y + h / 2.0);
    assert!(!magenta(rgb(&mut view, middle)), "FTS draws no magenta note");
    let start = view
        .find("data-anchor-id", &format!("note:{}@start", F5.0))
        .expect("FTS's start of the note");
    assert!(
        (start.2 - 5.0).abs() < 0.01,
        "FTS takes hold of a start in its first 5 px: {start:?}"
    );
    let moved = drag_a_beat_left_from(&mut view, 0.3);
    assert!(
        moved.start < 4 * 960 && moved.length == 2 * 960,
        "FTS: moved earlier, as long as it was: {moved:?}"
    );

    // The absurd pack: the same code draws a magenta disc, and takes hold
    // of the note's start anywhere in its left 40%.
    let mut view = opened();
    view.set_look(pack("absurd"));
    let (x, y, w, h) = note_box(&view, F5);
    assert!(
        magenta(rgb(&mut view, (x + w * 0.25, y + h / 2.0))),
        "the note is the pack's magenta disc"
    );
    let start = view
        .find("data-anchor-id", &format!("note:{}@start", F5.0))
        .expect("the pack's start of the note");
    assert!((start.2 - w * 0.4).abs() < 1.0, "the start is the pack's 40%: {start:?} of {w}");
    let resized = drag_a_beat_left_from(&mut view, 0.3);
    assert!(
        resized.start < 4 * 960 && resized.end() == 6 * 960,
        "the pack's start: the note begins earlier and ends where it did: {resized:?}"
    );

    // Back to FTS: drawn as before.
    view.set_look(Look::fts());
    let (x, y, w, h) = note_box(&view, F5);
    assert!(!magenta(rgb(&mut view, (x + w * 0.25, y + h / 2.0))));
}

#[test]
fn a_pack_that_draws_none_of_it_is_drawn_by_fts_pages() {
    let mut view = opened();
    let fts = view.pixels();
    view.set_look(pack("bare"));
    assert_eq!(view.pixels().2, fts.2, "every part falls back to FTS's page");
}

#[test]
fn no_midi_item_is_a_page_too() {
    let mut view = Mounted::sized(View::MidiEditor, view_fixtures::one_track(), (640, 360));
    assert!(view.tree().contains("data-midi-editor=none"), "{}", view.tree());
    let (width, height, pixels) = view.pixels();
    assert!(
        pixels.chunks(4).any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0),
        "the editor.empty page is drawn: {width}x{height}"
    );
}
