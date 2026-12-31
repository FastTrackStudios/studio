//! The editor's gestures done as a person does them: the editor mounted
//! headless on the `midi` fixture (`view-test`), the pointer pressed,
//! moved and let go over notes, rows, stems and points, keys, the wheel;
//! then what it sent and the project after.

use midi_item::{MidiItem, MidiItemAction, NoteId};
use view_fixtures::midi::ids;
use view_shell::View;
use view_test::{At, Modifiers, Mounted};

fn opened() -> Mounted {
    Mounted::new(View::MidiEditor, view_fixtures::midi::midi())
}

fn content(view: &Mounted) -> MidiItem {
    let project = view.project();
    MidiItem::of(project.items.get(ids::ITEM).expect("the item")).expect("a MIDI item")
}

fn note(view: &Mounted, id: u64) -> At {
    view.middle("data-note", &id.to_string())
        .unwrap_or_else(|| panic!("note {id} is drawn"))
}

/// The left edge of beat `beat` ("2.1": bar 2's first) on `pitch`'s row.
fn place(view: &Mounted, beat: &str, pitch: u8) -> At {
    let (x, _, _, _) = view
        .find("data-roll-beat", beat)
        .unwrap_or_else(|| panic!("beat {beat} on the ruler"));
    let (_, y) = view
        .middle("data-roll-row", &pitch.to_string())
        .unwrap_or_else(|| panic!("row {pitch} on screen"));
    (x + 1.0, y)
}

fn selected(view: &Mounted) -> Vec<String> {
    view.tree()
        .lines()
        .filter(|line| line.contains("data-note=") && line.contains("data-selected=true"))
        .map(|line| line.to_owned())
        .collect()
}

#[test]
fn the_fixture_draws_its_notes_named_in_its_key() {
    let view = opened();
    let tree = view.tree();
    assert!(tree.contains("data-note-name=G5"), "the melody's first note");
    assert!(tree.contains("data-note-name=Eb3"), "the first chord's root, in E♭ major");
    assert!(tree.contains("data-note-name=C#5"), "the note a person spelt C♯");
    assert!(tree.contains("data-key-name=Bb4"), "the keys are named in the key");
    assert!(tree.contains("data-cc-lane=CC 1"), "the controller lane the item has");
    assert!(tree.contains("data-roll-bar=4"), "four bars on the ruler");
}

#[test]
fn the_fixture_draws_as_its_snapshot() {
    let view = opened();
    headless_window::assert_snapshot("midi-editor", &view.tree());
}

#[test]
fn the_fixture_looks_as_its_picture() {
    let mut view = Mounted::sized(View::MidiEditor, view_fixtures::midi::midi(), (960, 540));
    headless_window::assert_pixels("midi-editor", view.pixels(), 0.01);
}

#[test]
fn alt_drag_on_empty_roll_draws_a_note() {
    let mut view = opened();
    let (from, to) = (place(&view, "1.3", 67), place(&view, "2.1", 67));
    view.hold(Modifiers::ALT).drag((from.0 + 2.0, from.1), to);
    let added: Vec<_> = content(&view)
        .notes
        .into_iter()
        .filter(|(_, n)| n.pitch == 67 && n.start == 1920)
        .collect();
    assert_eq!(added.len(), 1, "one G4 from beat 3");
    assert_eq!(added[0].1.length, 1920, "as long as the drag, on the grid");
}

#[test]
fn a_double_click_on_empty_roll_inserts_a_note_and_on_a_note_erases_it() {
    let mut view = opened();
    let before = content(&view).notes.len();
    let at = place(&view, "3.2", 70);
    view.click(at).click(at);
    assert_eq!(content(&view).notes.len(), before + 1, "inserted");
    let on = note(&view, 101);
    view.click(on).click(on);
    assert!(!content(&view).notes.contains_key(&ids::FIRST_MELODY), "erased");
}

#[test]
fn a_click_selects_a_note_and_ctrl_click_adds_another() {
    let mut view = opened();
    let (first, second) = (note(&view, 101), note(&view, 102));
    view.click(first);
    assert_eq!(selected(&view).len(), 1);
    assert!(view.tree().contains("1 selected"));
    view.hold(Modifiers::CONTROL).click(second);
    assert_eq!(selected(&view).len(), 2, "toggled in");
    // (The same spot twice would be a double-click: the first goes out instead.)
    view.click(first);
    assert_eq!(selected(&view).len(), 1, "and out again");
    assert!(view.tree().contains("data-note=102") && selected(&view)[0].contains("data-note=102"));
}

