//! Notes moved to the grid: every answer is one the contract takes.

use vocal_tuning::{MAX_MOVE, TuningAction};

use super::*;

/// A take with notes from and to these seconds, on an item from the start.
fn sung(spans: &[(f64, f64)]) -> Item {
    let notes = (1..)
        .zip(spans)
        .map(|(id, (start, end))| Note {
            id: NoteId(id),
            start: *start,
            end: *end,
            ..notes()[0]
        })
        .collect();
    let mut held = item(7, 0.0, 10.0, 0.0);
    held.data = Tuning { notes, bypass: false }.write_into(&held.data);
    held
}

/// Lines every half second.
fn half(at: f64) -> f64 {
    (at * 2.0).round() / 2.0
}

fn to_grid(take: &Take, picked: &[u32], strength: f64) -> Vec<TuningAction> {
    let picked = picked.iter().copied().map(key).collect();
    gesture::quantised(std::slice::from_ref(take), &picked, half, strength)
}

/// Where the notes then play in the song, every action taken in turn.
fn after(take: &Take, actions: &[TuningAction]) -> Vec<(f64, f64)> {
    let mut take = take.clone();
    if !actions.is_empty() {
        let mut changed = applied(std::slice::from_ref(&take), actions).expect("the contract takes them all");
        take.tuning = Some(changed.remove(0).1);
    }
    let tuning = take.tuning.as_ref().unwrap();
    assert!(
        tuning.notes.windows(2).all(|pair| pair[0].plays().1 <= pair[1].plays().0 + 1e-6),
        "in order"
    );
    tuning.notes.iter().map(|note| take.span(note)).collect()
}

fn near(found: &[(f64, f64)], wanted: &[(f64, f64)]) {
    let close = |(a, b): (&(f64, f64), &(f64, f64))| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
    assert!(
        found.len() == wanted.len() && found.iter().zip(wanted).all(close),
        "{found:?} is not {wanted:?}"
    );
}

#[test]
fn only_the_picked_notes_go_and_as_far_as_the_strength() {
    let take = take(&sung(&[(1.1, 1.5), (2.4, 2.8), (3.6, 4.0)]));
    let whole = to_grid(&take, &[1, 2], 1.0);
    assert_eq!(whole.len(), 2);
    near(&after(&take, &whole), &[(1.0, 1.4), (2.5, 2.9), (3.6, 4.0)]);
    near(&after(&take, &to_grid(&take, &[1], 0.5)), &[(1.05, 1.45), (2.4, 2.8), (3.6, 4.0)]);
    assert!(to_grid(&take, &[1, 2, 3], 0.0).is_empty());
}

#[test]
fn with_none_picked_the_doubtful_stay() {
    let mut held = sung(&[(1.1, 1.5), (2.4, 2.8)]);
    let mut tuning = Tuning::from_data(&held.data).unwrap();
    tuning.notes[1].confidence = 0.2;
    held.data = tuning.write_into(&held.data);
    let scene = scene();
    let takes = vec![take(&held)];
    {
        let mut scene = scene.borrow_mut();
        scene.blobs = Rc::new(blobs(&takes, &Snap::NATURAL));
        scene.takes = Rc::new(takes);
    }
    let does = || {
        let to_grid = ToGrid {
            nearest: &half,
            strength: 1.0,
        };
        let scene = scene.borrow();
        match press(
            &scene,
            TuningKey::Quantise,
            0.0,
            vocal_tuning::Scale::CHROMATIC,
            Snap::NATURAL,
            to_grid,
        ) {
            Does::Act(Act::Tune(actions)) => after(&scene.takes[0], &actions),
            other => panic!("{other:?}"),
        }
    };
    near(&does(), &[(1.0, 1.4), (2.4, 2.8)]);
    scene.borrow_mut().picked = Picked::from([key(2)]);
    near(&does(), &[(1.1, 1.5), (2.5, 2.9)]);
}

#[test]
fn notes_sung_as_one_line_stay_joined() {
    // Each start goes to its line, later and earlier; the ends follow.
    let take = take(&sung(&[(0.9, 1.6), (1.6, 1.9), (1.9, 2.7)]));
    near(
        &after(&take, &to_grid(&take, &[1, 2, 3], 1.0)),
        &[(1.0, 1.5), (1.5, 2.0), (2.0, 2.8)],
    );
    // The next one isn't picked: its start stays, and so does the join.
    near(&after(&take, &to_grid(&take, &[1], 1.0)), &[(1.0, 1.6), (1.6, 1.9), (1.9, 2.7)]);
}

#[test]
fn a_crowded_pair_stays_in_order() {
    // Both nearest 1 s: the closer goes to it, the other along with it.
    let pair = take(&sung(&[(0.8, 0.9), (0.98, 1.3)]));
    near(&after(&pair, &to_grid(&pair, &[1, 2], 1.0)), &[(0.82, 0.92), (1.0, 1.32)]);
    // One in the way of the other, which stays rather than be crushed.
    near(&after(&pair, &to_grid(&pair, &[1], 1.0)), &[(0.8, 0.9), (0.98, 1.3)]);
}

