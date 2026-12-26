use tool::{Button, Held, Input, Out, Point, Tool as _};
use vocal_tuning::{MAX_MOVE, Scale, ScaleKind, TuningAction};

use super::*;
use crate::gesture::Part;

const SHIFT: Held = Held { shift: true, ..Held::NONE };
const CTRL: Held = Held { ctrl: true, ..Held::NONE };

fn press(hand: &mut Hand, (x, y): (f64, f64), held: Held, clicks: u8) -> Out<Act> {
    hand.input(
        &geometry(80.0, (1000.0, 480.0)),
        &Input::Press {
            at: Point { x, y },
            mark: None,
            anchors: Vec::new(),
            held,
            button: Button::Left,
            clicks,
        },
    )
}

fn to(hand: &mut Hand, (x, y): (f64, f64), held: Held) -> Out<Act> {
    hand.input(&geometry(80.0, (1000.0, 480.0)), &Input::Move { at: Point { x, y }, held })
}

fn let_go(hand: &mut Hand, (x, y): (f64, f64), held: Held) -> Out<Act> {
    hand.input(&geometry(80.0, (1000.0, 480.0)), &Input::Release { at: Point { x, y }, held })
}

/// Pressed, dragged and let go: what it asks, which its last preview showed.
fn drag(scene: &SceneRef, from: (f64, f64), by: (f64, f64), held: Held) -> Vec<TuningAction> {
    let mut hand = Hand::new(scene.clone());
    let end = (from.0 + by.0, from.1 + by.1);
    press(&mut hand, from, held, 1);
    let shown = to(&mut hand, end, held);
    let Out::Commit(acts) = let_go(&mut hand, end, held) else {
        panic!("nothing asked")
    };
    let [Act::Tune(actions)] = &acts[..] else { panic!("{acts:?}") };
    assert!(
        matches!(&shown, Out::Preview { actions, readout: Some(_) } if *actions == acts),
        "{shown:?}"
    );
    actions.clone()
}

/// The middle of a note as it's drawn.
fn middle(scene: &SceneRef, note: u32) -> (f64, f64) {
    let scene = scene.borrow();
    let blob = scene.blobs.iter().find(|blob| blob.key == key(note)).unwrap();
    let camera = scene.camera.unwrap();
    (camera.x_of((blob.from + blob.to) / 2.0), 80.0 + camera.y_of(blob.note.pitch()))
}

fn after(scene: &SceneRef, actions: &[TuningAction]) -> Vec<Note> {
    applied(&scene.borrow().takes, actions).unwrap().remove(0).1.notes
}

#[test]
fn a_note_dragged_up_lands_on_the_scale_and_anywhere_with_shift() {
    let scene = scene();
    scene.borrow_mut().snaps = Some(Scale::new(9, ScaleKind::Minor));
    // Two semitones up is 40 px: near B3, 59.
    let snapped = drag(&scene, middle(&scene, 1), (2.0, -38.0), Held::NONE);
    assert!((after(&scene, &snapped)[0].pitch() - 59.0).abs() < 1e-9);
    let free = drag(&scene, middle(&scene, 1), (2.0, -30.0), SHIFT);
    assert!((after(&scene, &free)[0].pitch() - 58.7).abs() < 1e-9);
}

/// Another take of the item plays before the note is let go: its notes have
/// the same numbers, and aren't the ones held.
#[test]
fn a_note_held_as_another_take_starts_playing_is_let_go_unmoved() {
    let other = |scene: &SceneRef| {
        let mut other = item(7, 0.0, 10.0, 0.0);
        other.data = Tuning {
            notes: notes(),
            bypass: false,
        }
        .write_into(&AudioItem::new("media/second.wav").to_data());
        scene.borrow_mut().takes = Rc::new(vec![take(&other)]);
    };
    let (up, held) = ((2.0, -38.0), Held::NONE);
    for moved_after in [false, true] {
        let scene = scene();
        let mut hand = Hand::new(scene.clone());
        let from = middle(&scene, 1);
        let end = (from.0 + up.0, from.1 + up.1);
        press(&mut hand, from, held, 1);
        to(&mut hand, end, held);
        other(&scene);
        if moved_after {
            assert!(matches!(to(&mut hand, end, held), Out::Cancel));
        }
        assert!(matches!(let_go(&mut hand, end, held), Out::Commit(acts) if acts.is_empty()));
    }
}