#[test]
fn a_marquee_selects_the_notes_inside_it() {
    let mut view = opened();
    // Bar 1's chord: E♭3, G3, B♭3, from just before bar 1 beat 2 to beat 3.
    let (from, to) = (place(&view, "1.2", 59), place(&view, "1.3", 50));
    view.drag(from, to);
    assert_eq!(selected(&view).len(), 3);
    assert!(view.applied().is_empty(), "selecting changes no document");
}

#[test]
fn a_dragged_note_moves_by_beats_and_semitones() {
    let mut view = opened();
    let (from, beat) = (
        note(&view, 101),
        view.find("data-roll-beat", "1.2").expect("beat 2").0 - view.find("data-roll-beat", "1.1").expect("beat 1").0,
    );
    let row = view.find("data-roll-row", "79").expect("G5's row").3;
    view.drag(from, (from.0 + beat, from.1 - 2.0 * row));
    let moved = content(&view).notes[&ids::FIRST_MELODY];
    assert_eq!((moved.start, moved.pitch), (960, 81), "a beat later, a tone higher");
}

#[test]
fn alt_drag_copies_the_note() {
    let mut view = opened();
    let before = content(&view).notes.len();
    let from = note(&view, 101);
    let row = view.find("data-roll-row", "79").expect("G5's row").3;
    view.hold(Modifiers::ALT).drag(from, (from.0, from.1 - 12.0 * row));
    let after = content(&view);
    assert_eq!(after.notes.len(), before + 1);
    assert_eq!(after.notes[&ids::FIRST_MELODY].pitch, 79, "the original stays");
    assert!(after.notes.values().any(|n| n.pitch == 91 && n.start == 0), "a copy an octave up");
}

#[test]
fn a_notes_end_dragged_resizes_it() {
    let mut view = opened();
    let (x, y, w, h) = view.find("data-note", "101").expect("G5");
    let to = view.find("data-roll-beat", "1.3").expect("beat 3").0;
    view.drag((x + w - 1.5, y + h / 2.0), (to, y + h / 2.0));
    assert_eq!(content(&view).notes[&ids::FIRST_MELODY].length, 1920);
}

#[test]
fn delete_removes_the_selected_note() {
    let mut view = opened();
    let at = note(&view, 101);
    view.click(at).key("Delete");
    assert!(!content(&view).notes.contains_key(&ids::FIRST_MELODY));
    assert_eq!(view.applied().len(), 1, "one edit");
}

#[test]
fn arrow_up_transposes_and_ctrl_d_duplicates() {
    let mut view = opened();
    let at = note(&view, 101);
    view.click(at).key("ArrowUp");
    assert_eq!(content(&view).notes[&ids::FIRST_MELODY].pitch, 80);
    let before = content(&view).notes.len();
    view.hold(Modifiers::CONTROL).key("d");
    assert_eq!(content(&view).notes.len(), before + 1);
}

#[test]
fn b_writes_the_c_sharp_as_d_flat_and_n_lets_the_rule_decide() {
    let mut view = opened();
    let at = note(&view, 112);
    view.click(at).key("b");
    assert_eq!(
        content(&view).notes[&ids::C_SHARP].spelling.map(|s| s.to_string()),
        Some("Db".into())
    );
    assert!(view.tree().contains("data-note-name=Db5"));
    view.key("#");
    assert_eq!(
        content(&view).notes[&ids::C_SHARP].spelling.map(|s| s.to_string()),
        Some("C#".into())
    );
    view.key("n");
    assert_eq!(content(&view).notes[&ids::C_SHARP].spelling, None);
    assert!(view.tree().contains("data-note-name=Db5"), "the key's rule writes it D♭");
}

