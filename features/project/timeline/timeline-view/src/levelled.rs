//! An item's waveform at the level it plays at: its own gain and its fades,
//! with their shapes and curves; and where its sound is pinned.

use std::any::Any;
use std::sync::{Arc, Weak};

use arrangement_canvas::Wave;
use audio_item::warp::Warp;
use timeline_view_model::level::Level;

struct Levelled {
    wave: Arc<dyn Wave>,
    level: Level,
    pins: Vec<f64>,
}

/// Where the stretch markers of `warp` are heard in an item `length` long,
/// seconds into it, in order.
pub(crate) fn pins(warp: &Warp, length: f64) -> Vec<f64> {
    let mut pins: Vec<f64> = warp
        .markers
        .iter()
        .map(|marker| marker.position / warp.rate)
        .map(|into| warp.reversed.map_or(into, |length| length - into))
        .filter(|into| (0.0..=length).contains(into))
        .collect();
    pins.sort_by(f64::total_cmp);
    pins
}

/// `wave` as loud as `level` plays it, with `pins` on it.
pub(crate) fn levelled(wave: Arc<dyn Wave>, level: Level, pins: Vec<f64>) -> Arc<dyn Wave> {
    if level.is_plain() && pins.is_empty() {
        wave
    } else {
        Arc::new(Levelled { wave, level, pins })
    }
}

impl Wave for Levelled {
    fn key(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.wave.key(), self.level.key()).hash(&mut hasher);
        self.pins.iter().for_each(|pin| pin.to_bits().hash(&mut hasher));
        hasher.finish()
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
        for (n, column) in out.iter_mut().enumerate() {
            let middle = from + (n as f64 + 0.5) * step;
            *column = (*column * self.level.at(middle, self.wave.length()) as f32).min(1.0);
        }
        true
    }

    fn next_pass(&self, after: f64) -> Option<f64> {
        self.wave.next_pass(after)
    }

    fn pins(&self) -> &[f64] {
        &self.pins
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two seconds at half of full.
    struct Steady;

    impl Wave for Steady {
        fn key(&self) -> u64 {
            1
        }
        fn known_by_address(&self, _: &mut dyn FnMut(Weak<dyn Any + Send + Sync>)) {}
        fn length(&self) -> f64 {
            2.0
        }
        fn columns(&self, _: f64, _: f64, out: &mut [f32]) -> bool {
            out.fill(0.5);
            true
        }
    }

    #[test]
    fn a_waveform_is_drawn_at_its_gain_and_under_its_fades() {
        let louder = levelled(
            Arc::new(Steady),
            Level {
                gain: 1.5,
                ..Level::default()
            },
            Vec::new(),
        );
        let faded = levelled(
            Arc::new(Steady),
            Level {
                fade_in: item::Fade::linear(1.0),
                ..Level::default()
            },
            Vec::new(),
        );
        let mut out = [0.0; 4];
        assert!(louder.columns(0.0, 0.5, &mut out));
        assert_eq!(out, [0.75; 4]);
        assert!(faded.columns(0.0, 0.5, &mut out));
        assert_eq!(out, [0.125, 0.375, 0.5, 0.5]);
        assert_ne!(louder.key(), faded.key(), "drawn again when its level changes");
        assert_eq!(
            levelled(Arc::new(Steady), Level::default(), Vec::new()).key(),
            1,
            "nothing to do: the wave itself"
        );
    }

    #[test]
    fn a_pin_is_where_its_marker_is_heard() {
        let mut warp = Warp::straight(5.0, 0.5);
        warp.markers = vec![item::StretchMarker::new(0.5, 5.6), item::StretchMarker::new(9.0, 14.0)];
        assert_eq!(pins(&warp, 4.0), [1.0], "at the item's rate; past its end, none");
        warp.reversed = Some(4.0);
        assert_eq!(pins(&warp, 4.0), [3.0], "from its end, backwards");
        let pinned = levelled(Arc::new(Steady), Level::default(), vec![1.0]);
        assert_eq!(pinned.pins(), [1.0]);
        assert_ne!(pinned.key(), levelled(Arc::new(Steady), Level::default(), vec![1.5]).key());
    }
}
