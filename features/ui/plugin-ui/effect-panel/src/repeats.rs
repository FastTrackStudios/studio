//! The curves of a delay's repeats: every repeat a small spectrum where it
//! falls, as tall as it is loud, lit as far up as the sound it repeats was.
//! From what the engine says of them ([`delay::live`]).

use delay::live::{Shown, rows};
use frame::surface::runtime::{CurveInputs, FeedValues, Series};

/// The provider's name in a face's document. Its inputs: feeds `repeats`,
/// `loop_left` and `loop_right`; values `bpm`, `show` (which of `span_0`…,
/// quarter notes, is shown) and `width` (px of the axis, 0 to 1 over what
/// is shown).
///
/// A line for either side (`left_…`, `right_…`), 0 the ground and 1 as loud
/// as the sound: `hills`, how loud each repeat comes back; `lit`, how much
/// of it is heard now; `stems`, one at each repeat; `fall`, from repeat to
/// repeat; and `sound` and `sound_lit`, the sound itself at the start.
pub const NAME: &str = "delay.repeats";

/// This far down nothing is left of a repeat.
const FLOOR_DB: f64 = 42.0;
/// How wide a repeat may be, px.
const NARROWEST: f64 = 6.0;
const WIDEST: f64 = 92.0;
/// The sound's own, of which the later half shows.
const SOUND: f64 = 58.0;
/// The frequencies across a repeat, Hz.
const LOW: f64 = 62.0;
const HIGH: f64 = 16_000.0;

/// How high `db` stands, 1 as loud as the sound.
fn height(db: f64) -> f64 {
    (1.0 + db / FLOOR_DB).clamp(0.0, 1.06)
}

/// How much of what is `lit` dB is heard: louder music fills a repeat.
fn heard(lit: f64) -> f64 {
    (1.5 * (lit + 2.0)).clamp(-60.0, 0.0)
}

/// One repeat on one side.
struct Hill {
    /// Where it stands, 0 to 1.
    at: f64,
    db: f64,
    lit: f64,
    trip: f64,
}

/// The loop's filters across a repeat, against 1 kHz: dB from −1 to 1.
fn shape(filter: Option<&FeedValues>) -> [f64; 33] {
    let at = |hz: f64| filter.and_then(|f| f.level(hz, hz, hz)).unwrap_or(0.0);
    let middle = at(1000.0);
    std::array::from_fn(|i| at(LOW * (HIGH / LOW).powf(i as f64 / 32.0)) - middle)
}

/// How high a hill `db` loud is `u` (−1 to 1) across it.
fn over(shape: &[f64; 33], trip: f64, db: f64, u: f64) -> f64 {
    let place = (u + 1.0) * 16.0;
    let i = (place as usize).min(31);
    let bent = shape[i] + (shape[i + 1] - shape[i]) * (place - i as f64);
    let square = u * u;
    height(db + trip * bent - 15.0 * square - 34.0 * square * square * square)
}

/// The outline of `hills` together, `width` px wide.
fn outline(name: &str, hills: &[Hill], wide: f64, width: f64, shape: &[f64; 33], lit: bool) -> Series {
    let last = width.max(2.0) as usize;
    let mut tall = vec![0.0_f64; last + 1];
    for hill in hills {
        let db = if lit { hill.db + heard(hill.lit) } else { hill.db };
        if lit && height(db) <= 0.0 {
            continue;
        }
        let (middle, half) = (hill.at * width, wide / 2.0);
        let first = (middle - half).max(0.0).ceil() as usize;
        let end = ((middle + half).max(0.0) as usize).min(last);
        for (x, tall) in tall.iter_mut().enumerate().take(end + 1).skip(first) {
            *tall = tall.max(over(shape, hill.trip, db, (x as f64 - middle) / half));
        }
    }
    // Only the hills are drawn, down to the ground on either side.
    let stands = |x: Option<&f64>| x.is_some_and(|t| *t > 0.0);
    let points = (0..=last).map(|x| {
        let drawn = stands(tall.get(x)) || stands(tall.get(x + 1)) || x.checked_sub(1).is_some_and(|x| stands(tall.get(x)));
        (x as f64 / last as f64, if drawn { tall[x] } else { f64::NAN })
    });
    Series::new(name, points.collect())
}