#[test]
fn every_crowd_is_taken_and_no_note_crushed() {
    // Notes and gaps of every size, from a fixed walk.
    let mut state = 7u32;
    let mut next = move || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        f64::from((state >> 16) & 0xff) / 255.0
    };
    for round in 0..200 {
        let (mut at, mut spans) = (next(), Vec::new());
        for _ in 0..8 {
            let end = at + 0.03 + next() * 0.7;
            spans.push((at, end));
            at = end + if next() < 0.5 { 0.0 } else { next() * 0.3 };
        }
        let mut held = sung(&spans);
        held.reversed = round % 2 == 1;
        let take = take(&held);
        let picked: Vec<u32> = (1..=8).filter(|_| next() < 0.7).collect();
        for strength in [0.5, 1.0] {
            let actions = to_grid(&take, &picked, strength);
            applied(std::slice::from_ref(&take), &actions).expect("the contract takes them all");
            for action in &actions {
                let TuningAction::SetTunedTime { note, start, end, .. } = action else {
                    panic!("{action:?}")
                };
                let was = take.tuning.as_ref().unwrap().note(*note).unwrap();
                assert!(end - start >= was.seconds() / 2.0 - 1e-6, "{action:?}");
                assert!((start - was.start).abs() <= MAX_MOVE + 1e-6);
            }
        }
    }
}

#[test]
fn a_moved_a_stretched_and_a_reversed_item_go_to_the_songs_lines() {
    // From second 1 of the recording, twice as fast, at second 10.
    let mut fast = sung(&[(1.4, 2.4), (3.2, 4.0)]);
    (fast.position, fast.length, fast.offset, fast.rate) = (10.0, 4.0, 1.0, 2.0);
    let fast = take(&fast);
    near(&after(&fast, &[]), &[(10.2, 10.7), (11.1, 11.5)]);
    near(&after(&fast, &to_grid(&fast, &[1, 2], 1.0)), &[(10.0, 10.5), (11.0, 11.4)]);

    // Half as fast for its first four seconds.
    let mark = |position, source| item::StretchMarker {
        position,
        source,
        slope: 0.0,
    };
    let mut slow = sung(&[(0.8, 1.2)]);
    slow.stretch_markers = vec![mark(0.0, 0.0), mark(4.0, 2.0), mark(10.0, 8.0)];
    let slow = take(&slow);
    near(&after(&slow, &to_grid(&slow, &[1], 1.0)), &[(1.5, 2.3)]);

    // Backwards, the end sung is the start heard.
    let mut back = sung(&[(1.0, 1.9)]);
    back.reversed = true;
    let back = take(&back);
    near(&after(&back, &[]), &[(8.1, 9.0)]);
    near(&after(&back, &to_grid(&back, &[1], 1.0)), &[(8.0, 8.9)]);
}

/// The same take heard either side of another's phrase, comped within the
/// item: the notes of both pieces go, and the one between, not heard, stays.
#[test]
fn a_take_heard_in_two_pieces_goes_to_the_grid_in_both() {
    let held = sung(&[(1.1, 1.5), (2.4, 2.8), (4.6, 5.0)]);
    let (mut first, mut last) = (held.clone(), held.clone());
    first.length = 2.0;
    (last.position, last.offset, last.length) = (4.0, 4.0, 6.0);
    let picked = [1, 2, 3].map(key).into();
    let actions = gesture::quantised(&[take(&first), take(&last)], &picked, half, 1.0);
    near(&after(&take(&held), &actions), &[(1.0, 1.4), (2.4, 2.8), (4.5, 4.9)]);
}

#[test]
fn notes_of_a_take_heard_in_two_pieces_are_joined_once() {
    let held = sung(&[(1.1, 1.5), (1.5, 1.9), (4.6, 5.0)]);
    let (mut first, mut last) = (held.clone(), held);
    first.length = 2.0;
    (last.position, last.offset, last.length) = (4.0, 4.0, 6.0);
    let takes = vec![take(&first), take(&last)];
    let scene = Scene {
        blobs: Rc::new(blobs(&takes, &Snap::NATURAL)),
        takes: Rc::new(takes),
        picked: Picked::from([key(1), key(2)]),
        ..scene().borrow().clone()
    };
    let to_grid = ToGrid {
        nearest: &half,
        strength: 1.0,
    };
    let joined = press(&scene, TuningKey::Join, 0.0, vocal_tuning::Scale::CHROMATIC, Snap::NATURAL, to_grid);
    let Does::Act(Act::Tune(actions)) = joined else {
        panic!("{joined:?}")
    };
    let (_, tuning) = applied(&scene.takes, &actions).expect("the contract takes it").remove(0);
    assert_eq!((actions.len(), tuning.notes.len()), (1, 2));
}