/// `item`, in place of the one in `scene`.
fn show(scene: &SceneRef, item: &Item) {
    let takes = vec![take(item)];
    let mut scene = scene.borrow_mut();
    scene.blobs = Rc::new(blobs(&takes, &Snap::NATURAL));
    scene.takes = Rc::new(takes);
}

/// The scene's own item, its notes as `with` leaves them.
fn change(scene: &SceneRef, with: impl FnOnce(&mut Tuning)) {
    let mut held = item(7, 0.0, 10.0, 0.0);
    let mut tuning = Tuning::from_data(&held.data).unwrap();
    with(&mut tuning);
    held.data = tuning.write_into(&held.data);
    show(scene, &held);
}

/// An undo, or somebody else's edit, before it's let go.
#[test]
fn a_note_changed_while_its_held_still_lands_on_the_scale() {
    for moved_after in [false, true] {
        let scene = scene();
        scene.borrow_mut().snaps = Some(Scale::new(9, ScaleKind::Minor));
        let mut hand = Hand::new(scene.clone());
        let from = middle(&scene, 1);
        let end = (from.0 + 2.0, from.1 - 38.0);
        press(&mut hand, from, Held::NONE, 1);
        to(&mut hand, end, Held::NONE);
        change(&scene, |tuning| tuning.notes[0].edit.shift = 0.35);
        if moved_after {
            to(&mut hand, end, Held::NONE);
        }
        let Out::Commit(acts) = let_go(&mut hand, end, Held::NONE) else {
            panic!("nothing asked")
        };
        let [Act::Tune(actions)] = &acts[..] else { panic!("{acts:?}") };
        assert!((after(&scene, actions)[0].pitch() - 59.0).abs() < 1e-9);
    }
}

/// Of the notes held together one is gone: the others go where they're
/// dragged.
#[test]
fn a_note_gone_from_those_held_leaves_the_others_moving() {
    let scene = scene();
    scene.borrow_mut().picked = Picked::from([key(1), key(2)]);
    let mut hand = Hand::new(scene.clone());
    let from = middle(&scene, 1);
    let end = (from.0 + 2.0, from.1 - 38.0);
    press(&mut hand, from, Held::NONE, 1);
    to(&mut hand, end, Held::NONE);
    change(&scene, |tuning| tuning.notes.retain(|note| note.id != NoteId(2)));
    let was = scene.borrow().takes[0].tuning.clone().expect("tuned").notes[0].pitch();
    let Out::Commit(acts) = let_go(&mut hand, end, Held::NONE) else {
        panic!("nothing asked")
    };
    let [Act::Tune(actions)] = &acts[..] else { panic!("{acts:?}") };
    assert!(after(&scene, actions)[0].pitch() > was + 0.5);
}

#[test]
fn a_note_gone_while_its_held_is_let_go_of() {
    for moved_after in [false, true] {
        let scene = scene();
        let mut hand = Hand::new(scene.clone());
        let from = middle(&scene, 1);
        let end = (from.0 + 2.0, from.1 - 38.0);
        press(&mut hand, from, Held::NONE, 1);
        to(&mut hand, end, Held::NONE);
        change(&scene, |tuning| tuning.notes.retain(|note| note.id != NoteId(1)));
        if moved_after {
            assert!(matches!(to(&mut hand, end, Held::NONE), Out::Cancel));
        }
        assert!(matches!(let_go(&mut hand, end, Held::NONE), Out::Commit(acts) if acts.is_empty()));
    }
}

