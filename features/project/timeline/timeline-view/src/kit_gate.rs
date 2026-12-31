//! The legacy kit envelope affects only the drawn peaks. Keep the attacks
//! of different recordings separate, even where their times overlap.
use arrangement_canvas::Wave;
use kit_lanes::{LaneRole, folder_role};
use std::any::Any;
use std::sync::{Arc, Weak};
use timeline_view_model::hits::HitMark;

struct Gated {
    wave: Arc<dyn Wave>,
    start: f64,
    attacks: Arc<Vec<f64>>,
    hold: f64,
    fade: f64,
    key: u64,
}

#[derive(Default)]
pub(super) struct Gates {
    by_folder: std::collections::HashMap<(track::TrackId, Option<comping::LaneId>), [Arc<Vec<f64>>; 3]>,
}

impl Gates {
    pub(super) fn layer(
        &mut self,
        wave: Arc<dyn Wave>,
        span: &timeline_view_model::folds::Span,
        role: LaneRole,
        hits: &[HitMark],
        stack: Option<&super::TrackLanes>,
    ) -> Arc<dyn Wave> {
        let (index, hold, fade): (usize, f64, f64) = match role {
            LaneRole::Kick => (0, 0.10, 0.10),
            LaneRole::Snare => (1, 0.12, 0.12),
            LaneRole::Toms => (2, 0.25, 0.20),
            LaneRole::Other => return wave,
        };
        let start = span.start;
        let folder = span.folder;
        let lane = span.lane.filter(|_| stack.is_some_and(|s| !s.hits.is_empty()));
        let attacks = self.by_folder.entry((folder, lane)).or_insert_with(|| {
            let mut groups: [Vec<f64>; 3] = Default::default();
            let mut add = |class: &str, at| match folder_role(class) {
                Some(LaneRole::Kick) => groups[0].push(at),
                Some(LaneRole::Snare) => groups[1].push(at),
                Some(LaneRole::Toms) => groups[2].push(at),
                _ => {}
            };
            if let (Some(lane), Some(stack)) = (lane, stack) {
                for hit in &stack.hits {
                    if stack.order.get(hit.lane) == Some(&lane) {
                        add(hit.class.as_str(), hit.at);
                    }
                }
                for group in &mut groups {
                    group.sort_unstable_by(f64::total_cmp);
                }
            } else {
                let first = hits.partition_point(|hit| hit.track < folder);
                let end = hits.partition_point(|hit| hit.track <= folder);
                for hit in &hits[first..end] {
                    add(&hit.class, hit.at);
                }
            }
            groups.map(Arc::new)
        })[index]
            .clone();
        if attacks.is_empty() {
            return wave;
        }
        let mut key = super::key_of((wave.key(), start.to_bits(), hold.to_bits()));
        let first = attacks.partition_point(|&at| at < start - hold - fade);
        let end = attacks.partition_point(|&at| at <= start + wave.length() + 0.004);
        for at in &attacks[first..end] {
            key = super::key_of((key, at.to_bits()));
        }
        Arc::new(Gated {
            wave,
            start,
            attacks,
            hold,
            fade,
            key,
        })
    }
}
fn amount(elapsed: f64, hold: f64, fade: f64) -> f32 {
    1.0 - 0.85 * ((elapsed - hold) / fade).clamp(0.0, 1.0) as f32
}

impl Wave for Gated {
    fn key(&self) -> u64 {
        self.key
    }
    fn known_by_address(&self, hold: &mut dyn FnMut(Weak<dyn Any + Send + Sync>)) {
        self.wave.known_by_address(hold);
    }
    fn length(&self) -> f64 {
        self.wave.length()
    }
    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool {
        if !self.wave.columns(from, step, out) {
            return false;
        }
        let mut t = self.start + from;
        let mut next = self.attacks.partition_point(|&at| at <= t + 0.004);
        for peak in out {
            // Keep an attack anywhere inside a wide column at song zoom.
            while next < self.attacks.len() && self.attacks[next] <= t + step + 0.004 {
                next += 1;
            }
            let elapsed = if next == 0 { f64::INFINITY } else { t - self.attacks[next - 1] };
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
