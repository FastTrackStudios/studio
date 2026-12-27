//! The legacy kit envelope affects only the drawn peaks. One index per
//! folded row into the arrangement's existing, time-ordered hit marks.
use arrangement_canvas::Wave;
use midi_editor_view_model::drum_families::{LaneRole, folder_role};
use std::sync::Arc;
use timeline_view_model::hits::HitMark;

struct Gated {
    wave: Arc<dyn Wave>,
    start: f64,
    hits: Arc<Vec<HitMark>>,
    indices: Vec<usize>,
    hold: f64,
    fade: f64,
    key: u64,
}

pub(super) fn layer(wave: Arc<dyn Wave>, start: f64, folder: track::TrackId, role: LaneRole, hits: &Arc<Vec<HitMark>>) -> Arc<dyn Wave> {
    let (hold, fade): (f64, f64) = match role {
        LaneRole::Kick => (0.10, 0.10),
        LaneRole::Snare => (0.12, 0.12),
        LaneRole::Toms => (0.25, 0.20),
        LaneRole::Other => return wave,
    };
    let first = hits.partition_point(|hit| hit.track < folder);
    let end = hits.partition_point(|hit| hit.track <= folder);
    let indices: Vec<_> = (first..end).filter(|&i| folder_role(&hits[i].class) == Some(role)).collect();
    if indices.is_empty() {
        return wave;
    }
    let mut key = super::key_of((wave.key(), start.to_bits(), hold.to_bits()));
    for &i in &indices {
        key = super::key_of((key, hits[i].at.to_bits()));
    }
    Arc::new(Gated {
        wave,
        start,
        hits: hits.clone(),
        indices,
        hold,
        fade,
        key,
    })
}

fn amount(elapsed: f64, hold: f64, fade: f64) -> f32 {
    1.0 - 0.85 * ((elapsed - hold) / fade).clamp(0.0, 1.0) as f32
}

impl Wave for Gated {
    fn key(&self) -> u64 {
        self.key
    }
    fn length(&self) -> f64 {
        self.wave.length()
    }
    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool {
        if !self.wave.columns(from, step, out) {
            return false;
        }
        let mut t = self.start + from;
        let mut next = self.indices.partition_point(|&i| self.hits[i].at <= t + 0.004);
        for peak in out {
            // Keep an attack anywhere inside a wide column at song zoom.
            while next < self.indices.len() && self.hits[self.indices[next]].at <= t + step + 0.004 {
                next += 1;
            }
            let elapsed = if next == 0 {
                f64::INFINITY
            } else {
                t - self.hits[self.indices[next - 1]].at
            };
            *peak *= amount(elapsed, self.hold, self.fade);
            t += step;
        }
        true
    }
}

#[test]
fn kit_gate_holds_the_attack_then_leaves_faint_bleed() {
    for (time, expected) in [(-0.004, 1.0), (0.1, 1.0), (0.15, 0.575), (0.2, 0.15), (9.0, 0.15)] {
        assert!((amount(time, 0.1, 0.1) - expected).abs() < 1e-6);
    }
}
