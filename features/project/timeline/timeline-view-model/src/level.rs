//! How loud an item's gain and fades make each moment of it: what its
//! waveform is drawn at.

use item::Fade;

/// An item's own gain and its fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub gain: f64,
    pub fade_in: Fade,
    pub fade_out: Fade,
}

impl Default for Level {
    fn default() -> Level {
        Level {
            gain: 1.0,
            fade_in: Fade::NONE,
            fade_out: Fade::NONE,
        }
    }
}

impl Level {
    /// `item`'s, `gain` its own (1 when its kind has none).
    #[must_use]
    pub fn of(item: &item::Item, gain: Option<f64>) -> Level {
        Level {
            gain: gain.unwrap_or(1.0),
            fade_in: item.fade_in,
            fade_out: item.fade_out,
        }
    }

    /// Whether it leaves the sound as it is.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.gain == 1.0 && self.fade_in.seconds <= 0.0 && self.fade_out.seconds <= 0.0
    }

    /// The level `at` seconds into an item `length` long, as it's played
    /// (`item::fade_level_placed`: a fade out's curve bends the other way).
    #[must_use]
    pub fn at(&self, at: f64, length: f64) -> f64 {
        let into = if self.fade_in.seconds > 0.0 {
            self.fade_in.shape.bent(at / self.fade_in.seconds, self.fade_in.curve)
        } else {
            1.0
        };
        let out = if self.fade_out.seconds > 0.0 {
            self.fade_out
                .shape
                .bent((length - at) / self.fade_out.seconds, -self.fade_out.curve)
        } else {
            1.0
        };
        self.gain * into * out
    }

    /// What it is, as numbers: the same when it sounds the same.
    #[must_use]
    pub fn key(&self) -> [u64; 7] {
        let fade = |fade: Fade| [fade.seconds, fade.shape.to_reaper(), fade.curve].map(f64::to_bits);
        let ([a, b, c], [d, e, f]) = (fade(self.fade_in), fade(self.fade_out));
        [self.gain.to_bits(), a, b, c, d, e, f]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use item::FadeShape;

    #[test]
    fn a_level_is_the_gain_and_both_fades_as_they_sound() {
        let level = Level {
            gain: 0.5,
            fade_in: Fade::linear(1.0),
            fade_out: Fade {
                seconds: 2.0,
                shape: FadeShape::Linear,
                curve: 1.0,
            },
        };
        assert_eq!(level.at(0.5, 10.0), 0.25);
        assert_eq!(level.at(5.0, 10.0), 0.5);
        assert!(level.at(9.0, 10.0) > 0.25, "a fade out's curve above 0 holds it up");
        assert!(Level::default().is_plain() && !level.is_plain());
    }
}
