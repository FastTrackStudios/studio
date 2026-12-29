//! What a drum trigger found.
//!
//! | provider | inputs | series |
//! |---|---|---|
//! | [`TRIGGER_HITS`] | `levels`, `velocities` (feeds, the oldest first) | `stems` (up to each hit's level, dB), `beads` (a point at each) |
//! | [`TRIGGER_LOUDNESS`] | `threshold`, `dynamics`, `curve`, `least`, `most`; both feeds | `loudness` (how hard a note a hit of that level plays, 1 to 127), `last` (the last hit: a point) |

use drum_trigger::VelocityCurve;
use drum_trigger_dsp::VelocityMapper;
use frame::surface::runtime::{CurveInputs, Series};

pub const TRIGGER_HITS: &str = "trigger.hits";
pub const TRIGGER_LOUDNESS: &str = "trigger.loudness";

/// Past the foot of any plot, dB.
const FAR: f64 = -1000.0;

/// Each hit: where it is (0 the oldest, 1 now), its level and its velocity.
/// A long block is several points of one hit.
fn hits(inputs: &CurveInputs) -> Vec<(f64, f64, f64)> {
    let feed = |name: &str| inputs.feeds.get(name).map(|feed| feed.values.clone());
    let (Some(levels), Some(velocities)) = (feed("levels"), feed("velocities")) else {
        return Vec::new();
    };
    let last = velocities.len().saturating_sub(1).max(1) as f64;
    let mut was = 0.0;
    let each = levels.iter().zip(velocities.iter()).enumerate();
    each.filter_map(|(i, (level, velocity))| {
        let begins = *velocity > 0.0 && *velocity != was;
        was = *velocity;
        begins.then_some((i as f64 / last, *level, *velocity))
    })
    .collect()
}

/// Each hit of the last seconds.
pub fn trigger_hits(inputs: &CurveInputs) -> Vec<Series> {
    let hits = hits(inputs);
    let stem = |(x, level, _): &(f64, f64, f64)| [(*x, FAR), (*x, *level), (*x, f64::NAN)];
    let bead = |(x, level, _): &(f64, f64, f64)| [(*x, *level), (*x + 5e-4, *level), (*x, f64::NAN)];
    vec![
        Series::new("stems", hits.iter().flat_map(stem).collect()),
        Series::new("beads", hits.iter().flat_map(bead).collect()),
    ]
}

/// How hard a note a hit plays, as the trigger itself maps it.
pub fn trigger_loudness(inputs: &CurveInputs) -> Vec<Series> {
    let threshold = inputs.or("threshold", -30.0);
    let least = inputs.or("least", 0.0) / 100.0;
    let mapper = VelocityMapper {
        dynamics: inputs.or("dynamics", 50.0) / 100.0,
        curve: VelocityCurve::from_index(inputs.or("curve", 0.0).round().max(0.0) as usize),
        min_velocity: least,
        max_velocity: (inputs.or("most", 100.0) / 100.0).max(least),
        ..VelocityMapper::new()
    };
    let gain = |db: f64| 10f64.powf(db / 20.0);
    let plays = |level: f64| f64::from(VelocityMapper::to_midi(mapper.map(gain(level), gain(threshold))));
    let over = inputs.xs().into_iter().filter(|level| *level > threshold);
    let mut all = vec![Series::new(
        "loudness",
        [threshold].into_iter().chain(over).map(|level| (level, plays(level))).collect(),
    )];
    if let Some((_, level, velocity)) = hits(inputs).last() {
        let at = level.max(threshold);
        all.push(Series::new("last", vec![(at, *velocity), (at + 0.1, *velocity)]));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;
    use frame::surface::runtime::FeedValues;
    use std::sync::Arc;

    fn inputs() -> CurveInputs {
        CurveInputs::new(Axis::Linear { min: -60.0, max: 0.0 })
    }

    fn heard(levels: &[f64], velocities: &[f64]) -> CurveInputs {
        let mut inputs = inputs();
        for (name, values) in [("levels", levels), ("velocities", velocities)] {
            let values = Arc::new(values.to_vec());
            inputs.feeds.insert(name.into(), FeedValues { values, band: None });
        }
        inputs
    }

    fn points(all: &[Series], name: &str) -> Vec<(f64, f64)> {
        all.iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .points
            .clone()
    }

    #[test]
    fn a_hit_is_drawn_once_however_long_its_block_was() {
        let all = trigger_hits(&heard(&[-96.0, -12.0, -12.0, -96.0, -6.0], &[0.0, 90.0, 90.0, 0.0, 110.0]));
        let beads: Vec<_> = points(&all, "beads").into_iter().step_by(3).collect();
        assert_eq!(beads, [(0.25, -12.0), (1.0, -6.0)]);
        assert!(points(&trigger_hits(&inputs()), "stems").is_empty(), "nothing was played yet");
    }

    #[test]
    fn a_note_is_as_hard_as_the_trigger_plays_it() {
        let drawn = |curve: f64| {
            let of = inputs().with("threshold", -30.0).with("dynamics", 50.0).with("curve", curve);
            points(&trigger_loudness(&of), "loudness")
        };
        let line = drawn(0.0);
        assert_eq!(line[0], (-30.0, 64.0), "half as hard as can be at the threshold");
        assert!(line.windows(2).all(|two| two[0].1 <= two[1].1) && line.last().unwrap().1 == 127.0);
        assert!(
            drawn(3.0).iter().all(|(_, velocity)| *velocity == 64.0),
            "the same whatever is played"
        );
        let last = trigger_loudness(&heard(&[-96.0, -12.0], &[0.0, 90.0]));
        assert_eq!(points(&last, "last")[0], (-12.0, 90.0));
    }
}