#[test]
fn the_picked_notes_move_together_and_one_that_isnt_moves_alone() {
    let scene = scene();
    scene.borrow_mut().picked = Picked::from([key(1), key(3)]);
    let both = after(&scene, &drag(&scene, middle(&scene, 1), (0.0, -20.0), Held::NONE));
    assert_eq!(both.iter().map(|note| note.edit.shift.round()).collect::<Vec<_>>(), [1.0, 0.0, 1.0]);
    let alone = after(&scene, &drag(&scene, middle(&scene, 2), (0.0, 20.0), Held::NONE));
    assert_eq!(
        alone.iter().map(|note| note.edit.shift.round()).collect::<Vec<_>>(),
        [0.0, -1.0, 0.0]
    );
}

#[test]
fn an_edge_moves_with_the_note_joined_to_it() {
    let scene = scene();
    let (_, y) = middle(&scene, 1);
    let actions = drag(&scene, (198.0, y), (20.0, 0.0), Held::NONE);
    let notes = after(&scene, &actions);
    assert!((notes[0].plays().1 - 2.2).abs() < 1e-9 && (notes[1].plays().0 - 2.2).abs() < 1e-9);
    assert_eq!((notes[0].plays().0, notes[1].plays().1), (1.0, 3.0));
}

/// The E4, sung from 4 to 5 s, plays from 5 to 6 of a ten second item turned
/// round.
#[test]
fn an_edge_of_a_note_played_backwards_goes_where_its_dragged() {
    let mut back = item(7, 0.0, 10.0, 0.0);
    back.reversed = true;
    let scene = scene();
    show(&scene, &back);
    let (_, y) = middle(&scene, 3);
    let plays = |actions: &[TuningAction], wanted: (f64, f64)| {
        let note = after(&scene, actions)[2];
        let (from, to) = scene.borrow().takes[0].span(&note);
        assert!((from - wanted.0).abs() < 1e-6 && (to - wanted.1).abs() < 1e-6, "{from} to {to}");
    };
    plays(&drag(&scene, (502.0, y), (20.0, 0.0), Held::NONE), (5.2, 6.0));
    plays(&drag(&scene, (598.0, y), (30.0, 0.0), Held::NONE), (5.0, 6.3));

    let mut hand = Hand::new(scene.clone());
    press(&mut hand, (502.0, y), Held::NONE, 1);
    let Out::Preview { readout, .. } = to(&mut hand, (522.0, y), Held::NONE) else {
        panic!("nothing drawn")
    };
    assert_eq!(readout.as_deref(), Some("+200 ms"), "as it's heard");

    // Its left edge there already, double-clicked.
    let mut tuning = Tuning::from_data(&back.data).unwrap();
    tuning.notes[2].edit.end = -0.2;
    back.data = tuning.write_into(&back.data);
    show(&scene, &back);
    let Out::Commit(acts) = press(&mut Hand::new(scene.clone()), (522.0, y), Held::NONE, 2) else {
        panic!("nothing asked")
    };
    let [Act::Pick(_), Act::Tune(actions)] = &acts[..] else {
        panic!("{acts:?}")
    };
    plays(actions, (5.0, 6.0));
}

/// The A3, sung from 1 to 2 s, on an item that turns round what was recorded
/// from 1.5 s on: its first half isn't heard.
#[test]
fn a_note_partly_trimmed_off_goes_as_far_as_its_dragged() {
    let mut back = item(7, 0.0, 8.5, 1.5);
    back.reversed = true;
    let scene = scene();
    show(&scene, &back);
    // A tenth of a second later in the song is as much earlier as sung.
    let moved = after(&scene, &drag(&scene, middle(&scene, 1), (10.0, 0.0), Held::NONE));
    let (from, to) = moved[0].plays();
    assert!((from - 0.9).abs() < 1e-6 && (to - 1.9).abs() < 1e-6, "{from} to {to}");
}