/// The first repeat of every trip (the loudest, where a trip has several),
/// joined.
fn fall(name: &str, hills: &[Hill]) -> Series {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut trip = 0.0;
    for hill in hills {
        let point = (hill.at, height(hill.db));
        if hill.trip > trip {
            trip = hill.trip;
            points.push(point);
        } else if let Some(kept) = points.last_mut().filter(|kept| hill.trip == trip && kept.1 < point.1) {
            *kept = point;
        }
    }
    Series::new(name, points)
}

/// See [`NAME`].
#[must_use]
pub fn repeats(inputs: &CurveInputs) -> Vec<Series> {
    let shown: Vec<Shown> = inputs.feeds.get("repeats").map_or_else(Vec::new, |f| rows(&f.values).collect());
    let Some((sound, repeats)) = shown.split_first() else {
        return Vec::new();
    };
    let span = inputs.or(&format!("span_{:.0}", inputs.or("show", 0.0)), 4.0);
    let whole_ms = span * 60_000.0 / inputs.or("bpm", 120.0).max(1.0);
    let width = inputs.or("width", 600.0);
    let flat = [0.0; 33];
    let mut out = Vec::with_capacity(12);
    for (side, (name, filter)) in [("left", "loop_left"), ("right", "loop_right")].into_iter().enumerate() {
        let mut hills: Vec<Hill> = repeats
            .iter()
            .filter(|r| r.level_db[side] > -FLOOR_DB)
            .map(|r| Hill {
                at: r.time_ms[side] / whole_ms,
                db: r.level_db[side],
                lit: r.lit_db[side],
                trip: r.trip,
            })
            .collect();
        hills.sort_by(|a, b| a.at.total_cmp(&b.at));
        // Side by side, never one on another.
        let mut before = 0.0;
        let mut closest = f64::INFINITY;
        for hill in hills.iter().filter(|h| h.at <= 1.0) {
            if hill.at - before > 1e-6 {
                closest = closest.min(hill.at - before);
            }
            before = hill.at;
        }
        let wide = (closest * width * 1.02).clamp(NARROWEST, WIDEST);
        let shape = shape(inputs.feeds.get(filter));
        out.push(outline(&format!("{name}_hills"), &hills, wide, width, &shape, false));
        out.push(outline(&format!("{name}_lit"), &hills, wide, width, &shape, true));
        let stems = hills.iter().filter(|h| h.at <= 1.0).flat_map(|h| {
            let top = height(h.db);
            [(h.at, 0.0), (h.at, top), (h.at, f64::NAN)]
        });
        out.push(Series::new(format!("{name}_stems"), stems.collect()));
        out.push(fall(&format!("{name}_fall"), &hills));
        let own = [Hill {
            at: 0.0,
            db: 0.0,
            lit: sound.lit_db[side],
            trip: 0.0,
        }];
        out.push(outline(&format!("{name}_sound"), &own, SOUND, width, &flat, false));
        out.push(outline(&format!("{name}_sound_lit"), &own, SOUND, width, &flat, true));
    }
    out
}

/// The placed taps' provider. Its inputs, for every tap `n` there may be:
/// values `on_n`, `time_n` and `level_n`, as the plot's axes have them.
pub const TAPS: &str = "delay.taps";

