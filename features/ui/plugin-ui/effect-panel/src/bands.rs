//! `comp.bands`: a compressor's bands over the frequencies, for the faces
//! that draw them (`Embed::register_curve`).
//!
//! | input | |
//! |---|---|
//! | `bands` | how many, from 0 for one (the option's place) |
//! | `split_1` … | where band 1 meets band 2, Hz, and so on |
//! | `threshold_1` … | dB |
//! | `reduction_1` … | what each takes away now, dB (≤ 0) |
//!
//! | series | |
//! |---|---|
//! | `range_1` … | how much of a frequency is in the band, 0 to 1: it leans into its neighbours as the filters do |
//! | `threshold_1` … | the threshold from one edge of the band to the other |
//! | `reduction_1` … | what is taken away there, dB: the parts of one line, as wide as its band |
//!
//! And [`BASS`], the band a bass enhancer makes its harmonics from: `key`
//! (0: from `focus`, Hz; 1: from `note`, semitones over A0; 2: from the note
//! played, which nobody knows here) and `octaves` to `band` and `edges`.
//!
//! And [`REGION`], a stretch of an equaliser's frequencies from `low` to
//! `high`: `range` and, over it, `edge`; both a hair short of its ends, so
//! that two beside each other are two.
//!
//! And [`CAB`], what a cabinet does to every frequency (`response`, a feed),
//! at the `level` it comes out, dB: `response`.

use frame::surface::runtime::{CurveInputs, Series};

pub const BASS: &str = "bass.band";
pub const CAB: &str = "cab.response";
pub const REGION: &str = "eq.region";

/// A crossover's slope: 24 dB an octave.
const STEEP: i32 = 4;
/// Less than this of a frequency isn't drawn as the band's.
const NOTHING: f64 = 0.004;

pub fn curves(inputs: &CurveInputs) -> Vec<Series> {
    let count = inputs.or("bands", 0.0).round().max(0.0) as usize + 1;
    let xs = inputs.xs();
    let (Some(low), Some(high)) = (xs.first().copied(), xs.last().copied()) else {
        return Vec::new();
    };
    // From one edge to the next; one never stands before the one before it.
    let mut edges = vec![low];
    for split in 1..count {
        let before = edges[split - 1];
        edges.push(inputs.or(&format!("split_{split}"), before).clamp(before, high));
    }
    edges.push(high);
    // How much of `x` is above edge `i`: the outer ones cut nothing off.
    let above = |i: usize, x: f64| match i {
        0 => 1.0,
        i if i == count => 0.0,
        i => 1.0 / (1.0 + (edges[i] / x).powi(STEEP)),
    };
    let share = |band: usize, x: f64| (above(band, x) - above(band + 1, x)).max(0.0);
    let taken: Option<Vec<f64>> = (1..=count).map(|n| inputs.get(&format!("reduction_{n}"))).collect();

    let mut out = Vec::new();
    for band in 0..count {
        let (from, to, n) = (edges[band], edges[band + 1], band + 1);
        let range = xs.iter().map(|&x| (x, share(band, x))).filter(|(_, y)| *y > NOTHING);
        out.push(Series::new(format!("range_{n}"), range.collect()));
        if let Some(level) = inputs.get(&format!("threshold_{n}")) {
            out.push(Series::new(format!("threshold_{n}"), vec![(from, level), (to, level)]));
        }
        if let Some(taken) = &taken {
            let at = |x: f64| (x, (0..count).map(|i| share(i, x) * taken[i].min(0.0)).sum());
            let inside = xs.iter().copied().filter(|x| *x > from && *x < to);
            let line = [from].into_iter().chain(inside).chain([to]).map(at);
            out.push(Series::new(format!("reduction_{n}"), line.collect()));
        }
    }
    out
}

/// The band a bass enhancer makes its harmonics from.
pub fn bass(inputs: &CurveInputs) -> Vec<Series> {
    let from = match inputs.or("key", 0.0).round() as i32 {
        0 => inputs.or("focus", 80.0),
        1 => 27.5 * (inputs.or("note", 0.0).round() / 12.0).exp2(),
        _ => return Vec::new(),
    };
    let (band, edges) = crate::levels::between(from, from * inputs.or("octaves", 2.5).exp2());
    vec![Series::new("band", band), Series::new("edges", edges)]
}

/// A region of an equaliser's frequencies.
pub fn region(inputs: &CurveInputs) -> Vec<Series> {
    const HAIR: f64 = 1.012;
    let (Some(low), Some(high)) = (inputs.get("low"), inputs.get("high")) else {
        return Vec::new();
    };
    let ends = vec![(low * HAIR, 1.0), ((high / HAIR).max(low * HAIR), 1.0)];
    vec![Series::new("range", ends.clone()), Series::new("edge", ends)]
}