#[test]
fn a_stem_dragged_up_makes_its_note_louder() {
    let mut view = opened();
    // The chord's stems are on G5's: the selected note's is the one taken.
    let at = note(&view, 101);
    view.click(at);
    let (x, y, w, _) = view.find("data-stem", "101").expect("G5's stem");
    let (_, lane_top, _, _) = view.find("data-velocity-lane", "true").expect("the lane");
    view.drag((x + w / 2.0, y + 1.0), (x + w / 2.0, lane_top + 1.0));
    assert!(
        content(&view).notes[&ids::FIRST_MELODY].velocity >= 120,
        "dragged to the top: {}",
        content(&view).notes[&ids::FIRST_MELODY].velocity
    );
}

#[test]
fn a_click_on_the_controller_lane_adds_a_point_and_a_point_drags() {
    let mut view = opened();
    let (lane_x, lane_y, _, lane_h) = view.find("data-cc-lane", "CC 1").expect("the lane");
    let beat = view.find("data-roll-beat", "1.3").expect("beat 3").0;
    view.click((beat, lane_y + lane_h / 2.0));
    let points = |view: &Mounted| {
        content(view)
            .events
            .values()
            .filter(|e| matches!(e.body, midi_item::Body::Channel { .. }))
            .count()
    };
    assert_eq!(points(&view), 5, "a fifth point");
    let first = view.middle("data-point-index", "1").expect("the first point");
    view.drag(first, (first.0, lane_y + 1.0));
    let held = content(&view).events[&midi_item::EventId(10)].clone();
    assert!(
        matches!(held.body, midi_item::Body::Channel { message: midi_item::Message::Controller { value, .. }, .. } if value >= 120),
        "dragged to the top: {held:?}"
    );
    let _ = lane_x;
}

#[test]
fn ctrl_wheel_zooms_across_and_the_notes_get_wider() {
    let mut view = opened();
    let before = view.find("data-note", "101").expect("G5").2;
    let at = note(&view, 101);
    view.hold(Modifiers::CONTROL).wheel(at, -1.0);
    let after = view.find("data-note", "101").expect("G5").2;
    assert!((after - before * 1.25).abs() < 0.5, "{before} → {after}");
    assert!(view.applied().is_empty(), "zoom is the editor's own");
}

#[test]
fn undo_after_a_move_puts_the_note_back() {
    let mut view = opened();
    let from = note(&view, 101);
    let beat = view.find("data-roll-beat", "1.2").expect("beat 2").0 - view.find("data-roll-beat", "1.1").expect("beat 1").0;
    view.drag(from, (from.0 + beat, from.1));
    view.run(timeline_view_model::Edit::Project(project::ProjectAction::History(
        project::HistoryAction::Undo,
    )))
    .expect("a step to undo");
    assert_eq!(content(&view).notes[&ids::FIRST_MELODY].start, 0);
}

#[test]
fn a_refused_edit_is_said_and_changes_nothing() {
    let mut view = opened();
    // The first chord's E♭3, seven octaves up: past the keyboard.
    let at = note(&view, ids::EB_ROOT.0);
    view.click(at);
    for _ in 0..7 {
        view.hold(Modifiers::SHIFT).key("ArrowUp");
    }
    // 51 up six octaves is 123; the seventh is refused by the contract's rule.
    assert_eq!(content(&view).notes[&ids::EB_ROOT].pitch, 123);
    assert_eq!(view.applied().len(), 6, "six taken");
    // A key is the keymap's, so its refusal is said where every key's is:
    // on the window's line.
    assert!(
        view.with_bench(|bench| dioxus::prelude::ReadableExt::peek(&bench.refused).clone())
            .is_some(),
        "and the window says why the seventh wasn't"
    );
}

#[test]
fn someone_elses_note_arriving_is_drawn() {
    let mut view = opened();
    let action = MidiItemAction::AddNotes {
        id: ids::ITEM,
        notes: vec![midi_item::NewNote {
            id: NoteId(900),
            note: midi_item::Note::new(0, 960, 96, 100),
        }],
    };
    let edits = action.to_item_actions(&view.project().items, &view.project().tempo).expect("taken");
    for edit in edits {
        view.run(timeline_view_model::Edit::Project(edit.into())).expect("taken");
    }
    // C7 is above the rows shown: scroll up to it.
    let at = note(&view, 101);
    for _ in 0..8 {
        view.hold(Modifiers::empty()).wheel(at, -1.0);
    }
    assert!(view.find("data-note", "900").is_some(), "the new note is drawn");
}

