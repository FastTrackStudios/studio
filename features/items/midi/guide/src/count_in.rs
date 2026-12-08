//! Which beats a count-in counts, and on what number: old Studio's
//! `CountInPattern` and `CountInCalculator`, ported as they were
//! (`engine-domain/src/guide/engine/count_in/pattern.rs`, `calculator.rs`
//! at `6985ad98f`; themselves from the legacy fts-guide plug-in).

/// How many measures a count-in from `count_start` to `target` runs, in
/// quarter notes, measures `measure` long: rounded to the nearest measure,
/// 1 to 8 (`calculator.rs:14`).
pub fn measures(count_start: f64, target: f64, measure: f64) -> i32 {
    (((target - count_start) / measure).round() as i32).clamp(1, 8)
}

/// In 9/8 and other odd meters, the beats counted in groups ending in a
/// group of four (`pattern.rs:15`): which number `beat` (1-based) says, or
/// `None` when the meter isn't split or the beat's group isn't counted.
/// Split only for an odd numerator over 16, or a numerator over 6.
fn odd_time(beat: i32, num: i32, den: i32, full_count: bool) -> Option<i32> {
    if !((num % 2 == 1 && den == 16) || num > 6) {
        return None;
    }
    let last_group = num - 3;
    if beat >= last_group && beat <= num {
        return Some(beat - last_group + 1);
    }
    if !full_count {
        return None;
    }
    let mut start = 1;
    while start < last_group {
        let size = (last_group - start).min(8);
        let end = start + size - 1;
        if beat >= start && beat <= end {
            return Some(beat - start + 1);
        }
        start = end + 1;
    }
    None
}

/// The number said on `beat` (1-based) of measure `measure` (0-based) of a
/// count-in `total` measures long, if one is (`pattern.rs:107`):
///
/// - one measure: every beat (odd meters in their groups);
/// - two: the first on beats 1 and 3 ("1 _ 2 _"), the second every beat;
/// - more: each measure but the last two on its 1 ("1", "2"…), the one
///   before last on 1 and 3, the last every beat;
/// - over 16: no count in a one-measure count-in, else a number a measure,
///   counting down (with `offset_by_one`, ending on 1 a measure early).
pub fn should_count(
    measure: i32,
    beat: i32,
    total: i32,
    num: i32,
    den: i32,
    offset_by_one: bool,
    full_count_odd_time: bool,
) -> Option<i32> {
    let full = |beat: i32| odd_time(beat, num, den, full_count_odd_time).or_else(|| (1..=num).contains(&beat).then_some(beat));
    if den == 16 {
        if total <= 1 || beat != 1 {
            return None;
        }
        let number = if offset_by_one { total - measure - 1 } else { total - measure };
        return (1..=8).contains(&number).then_some(number);
    }
    if total <= 1 {
        return full(beat);
    }
    let nth = measure + 1;
    let half = |beat: i32| match beat {
        1 => Some(1),
        3 => Some(2),
        _ => None,
    };
    if total == 2 {
        return if nth == 1 { half(beat) } else { full(beat) };
    }
    if nth <= total - 2 {
        (beat == 1).then_some(nth)
    } else if nth == total - 1 {
        half(beat)
    } else {
        full(beat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(total: i32, num: i32, den: i32) -> Vec<Vec<Option<i32>>> {
        (0..total)
            .map(|m| (1..=num).map(|b| should_count(m, b, total, num, den, true, true)).collect())
            .collect()
    }

    #[test]
    fn one_measure_counts_every_beat() {
        assert_eq!(counted(1, 4, 4), [vec![Some(1), Some(2), Some(3), Some(4)]]);
        assert_eq!(
            counted(1, 6, 8),
            [vec![Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]],
            "6/8 isn't split"
        );
    }

    #[test]
    fn two_measures_are_half_then_full() {
        assert_eq!(
            counted(2, 4, 4),
            [vec![Some(1), None, Some(2), None], vec![Some(1), Some(2), Some(3), Some(4)]]
        );
    }

    #[test]
    fn four_measures_ramp() {
        let c = counted(4, 4, 4);
        assert_eq!(c[0], [Some(1), None, None, None]);
        assert_eq!(c[1], [Some(2), None, None, None]);
        assert_eq!(c[2], [Some(1), None, Some(2), None]);
        assert_eq!(c[3], [Some(1), Some(2), Some(3), Some(4)]);
    }

    #[test]
    fn nine_eight_counts_in_a_group_of_five_then_four() {
        assert_eq!(
            counted(1, 9, 8)[0],
            [Some(1), Some(2), Some(3), Some(4), Some(5), Some(1), Some(2), Some(3), Some(4)]
        );
    }

    #[test]
    fn sixteenths_count_a_number_a_measure_down() {
        assert_eq!(counted(1, 7, 16), [vec![None; 7]]);
        assert_eq!(counted(3, 7, 16).iter().map(|m| m[0]).collect::<Vec<_>>(), [Some(2), Some(1), None]);
    }

    #[test]
    fn measures_round_and_clamp() {
        assert_eq!(
            (measures(0.0, 7.0, 4.0), measures(0.0, 1.0, 4.0), measures(0.0, 100.0, 4.0)),
            (2, 1, 8)
        );
    }
}