#[test]
fn a_note_moves_in_time_as_far_as_theres_room() {
    let scene = scene();
    // The E4 is a second after the B3, and a note moves 0.75 s at most.
    let early = after(&scene, &drag(&scene, middle(&scene, 3), (-300.0, 2.0), Held::NONE));
    assert!((early[2].plays().0 - (4.0 - MAX_MOVE)).abs() < 1e-6 && (early[2].plays().1 - (5.0 - MAX_MOVE)).abs() < 1e-6);
    // The B3 takes the A3's end with it, and leaves it something.
    let tuning = Tuning {
        notes: notes(),
        bypass: false,
    };
    for by in [-5.0, -0.3, 0.3, 5.0] {
        for part in [Part::Body, Part::Start, Part::End] {
            for note in 1..=3 {
                let actions = gesture::timed(ItemId(7), &tuning, &[NoteId(note)], part, by);
                let moved = actions.iter().try_fold(tuning.clone(), |tuning, action| action.apply(&tuning));
                assert!(moved.is_ok(), "note {note}, {part:?} by {by}: {moved:?}");
            }
        }
    }
}

#[test]
fn a_tool_turns_its_own_value_and_a_double_click_puts_it_back() {
    let scene = scene();
    for (tool, value) in [
        (TuningTool::Vibrato, (|note| note.edit.vibrato) as fn(&Note) -> f64),
        (TuningTool::Drift, |note| note.edit.drift),
        (TuningTool::Formant, |note| note.edit.formant),
        (TuningTool::Transition, |note| note.edit.transition_ms),
        (TuningTool::Gain, |note| note.edit.gain),
    ] {
        scene.borrow_mut().tool = tool;
        let down = after(&scene, &drag(&scene, middle(&scene, 1), (0.0, 60.0), Held::NONE));
        let was = value(&notes()[0]);
        assert!(value(&down[0]) < was, "{tool:?}");
        assert_eq!(value(&down[1]), was);
        let far = after(&scene, &drag(&scene, middle(&scene, 1), (0.0, 9_000.0), Held::NONE));
        assert!(value(&far[0]) <= value(&down[0]), "{tool:?} stops at its end");
        let mut hand = Hand::new(scene.clone());
        let Out::Commit(acts) = press(&mut hand, middle(&scene, 1), Held::NONE, 2) else {
            panic!()
        };
        let [Act::Pick(_), Act::Tune(back)] = &acts[..] else {
            panic!("{acts:?}")
        };
        assert_eq!(value(&after(&scene, back)[0]), was);
    }
}

#[test]
fn a_press_with_split_cuts_there() {
    let scene = scene();
    scene.borrow_mut().tool = TuningTool::Split;
    let (_, y) = middle(&scene, 1);
    let Out::Commit(acts) = press(&mut Hand::new(scene.clone()), (140.0, y), Held::NONE, 1) else {
        panic!()
    };
    let [Act::Tune(actions)] = &acts[..] else { panic!("{acts:?}") };
    let cut = after(&scene, actions);
    assert_eq!((cut.len(), cut[0].end, cut[1].start), (4, 1.4, 1.4));
}

#[test]
fn a_sweep_picks_what_it_touches_and_ctrl_adds_or_takes_out() {
    let scene = scene();
    let mut hand = Hand::new(scene.clone());
    press(&mut hand, (50.0, 90.0), Held::NONE, 1);
    let Out::Commit(acts) = let_go(&mut hand, (250.0, 460.0), Held::NONE) else {
        panic!()
    };
    assert_eq!(acts, [Act::Pick(Picked::from([key(1), key(2)]))]);
    scene.borrow_mut().picked = Picked::from([key(1), key(2)]);
    let Out::Preview { actions, .. } = press(&mut hand, middle(&scene, 2), CTRL, 1) else {
        panic!()
    };
    assert_eq!(actions, [Act::Pick(Picked::from([key(1)]))]);
}

