use super::*;
use finale_import::score::model::NoteTypeValue as T;

/// A value splits into the note values that add to it: a dotted one only
/// on its own beat.
#[test]
fn a_length_is_written_as_note_values_that_add_up_to_it() {
    let q = TICKS_PER_QUARTER;
    let kinds = |ticks, at| values_of(ticks, at).into_iter().map(|(_, t, d)| (t, d)).collect::<Vec<_>>();
    assert_eq!(kinds(q, 0), [(T::Quarter, 0)]);
    assert_eq!(kinds(q * 3 / 2, 0), [(T::Quarter, 1)]);
    assert_eq!(
        kinds(q * 3 / 2, q / 2),
        [(T::Quarter, 0), (T::Eighth, 0)],
        "off the beat: tied, not dotted"
    );
    assert_eq!(kinds(q * 4, 0), [(T::Whole, 0)]);
    assert_eq!(kinds(q * 5, 0), [(T::Whole, 0), (T::Quarter, 0)]);
}
