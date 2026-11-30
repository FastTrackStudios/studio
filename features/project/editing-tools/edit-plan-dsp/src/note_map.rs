//! The written part's note numbers mapped to the classes whose events
//! they land on, learned from the recording: old Studio's
//! `engine-core/src/drum_reference.rs:197` (`learn_map`, `Mapped`,
//! `RefNote`) at `6985ad98f`, unchanged but for names (`piece` is `class`).

/// One written note, in project time (old `RefNote`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WrittenNote {
    pub time: f64,
    pub pitch: u8,
    pub velocity: u8,
}

/// One note number's place among the classes, as learned.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapped {
    pub pitch: u8,
    /// How many notes it has.
    pub notes: usize,
    /// The class it plays — `None` when it lands on none.
    pub class: Option<String>,
    /// The share of its notes on that class's hits (0..1).
    pub agreement: f64,
}

/// How much of a pitch's notes must land on a class's hits for it to be
/// that class's note.
pub const MAP_AGREEMENT: f64 = 0.5;

/// A class whose hits are near this share of notes slid off their times
/// is near any note at all — a dead trigger's noise — and maps nothing.
const HOPELESS: f64 = 0.9;

/// Each note number mapped to the class whose hits most of its notes
/// land on (within `window` seconds) — `classes` are each class's name
/// and its hits' times, by time.
///
/// What counts is how much more often than chance: a class hit all the
/// time — a dead trigger reading its own noise — has every note near one
/// of its "hits", and would take every pitch. Chance is measured, not
/// assumed: the same notes slid off their times by a sweep of offsets
/// (a quarter second to a second and a quarter, either way) land near
/// the class's hits this often. Notes and hits both sit on a grid, so a
/// busy kick is near a slid note far more often than its density says —
/// and a crash written on every kick lands on the kick as often slid as
/// not. `agreement` is the share over that chance, scaled back to 0..1.
#[must_use]
pub fn learn_map(notes: &[WrittenNote], classes: &[(String, Vec<f64>)], window: f64) -> Vec<Mapped> {
    // Off-grid offsets, both ways: 41 steps from 0.25 s to 1.25 s.
    let slides: Vec<f64> = (0..41_u32)
        .map(|i| f64::from(i).mul_add(0.025, 0.25))
        .flat_map(|s| [s, -s])
        .collect();
    // Only where the class plays at all: a note slid off the end of the
    // song lands on nothing, by no chance of the class's.
    let chance = |times: &[f64], hits: &[f64]| {
        let (Some(first), Some(last)) = (hits.first(), hits.last()) else {
            return 0.0;
        };
        let (mut landed, mut tried) = (0_usize, 0_usize);
        for s in &slides {
            for t in times
                .iter()
                .map(|t| t + s)
                .filter(|t| t >= first && t <= last)
            {
                tried = tried.saturating_add(1);
                if near(hits, t, window) {
                    landed = landed.saturating_add(1);
                }
            }
        }
        ratio(landed, tried)
    };
    let mut pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable();
    pitches.dedup();
    pitches
        .into_iter()
        .map(|pitch| {
            let times: Vec<f64> = notes
                .iter()
                .filter(|n| n.pitch == pitch)
                .map(|n| n.time)
                .collect();
            let best = classes
                .iter()
                .map(|(name, hits)| {
                    let on = times.iter().filter(|t| near(hits, **t, window)).count();
                    let by_chance = chance(&times, hits);
                    // A class near nine slid notes in ten is near
                    // everything: what it is near says nothing.
                    let over = if by_chance >= HOPELESS {
                        0.0
                    } else {
                        ((ratio(on, times.len()) - by_chance) / (1.0 - by_chance)).max(0.0)
                    };
                    (name, over)
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let (class, agreement) = match best {
                Some((name, share)) if share >= MAP_AGREEMENT => (Some(name.clone()), share),
                Some((_, share)) => (None, share),
                None => (None, 0.0),
            };
            Mapped {
                pitch,
                notes: times.len(),
                class,
                agreement,
            }
        })
        .collect()
}

/// `part` of `whole`, 0..1 (0 of nothing).
#[must_use]
pub fn share(part: usize, whole: usize) -> f64 {
    ratio(part, whole)
}

fn ratio(part: usize, whole: usize) -> f64 {
    let part = u32::try_from(part).unwrap_or(u32::MAX);
    let whole = u32::try_from(whole).unwrap_or(u32::MAX).max(1);
    f64::from(part) / f64::from(whole)
}

/// Whether a time in `sorted` is within `window` of `t`.
fn near(sorted: &[f64], t: f64, window: f64) -> bool {
    let at = sorted.partition_point(|x| *x < t - window);
    sorted.get(at).is_some_and(|x| (x - t).abs() <= window)
}