#[test]
fn every_key_has_one_name_and_does_what_it_says() {
    assert!(TuningKey::ALL.iter().all(|key| TuningKey::named(key.name()) == Some(*key)));
    let scene = scene();
    let scale = Scale::new(9, ScaleKind::Minor);
    let does = |key| {
        let to_grid = ToGrid {
            nearest: &|at: f64| at.round() + 0.1,
            strength: 1.0,
        };
        keys::press(&scene.borrow(), key, 1.5, scale, Snap::natural(scale), to_grid)
    };
    let Does::Show(picked, _) = does(TuningKey::NextNote) else {
        panic!()
    };
    assert_eq!(picked, Picked::from([key(1)]), "from the playhead");
    scene.borrow_mut().picked = picked;
    let tuned = |key| match does(key) {
        Does::Act(Act::Tune(actions)) => after(&scene, &actions),
        other => panic!("{other:?}"),
    };
    assert_eq!(tuned(TuningKey::Up)[0].pitch(), 59.0);
    assert_eq!(tuned(TuningKey::Down)[0].pitch(), 57.0);
    assert!((tuned(TuningKey::UpFine)[0].pitch() - 57.25).abs() < 1e-9);
    assert_eq!(tuned(TuningKey::Split).len(), 4);
    assert!((tuned(TuningKey::Quantise)[0].plays().0 - 1.1).abs() < 1e-6);
    assert_eq!(does(TuningKey::Join), Does::Nothing, "one note alone");
    assert_eq!(does(TuningKey::Audition), Does::Audition(1.0, 2.0));
    let Does::Show(picked, _) = does(TuningKey::PreviousNote) else {
        panic!()
    };
    assert_eq!(picked, Picked::from([key(3)]), "round the start");
    scene.borrow_mut().picked = Picked::from([key(1), key(2)]);
    assert_eq!(tuned(TuningKey::Join).len(), 2);
    assert!(
        matches!(does(TuningKey::Compare), Does::Act(Act::Tune(actions)) if matches!(actions[..], [TuningAction::BypassTuning { bypass: true, .. }]))
    );
}

#[test]
fn a_value_is_typed_as_its_said_and_nonsense_is_refused() {
    let scene = scene();
    let picked = Picked::from([key(1)]);
    let typed = |tool, text: &str| gesture::typed(&scene.borrow().takes, &picked, tool, text).map(|actions| after(&scene, &actions)[0]);
    for (text, pitch) in [
        ("A3", 57.0),
        ("a3 +12", 57.12),
        ("Bb3", 58.0),
        ("a#3 -20", 57.8),
        ("57.5", 57.5),
        ("-20 ct", 57.0),
    ] {
        assert!((typed(TuningTool::Main, text).unwrap().pitch() - pitch).abs() < 1e-9, "{text}");
        assert!(
            text.ends_with("ct") || typed(TuningTool::Main, &gesture::said(pitch)).is_some(),
            "what's said can be typed"
        );
    }
    assert_eq!(typed(TuningTool::Vibrato, "50 %").unwrap().edit.vibrato, 0.5);
    assert_eq!(typed(TuningTool::Drift, "0").unwrap().edit.drift, 0.0);
    assert_eq!(typed(TuningTool::Formant, "-1.5 st").unwrap().edit.formant, -1.5);
    assert_eq!(typed(TuningTool::Transition, "72 ms").unwrap().edit.transition_ms, 72.0);
    assert_eq!(typed(TuningTool::Gain, "-3 dB").unwrap().edit.gain, -3.0);
    for (tool, text) in [
        (TuningTool::Main, "H3"),
        (TuningTool::Main, ""),
        (TuningTool::Vibrato, "900"),
        (TuningTool::Gain, "loud"),
    ] {
        assert_eq!(typed(tool, text), None, "{text}");
    }
}
