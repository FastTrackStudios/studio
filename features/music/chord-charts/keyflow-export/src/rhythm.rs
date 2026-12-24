//! Stretches of time written as notes: each one's value, dots and tuplet,
//! and where one stretch has to be two notes tied.

/// A place or a length in time: [`QUARTER`] to a quarter note.
pub type Ticks = i64;

/// Ticks in a quarter note: whole down to 128ths, ninths, fifths and sevenths.
pub const QUARTER: Ticks = 10_080;

/// The shortest plain note written (a 64th).
const SHORTEST: Ticks = QUARTER / 16;

/// The note values, longest first, by MusicXML's names.
const VALUES: [(Ticks, &str); 8] = [
    (QUARTER * 8, "breve"),
    (QUARTER * 4, "whole"),
    (QUARTER * 2, "half"),
    (QUARTER, "quarter"),
    (QUARTER / 2, "eighth"),
    (QUARTER / 4, "16th"),
    (QUARTER / 8, "32nd"),
    (QUARTER / 16, "64th"),
];

/// A tuplet: `actual` notes in the time of `normal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tuplet {
    pub actual: u8,
    pub normal: u8,
    pub starts: bool,
    pub stops: bool,
}

/// One written note of a stretch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Written {
    /// Which stretch it is of.
    pub of: usize,
    pub start: Ticks,
    pub length: Ticks,
    pub value: &'static str,
    pub dots: u8,
    pub tuplet: Option<Tuplet>,
    /// Whether its stretch starts, and ends, with it.
    pub first: bool,
    pub last: bool,
}

/// The fractions of a quarter a chart's rounded times stand for, the plain
/// ones first.
const STEPS: [i64; 11] = [1, 2, 3, 4, 6, 8, 5, 7, 12, 16, 24];

/// `quarters` (a chart's own times are rounded to a thousandth of a beat)
/// as the exact place it stands for.
pub(crate) fn exact(quarters: f64) -> Ticks {
    let near = STEPS.iter().find_map(|&step| {
        let steps = quarters * step as f64;
        ((steps - steps.round()).abs() < 0.006 * step as f64).then(|| steps.round() as i64 * QUARTER / step)
    });
    near.unwrap_or_else(|| (quarters * 32.0).round() as i64 * QUARTER / 32)
}

/// A bar's length.
pub(crate) fn bar_length((beats, value): (u8, u8)) -> Ticks {
    i64::from(beats) * QUARTER * 4 / i64::from(value)
}

/// Whether `meter` is counted in dotted beats (6/8, 9/8, 12/8).
pub(crate) const fn compound((beats, value): (u8, u8)) -> bool {
    value == 8 && beats > 3 && beats.is_multiple_of(3)
}

fn plain(at: Ticks) -> bool {
    at % SHORTEST == 0
}

/// The notes `stretches` (start and end in their bar, one after another) are
/// written as. `tuplets` has the one each is written in, where the chart
/// says; the rest are known by their times.
pub(crate) fn write(stretches: &[(Ticks, Ticks)], tuplets: &[Option<(u8, u8)>], bar: Ticks) -> Vec<Written> {
    let mut left: Vec<(usize, Ticks, Ticks)> = stretches
        .iter()
        .enumerate()
        .map(|(of, &(start, end))| (of, start, end))
        .filter(|(_, start, end)| start < end)
        .collect();
    left.reverse();
    let mut out: Vec<Written> = Vec::new();
    while let Some(&(of, start, end)) = left.last() {
        let said = tuplets.get(of).copied().flatten().and_then(|ratio| tuplet_of(&left, ratio, bar));
        match said.or_else(|| tuplet_at(&left, bar)) {
            Some((length, actual, normal)) => {
                let from = out.len();
                while let Some((of, start_here, end)) = left.pop() {
                    let until = end.min(start + length);
                    let nominal = (until - start_here) * i64::from(actual) / i64::from(normal);
                    values(of, start_here, nominal, (normal, actual), &mut out);
                    if end > until {
                        left.push((of, until, end));
                    }
                    if until >= start + length {
                        break;
                    }
                }
                let last = out.len() - 1;
                for (at, note) in out.iter_mut().enumerate().skip(from) {
                    note.tuplet = Some(Tuplet {
                        actual,
                        normal,
                        starts: at == from,
                        stops: at == last,
                    });
                }
            }
            None => {
                left.pop();
                values(of, start, end - start, (1, 1), &mut out);
            }
        }
    }
    let ends: Vec<usize> = out.iter().map(|note| note.of).collect();
    for (at, note) in out.iter_mut().enumerate() {
        note.first = at == 0 || ends[at - 1] != note.of;
        note.last = ends.get(at + 1) != Some(&note.of);
    }
    out
}

