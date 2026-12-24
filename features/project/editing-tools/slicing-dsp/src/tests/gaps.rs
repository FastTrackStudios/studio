//! Gaps filled where the edit left them: not over the recording's own
//! stops, and no stroke heard twice.

use item::{Item, ItemAction, ItemId};
use track::TrackId;

use super::{applied, ids, slice_on};
use crate::seams::{Mic, SAME, filled, gaps, gaps_filled};

/// A kick on track 1, heard throughout, and a tom on track 2.
fn on(track: u64, id: u64, places: &[(f64, f64, f64)]) -> Vec<Item> {
    let file = if track == 1 { "kick.wav" } else { "tom.wav" };
    places
        .iter()
        .zip(id..)
        .map(|(place, id)| slice_on(TrackId(track), id, file, *place))
        .collect()
}

/// How often `items` play the moment `content` seconds into the recording.
fn heard(items: &[Item], content: f64) -> usize {
    items
        .iter()
        .filter(|item| (item.position..item.end()).contains(&item.timeline_time(content)))
        .count()
}

fn after(edit: &[Item], actions: &[ItemAction]) -> Vec<Item> {
    let mut items = applied(edit, actions).all().to_vec();
    items.sort_by(|a, b| a.position.total_cmp(&b.position));
    items
}

#[test]
fn a_slice_drawn_on_never_sounds_the_next_stroke_recorded_twice() {
    // Struck at 1.9 and 2.005, cut at 2.0, the second moved 0.2 s later.
    let source = on(1, 1, &[(0.0, 10.0, 0.0)]);
    let edit = on(1, 10, &[(0.0, 2.0, 0.0), (2.2, 7.8, 2.0)]);
    let (hits, recorded) = ([1.9, 2.205], [1.9, 2.005]);
    let mic = Mic {
        edit: &edit,
        source: &source,
    };
    let (actions, closed) = gaps_filled(&[mic], &[], (&hits, &recorded), 0, &mut ids());
    // The same from what plays alone, as the audio editor asks for it.
    let shown = [edit.as_slice()];
    let alone = filled(&shown, &hits, &gaps(&shown, (0.0, 10.0)), 0, &mut ids());
    assert_eq!(actions, alone);
    let items = after(&edit, &actions);
    assert_eq!((heard(&items, 2.005), heard(&items, 1.9)), (1, 1), "{items:?}");
    assert_eq!((closed, gaps(&[&items], (0.0, 10.0))), (1, Vec::new()));
}

#[test]
fn past_a_comp_s_join_the_stroke_the_next_take_plays_is_not_heard_from_this_one_too() {
    // Take a to 2.0, take b from there, both struck at 2.005; b 0.2 s later.
    let slices = |id, late: f64| {
        vec![
            slice_on(TrackId(1), id, "a.wav", (0.0, 2.0, 0.0)),
            slice_on(TrackId(1), id + 1, "b.wav", (2.0 + late, 8.0, 2.0)),
        ]
    };
    let (source, edit) = (slices(1, 0.0), slices(10, 0.2));
    let mic = Mic {
        edit: &edit,
        source: &source,
    };
    let (actions, _) = gaps_filled(&[mic], &[], (&[1.9, 2.205], &[1.9, 2.005]), 0, &mut ids());
    let of_a: Vec<Item> = after(&edit, &actions)
        .into_iter()
        .filter(|item| crate::takes::source_of(item) == Some("a.wav"))
        .collect();
    assert_eq!(heard(&of_a, 2.005), 0, "{of_a:?}");
}

#[test]
fn with_no_ring_to_draw_the_gap_stays_rather_than_a_stroke_heard_twice() {
    let source = on(1, 1, &[(0.0, 10.0, 0.0)]);
    let edit = on(1, 10, &[(0.0, 2.0, 0.0), (2.2, 7.8, 2.0)]);
    let mic = Mic {
        edit: &edit,
        source: &source,
    };
    // Struck 5 ms before the cut, and again 5 ms after it.
    let nothing = gaps_filled(&[mic], &[], (&[1.995, 2.205], &[1.995, 2.005]), 0, &mut ids());
    assert_eq!(nothing, (Vec::new(), 0));
}

