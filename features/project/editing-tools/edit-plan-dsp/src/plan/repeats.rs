//! A recurring part can resolve a stroke halfway between two lines.
use super::Beats;

type Candidate = (f64, f64, bool);

/// Per drum, compare bars after removing the local lean. Only vote
/// where the rest of the rhythm agrees, and only from clear attacks.
pub(super) fn prefer(beats: &Beats<'_>, times: &[f64], choices: &mut [Vec<Candidate>], independent: impl Fn(usize, f64) -> bool) {
    let mut bars = vec![Vec::new(); beats.bars.len()];
    for (index, &time) in times.iter().enumerate() {
        let (bar, within) = beats.in_bar(beats.beat_of(time));
        bars[bar].push((index, within / beats.step(bar, 16)));
    }
    for (bar, part) in bars.iter().enumerate().filter(|(_, p)| p.len() >= 4) {
        let meter = &beats.bars[bar];
        let step = beats.step(bar, 16);
        for (at, &(index, slot)) in part.iter().enumerate() {
            let options = &mut choices[index];
            if !(0.42..=0.58).contains(&slot.fract()) || options.iter().any(|c| c.2) || !independent(index, step * meter.beat) {
                continue;
            }
            let others = bars.iter().enumerate().filter_map(|(j, other)| {
                let m = &beats.bars[j];
                (j != bar && m.unit == meter.unit && m.beats == meter.beats).then_some(other.as_slice())
            });
            if let Some(line) = consensus(part, at, others) {
                let time = beats.time_of(beats.first[bar] + line * step);
                // A soft preference. The ordered fit still has to make
                // this line work with the strokes on either side.
                if let Some(c) = options.iter_mut().find(|c| (c.0 - time).abs() < 0.0005) {
                    c.1 -= 0.25 * step * meter.beat;
                }
            }
        }
    }
}

type Stroke = (usize, f64);

fn consensus<'a>(part: &[Stroke], at: usize, others: impl Iterator<Item = &'a [Stroke]>) -> Option<f64> {
    let slot = part[at].1;
    let mut votes = [0, 0];
    for other in others {
        if other.len() != part.len()
            || part
                .iter()
                .zip(other)
                .enumerate()
                .any(|(i, (a, b))| i != at && a.1.round() != b.1.round())
        {
            continue;
        }
        let heard = other[at].1;
        let line = heard.round();
        if (heard - line).abs() <= 0.2 && (slot - line).abs() < 1.0 {
            votes[usize::from(line > slot)] += 1;
        }
    }
    match votes {
        [n, 0] if n >= 2 => Some(slot.floor()),
        [0, n] if n >= 2 => Some(slot.ceil()),
        _ => None,
    }
}

#[test]
fn repeated_bars_need_two_clear_agreeing_examples_of_the_same_rhythm() {
    let part = |x| [(0, 0.), (1, x), (2, 8.), (3, 12.)];
    let played = part(4.49);
    let up = part(5.1);
    let down = part(4.);
    let mut fill = up;
    fill[3].1 = 14.;
    let vote = |bars: &[&[Stroke]]| consensus(&played, 1, bars.iter().copied());
    assert_eq!(vote(&[&up, &up]), Some(5.));
    assert_eq!(vote(&[&down, &down]), Some(4.));
    assert_eq!(vote(&[&up, &fill, &played]), None);
    assert_eq!(vote(&[&up, &up, &down]), None);
}