/// The tuplet of `actual` notes in the time of `normal` that starts with the
/// last of `left`: the shortest its notes fill.
fn tuplet_of(left: &[(usize, Ticks, Ticks)], (actual, normal): (u8, u8), bar: Ticks) -> Option<(Ticks, u8, u8)> {
    let &(_, start, _) = left.last()?;
    let bounds = || left.iter().rev().map(|&(_, _, end)| end);
    VALUES.iter().rev().map(|(value, _)| value * i64::from(normal)).find_map(|length| {
        let until = start + length;
        let inside = |at: &Ticks| (at - start) * i64::from(actual) % length == 0;
        let fits = until <= bar && bounds().any(|at| at == until) && bounds().take_while(|&at| at < until).all(|at| inside(&at));
        fits.then_some((length, actual, normal))
    })
}

/// The tuplet that starts with the last of `left`, if its times need one:
/// its length, and how many notes in the time of how many.
fn tuplet_at(left: &[(usize, Ticks, Ticks)], bar: Ticks) -> Option<(Ticks, u8, u8)> {
    let &(_, start, end) = left.last()?;
    if !plain(start) || plain(end) {
        return None;
    }
    let bounds: Vec<Ticks> = left.iter().rev().map(|&(_, _, end)| end).collect();
    let lengths = [QUARTER / 4, QUARTER / 2, QUARTER, QUARTER * 2, QUARTER * 4];
    let kinds = [(3, 2), (6, 4), (5, 4), (7, 4), (9, 8)];
    let fits = |closed: bool| {
        lengths.iter().find_map(|&length| {
            let until = start + length;
            let inside = || bounds.iter().take_while(|&&at| at < until);
            if until > bar || (closed && !bounds.contains(&until)) {
                return None;
            }
            kinds
                .iter()
                .find(|(actual, _)| inside().all(|at| (at - start) * actual % length == 0))
                .map(|&(actual, normal)| (length, actual as u8, normal as u8))
        })
    };
    fits(true).or_else(|| fits(false))
}

/// `nominal` ticks from `start` as as few note values as it takes; each
/// lasts `scale.0 / scale.1` of its value.
fn values(of: usize, start: Ticks, nominal: Ticks, (over, under): (u8, u8), out: &mut Vec<Written>) {
    let (mut at, mut left) = (start, nominal);
    while left > 0 {
        let dotted = |dots: u8| {
            VALUES
                .iter()
                .find(|(value, _)| dotted_length(*value, dots) == left)
                .map(|&(value, name)| (value, name, dots))
        };
        // A length no value has: its longest value first (the shortest one
        // for what's less than that, so the bar still adds up).
        let (value, name, dots) = (0..=2).find_map(dotted).unwrap_or_else(|| {
            let (value, name) = VALUES
                .iter()
                .find(|(value, _)| *value <= left)
                .copied()
                .unwrap_or(VALUES[VALUES.len() - 1]);
            (value.min(left), name, 0)
        });
        let written = dotted_length(value, dots);
        let length = written * i64::from(over) / i64::from(under);
        out.push(Written {
            of,
            start: at,
            length,
            value: name,
            dots,
            tuplet: None,
            first: false,
            last: false,
        });
        at += length;
        left -= written;
    }
}

fn dotted_length(value: Ticks, dots: u8) -> Ticks {
    value * 2 - (value >> dots)
}