/// What a cabinet does to every frequency, at its level.
pub fn cab(inputs: &CurveInputs) -> Vec<Series> {
    let Some(response) = inputs.feeds.get("response") else {
        return Vec::new();
    };
    let (xs, level) = (inputs.xs(), inputs.or("level", 0.0));
    let line = xs.iter().filter_map(|&hz| Some((hz, response.level(hz, hz, hz)? + level)));
    vec![Series::new("response", line.collect())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;
    use frame::surface::runtime::FeedValues;

    fn four() -> CurveInputs {
        let mut inputs = CurveInputs::new(Axis::Log {
            f_min: 20.0,
            f_max: 20_000.0,
        })
        .with("bands", 3.0);
        for (n, hz) in [(1, 120.0), (2, 1000.0), (3, 5000.0)] {
            inputs = inputs.with(&format!("split_{n}"), hz);
        }
        for n in 1..=4 {
            inputs = inputs.with(&format!("threshold_{n}"), -10.0 * f64::from(n));
            inputs = inputs.with(&format!("reduction_{n}"), -2.0 * f64::from(n));
        }
        inputs
    }

    fn series(inputs: &CurveInputs, name: &str) -> Vec<(f64, f64)> {
        let found = curves(inputs).into_iter().find(|s| s.name == name);
        found.map(|s| s.points).unwrap_or_default()
    }

    #[test]
    fn the_bands_together_are_all_of_every_frequency() {
        let ranges: Vec<_> = (1..=4).map(|n| series(&four(), &format!("range_{n}"))).collect();
        for x in four().xs() {
            let of = |r: &Vec<(f64, f64)>| r.iter().find(|p| p.0 == x).map_or(0.0, |p| p.1);
            let whole: f64 = ranges.iter().map(of).sum();
            assert!((whole - 1.0).abs() < 0.02, "{x} Hz: {whole}");
        }
    }

    #[test]
    fn a_threshold_goes_from_edge_to_edge() {
        assert_eq!(series(&four(), "threshold_2"), [(120.0, -20.0), (1000.0, -20.0)]);
        assert_eq!(series(&four(), "threshold_4"), [(5000.0, -40.0), (20_000.0, -40.0)]);
        assert!(series(&four(), "threshold_5").is_empty(), "there are four");
    }

    #[test]
    fn the_reduction_is_one_line() {
        let parts: Vec<_> = (1..=4).map(|n| series(&four(), &format!("reduction_{n}"))).collect();
        for pair in parts.windows(2) {
            assert_eq!(pair[0].last(), pair[1].first());
        }
        let middle = parts[1].iter().min_by(|a, b| (a.0 - 350.0).abs().total_cmp(&(b.0 - 350.0).abs()));
        assert!((middle.unwrap().1 + 4.0).abs() < 0.3, "band 2 takes 4 dB: {middle:?}");
    }

    #[test]
    fn a_crossover_dragged_past_the_next_leaves_no_band_the_wrong_way_round() {
        let crossed = four().with("split_1", 3000.0);
        let ends = series(&crossed, "threshold_2");
        assert_eq!(ends, [(3000.0, -20.0), (3000.0, -20.0)]);
        assert!(series(&crossed, "range_2").iter().all(|p| p.1 >= 0.0));
    }

    #[test]
    fn one_band_is_the_whole_width() {
        let one = CurveInputs::new(Axis::Log {
            f_min: 20.0,
            f_max: 20_000.0,
        })
        .with("bands", 0.0);
        assert!(series(&one, "range_1").iter().all(|p| p.1 == 1.0));
        assert!(series(&one, "reduction_1").is_empty(), "nothing is heard yet");
    }

    #[test]
    fn harmonics_are_made_from_a_frequency_or_a_note() {
        let band = |key: f64| {
            let hz = CurveInputs::new(Axis::Log { f_min: 20.0, f_max: 800.0 });
            bass(&hz.with("key", key).with("focus", 60.0).with("note", 12.0).with("octaves", 2.0))
        };
        let ends = |all: Vec<Series>| {
            all.iter()
                .find(|s| s.name == "band")
                .expect("a band")
                .points
                .iter()
                .map(|p| p.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(ends(band(0.0)), [60.0, 240.0]);
        assert_eq!(ends(band(1.0)), [55.0, 220.0], "A1");
        assert!(band(2.0).is_empty(), "nobody played a note yet");
    }

    #[test]
    fn a_region_ends_before_the_next_begins() {
        let hz = |low: f64, high: f64| {
            let axis = Axis::Log {
                f_min: 14.0,
                f_max: 23_500.0,
            };
            region(&CurveInputs::new(axis).with("low", low).with("high", high))
        };
        let (weight, mud) = (hz(60.0, 145.0), hz(145.0, 300.0));
        assert!(weight[0].points[1].0 < mud[0].points[0].0);
        let needle = hz(100.0, 100.5);
        assert!(needle[0].points[0].0 <= needle[0].points[1].0, "never the wrong way round");
    }

    #[test]
    fn a_cabinets_response_moves_with_its_level() {
        let hz = || {
            CurveInputs::new(Axis::Log {
                f_min: 30.0,
                f_max: 16_000.0,
            })
        };
        assert!(cab(&hz()).is_empty(), "nothing is loaded yet");
        let mut inputs = hz().with("level", 6.0);
        let falls: Vec<f64> = (0..128).map(|i| -0.25 * f64::from(i)).collect();
        let heard = FeedValues {
            values: falls.into(),
            band: Some((20.0, 20_000.0)),
        };
        inputs.feeds.insert("response".into(), heard);
        let line = cab(&inputs).remove(0).points;
        assert_eq!(line.len(), hz().xs().len());
        assert!(line.windows(2).all(|p| p[1].1 <= p[0].1), "it falls all the way");
        // 632 Hz is the middle of the 128 points.
        let middle = line
            .iter()
            .min_by(|a, b| (a.0 - 632.0).abs().total_cmp(&(b.0 - 632.0).abs()))
            .unwrap();
        assert!((middle.1 - (6.0 - 0.25 * 63.5)).abs() < 0.2, "{middle:?}");
    }
}