/// See [`TAPS`]: a stem from the ground up to every tap that is on.
#[must_use]
pub fn taps(inputs: &CurveInputs) -> Vec<Series> {
    let on = (1..=delay::PLACED_TAPS).filter(|n| inputs.or(&format!("on_{n}"), 0.0) >= 0.5);
    let stems = on.flat_map(|n| {
        let (time, level) = (inputs.or(&format!("time_{n}"), 0.0), inputs.or(&format!("level_{n}"), 0.0));
        [(time, 0.0), (time, level), (time, f64::NAN)]
    });
    vec![Series::new("stems", stems.collect())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use delay::live::{ROW, SILENT_DB};
    use frame::surface::proto::Axis;
    use std::sync::Arc;

    /// A quarter note at 120, half as loud every trip, on the left only.
    fn quarters(show: f64) -> CurveInputs {
        let mut feed = vec![0.0, 0.0, 0.0, 0.0, -6.0, -6.0, 0.0, 0.0];
        for trip in 1..=9 {
            let trip = f64::from(trip);
            feed.extend([500.0 * trip, 508.0 * trip, -6.0 * trip, SILENT_DB, -2.0, SILENT_DB, trip, 0.0]);
        }
        feed.extend([-1.0; ROW]);
        let mut inputs = CurveInputs::new(Axis::Linear { min: 0.0, max: 1.0 })
            .with("bpm", 120.0)
            .with("show", show)
            .with("span_0", 2.0)
            .with("span_1", 4.0)
            .with("width", 600.0);
        inputs.feeds.insert(
            "repeats".into(),
            FeedValues {
                values: Arc::new(feed),
                band: None,
            },
        );
        inputs
    }

    fn series(all: &[Series], name: &str) -> Vec<(f64, f64)> {
        all.iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .points
            .clone()
    }

    fn at(points: &[(f64, f64)], x: f64) -> f64 {
        points.iter().min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs())).unwrap().1
    }

    #[test]
    fn a_repeat_stands_on_its_beat_as_tall_as_it_is_loud() {
        let all = repeats(&quarters(1.0));
        let hills = series(&all, "left_hills");
        assert!((at(&hills, 0.25) - (1.0 - 6.0 / 42.0)).abs() < 0.01);
        assert!((at(&hills, 0.5) - (1.0 - 12.0 / 42.0)).abs() < 0.01);
        assert!(at(&hills, 0.375).is_nan(), "nothing between two repeats");
        assert!(series(&all, "right_hills").iter().all(|p| p.1.is_nan()), "none on the right");
        // Half as much shown: twice as far along.
        assert!((at(&series(&repeats(&quarters(0.0)), "left_hills"), 0.5) - (1.0 - 6.0 / 42.0)).abs() < 0.01);
    }

    #[test]
    fn it_is_lit_no_higher_than_it_stands() {
        let all = repeats(&quarters(1.0));
        let (hills, lit) = (series(&all, "left_hills"), series(&all, "left_lit"));
        assert!((at(&lit, 0.25) - at(&hills, 0.25)).abs() < 1e-9, "loud music fills it");
        for (hill, lit) in hills.iter().zip(&lit) {
            assert!(lit.1.is_nan() || lit.1 <= hill.1 + 1e-9);
        }
    }

    #[test]
    fn a_stem_stands_at_every_repeat_and_they_fall_from_trip_to_trip() {
        let all = repeats(&quarters(1.0));
        // Four beats shown, the fourth at the very end; −42 dB is the ground.
        assert_eq!(series(&all, "left_stems").iter().filter(|p| p.1.is_nan()).count(), 4);
        let fall = series(&all, "left_fall");
        assert_eq!(fall.len(), 6);
        assert!(fall.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 < w[0].1));
    }

    #[test]
    fn a_tap_that_is_on_has_a_stem_up_to_its_level() {
        let inputs = CurveInputs::new(Axis::Linear { min: 0.0, max: 100.0 })
            .with("on_1", 0.0)
            .with("time_1", 10.0)
            .with("on_3", 1.0)
            .with("time_3", 75.0)
            .with("level_3", 50.0);
        let stems = series(&taps(&inputs), "stems");
        assert_eq!(stems[..2], [(75.0, 0.0), (75.0, 50.0)]);
        assert!(stems.len() == 3 && stems[2].1.is_nan());
    }

    #[test]
    fn with_nothing_from_the_engine_nothing_is_drawn() {
        assert!(repeats(&CurveInputs::new(Axis::Linear { min: 0.0, max: 1.0 })).is_empty());
    }
}