#[test]
fn a_deleted_stroke_is_not_brought_back() {
    let source = on(1, 1, &[(0.0, 10.0, 0.0)]);
    let edit = on(1, 10, &[(0.0, 2.0, 0.0), (3.0, 7.0, 3.0)]);
    let mic = Mic {
        edit: &edit,
        source: &source,
    };
    // The one struck at 2.5 was taken out.
    let (actions, closed) = gaps_filled(&[mic], &[], (&[1.9, 3.1], &[1.9, 2.5, 3.1]), 0, &mut ids());
    let items = after(&edit, &actions);
    assert_eq!((heard(&items, 2.5), closed), (0, 0), "{items:?}");
    assert!(items[0].end() > 2.4 && items[0].end() < 2.5, "played on up to it: {items:?}");
}

#[test]
fn a_slice_reaching_back_does_not_sound_the_stroke_before_it_again() {
    // Struck at 1.98 and 2.005, the second moved 50 ms later.
    let source = on(1, 1, &[(0.0, 10.0, 0.0)]);
    let edit = on(1, 10, &[(0.0, 2.0, 0.0), (2.05, 7.95, 2.0)]);
    let mic = Mic {
        edit: &edit,
        source: &source,
    };
    let (actions, _) = gaps_filled(&[mic], &[], (&[1.98, 2.055], &[1.98, 2.005]), 0, &mut ids());
    assert_eq!(heard(&after(&edit, &actions), 1.98), 1);
}

#[test]
fn a_stop_of_the_recording_stays_wherever_it_plays_now() {
    let source = on(1, 1, &[(0.0, 8.0, 0.0), (20.0, 8.0, 20.0)]);
    for late in [0.0, 0.01, 0.4] {
        let edit = on(1, 10, &[(0.0, 8.0, 0.0), (20.0 + late, 8.0, 20.0)]);
        let mic = Mic {
            edit: &edit,
            source: &source,
        };
        assert_eq!(mic.gaps(), Vec::new(), "{late} s later");
        assert_eq!(gaps_filled(&[mic], &[], (&[], &[]), 0, &mut ids()), (Vec::new(), 0));
    }
    // Sound lost before the stop is a gap, and not one to fill across it.
    let edit = on(1, 10, &[(0.0, 7.5, 0.0), (20.0, 8.0, 20.0)]);
    let mic = Mic {
        edit: &edit,
        source: &source,
    };
    assert_eq!(mic.gaps(), [(7.5, 20.0)]);
    assert_eq!(gaps_filled(&[mic], &[], (&[], &[]), 0, &mut ids()), (Vec::new(), 0));
}

#[test]
fn a_mic_stripped_of_its_bleed_stays_stripped_when_another_s_gap_is_filled() {
    let kick = (on(1, 1, &[(0.0, 10.0, 0.0)]), on(1, 10, &[(0.0, 7.0, 0.0), (7.05, 2.95, 7.05)]));
    let strokes = [(1.0, 0.5, 1.0), (5.0, 0.5, 5.0), (9.0, 0.5, 9.0)];
    let tom = (on(2, 2, &strokes), on(2, 20, &strokes));
    let mics: Vec<Mic> = [&kick, &tom].map(|(source, edit)| Mic { edit, source }).to_vec();
    let (actions, closed) = gaps_filled(&mics, &[], (&[6.5], &[6.5]), 0, &mut ids());
    assert_eq!(closed, 1);
    let named: Vec<ItemId> = actions.iter().filter_map(ItemAction::moves_or_reshapes).collect();
    assert!(!named.is_empty() && named.iter().all(|id| id.0 < 20 || id.0 > 1000), "{actions:?}");
    assert_eq!(gaps(&[&after(&kick.1, &actions)], (0.0, 10.0)), Vec::new());
}

#[test]
fn a_slice_reaches_back_no_further_than_its_recording_sounds() {
    // Both cut at 5.01 and 40 ms apart; the tom sounds from 5.0.
    let kick = (on(1, 1, &[(0.0, 10.0, 0.0)]), on(1, 10, &[(0.0, 5.01, 0.0), (5.05, 4.95, 5.01)]));
    let tom = (on(2, 2, &[(5.0, 1.0, 5.0)]), on(2, 20, &[(5.0, 0.01, 5.0), (5.05, 0.99, 5.01)]));
    let mics: Vec<Mic> = [&kick, &tom].map(|(source, edit)| Mic { edit, source }).to_vec();
    let (actions, _) = gaps_filled(&mics, &[], (&[], &[]), 0, &mut ids());
    let both = [kick.1.clone(), tom.1.clone()].concat();
    let bleed = after(&both, &actions)
        .into_iter()
        .filter(|item| item.track == TrackId(2) && item.offset < 5.0 - SAME)
        .count();
    assert_eq!(bleed, 0, "{actions:?}");
}
