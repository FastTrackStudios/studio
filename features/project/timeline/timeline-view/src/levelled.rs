//! An item's waveform at the level it plays at: its own gain and its fades,
//! with their shapes and curves.

use std::sync::Arc;

use arrangement_canvas::Wave;
use timeline_view_model::level::Level;

struct Levelled {
    wave: Arc<dyn Wave>,
    level: Level,
}

/// `wave` as loud as `level` plays it.
pub(crate) fn levelled(wave: Arc<dyn Wave>, level: Level) -> Arc<dyn Wave> {
    if level.is_plain() {
        wave
    } else {
        Arc::new(Levelled { wave, level })
    }
}

impl Wave for Levelled {
    fn key(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.wave.key(), self.level.key()).hash(&mut hasher);
        hasher.finish()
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
        );
        let faded = levelled(
            Arc::new(Steady),
            Level {
                fade_in: item::Fade::linear(1.0),
                ..Level::default()
            },
        );
        let mut out = [0.0; 4];
        assert!(louder.columns(0.0, 0.5, &mut out));
        assert_eq!(out, [0.75; 4]);
        assert!(faded.columns(0.0, 0.5, &mut out));
        assert_eq!(out, [0.125, 0.375, 0.5, 0.5]);
        assert_ne!(louder.key(), faded.key(), "drawn again when its level changes");
        assert_eq!(
            levelled(Arc::new(Steady), Level::default()).key(),
            1,
            "nothing to do: the wave itself"
        );
    }
}