#[test]
fn a_drag_re_renders_the_panel_once() {
    let mut view = opened();
    let from = note(&view, 101);
    let rendered = view.rendered(|view| {
        view.drag(from, (from.0 + 40.0, from.1));
    });
    assert_eq!(
        rendered,
        [("view", 1)],
        "one edit, one draw of the panel; the drag's preview is the editor's own"
    );
}

/// Nothing about other people is drawn outside a page (#1137): no source
/// file of this crate paints a person's colour itself (`hsl(` from a hue);
/// every presence page is handed `person.color` and draws it. The tests
/// (`src/tests`, this one among them) are not the crate's drawing.
#[test]
fn no_presence_is_drawn_in_code() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut drawn_here = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the sources").flatten() {
            let path = entry.path();
            if path.is_dir() {
                if !path.ends_with("src/tests") {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source");
                if text
                    .lines()
                    .any(|line| line.contains("hsl(") && !line.trim_start().starts_with("//"))
                {
                    drawn_here.push(path.display().to_string());
                }
            }
        }
    }
    assert_eq!(drawn_here, Vec::<String>::new(), "a person's colour painted in code");
}

#[test]
fn shift_double_click_selects_every_note_on_its_pitch() {
    let mut view = opened();
    let g5 = note(&view, view_fixtures::midi::ids::FIRST_MELODY.0);
    let before = content(&view);
    view.hold(Modifiers::SHIFT).click(g5).click(g5);
    view.hold(Modifiers::empty());
    let picked = selected(&view);
    assert_eq!(picked.len(), 3, "the three G5s: {picked:?}");
    assert!(picked.iter().all(|line| line.contains("data-note-name=G5")));
    assert_eq!(content(&view), before, "selecting edits nothing");
}

#[test]
fn ctrl_i_inverts_the_selection() {
    let mut view = opened();
    let g5 = note(&view, view_fixtures::midi::ids::FIRST_MELODY.0);
    view.click(g5);
    view.key_down("i", Modifiers::CONTROL).key_up("i", Modifiers::CONTROL);
    let total = content(&view).notes.len();
    assert_eq!(selected(&view).len(), total - 1);
}

/// The multi-tool over the velocity lane: the zone second from the top
/// scales the velocities of the notes selected, one step in the song.
#[test]
fn a_multi_tool_zone_scales_the_selected_notes_velocities() {
    let mut view = Mounted::multi_tool(View::MidiEditor, view_fixtures::midi::midi(), (1280, 720));
    let chosen: Vec<NoteId> = (101..=106).map(NoteId).collect();
    view.with_bench(|bench| {
        use dioxus::prelude::WritableExt as _;
        let mut selection = bench.midi_selection;
        selection.set(midi_selection::MidiSelection {
            item: Some(ids::ITEM),
            notes: chosen.iter().copied().collect(),
            events: Default::default(),
            more: Default::default(),
        });
    });
    view.settle();
    let before = content(&view);
    let (_, y, _, height) = view.find("data-velocity-lane", "true").expect("the velocity lane");
    let (left, right) = (note(&view, 101).0, note(&view, 106).0);
    let from = ((left + right) / 2.0, y + height * 0.255);
    let to = (from.0, from.1 + height * 0.2);
    view.move_to(from, false).down(from).move_to(to, true);
    view.settle();
    assert_eq!(content(&view), before, "nothing written on the way");
    if let Some(dir) = std::env::var_os("PHONE_PICTURES") {
        let (width, height, rgba) = view.pixels();
        let to = std::path::Path::new(&dir).join("a69-1138-midi.png");
        headless_window::write_png(&to, &headless_window::Picture { width, height, rgba }).expect("written");
    }
    view.sent();
    view.up(to);
    view.settle();
    assert_eq!(view.sent().len(), 1, "one undo step");
    let after = content(&view);
    // Scaled about the lowest of them, which stays.
    let lowest = chosen.iter().map(|id| before.notes[id].velocity).min().expect("six");
    for (id, was) in &before.notes {
        let is = after.notes[id];
        assert_eq!((is.start, is.length, is.pitch), (was.start, was.length, was.pitch));
        if chosen.contains(id) && was.velocity > lowest {
            assert!(is.velocity < was.velocity, "{id:?}: {} from {}", is.velocity, was.velocity);
        } else {
            assert_eq!(is.velocity, was.velocity);
        }
    }
}
