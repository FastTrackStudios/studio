//! Samples no sound has.
//!
//! A filter, a feedback path or a recurrent network keeps what it hears: one
//! sample that isn't a number, or is infinite, stays in it for good. So an
//! effect that keeps what it hears takes its input through [`playable`].

/// The largest sample taken for sound: 60 dB over full scale. Louder than
/// any sound, and small enough that a tail with it in still dies away.
pub const LOUDEST: f32 = 1_000.0;

/// `sample`, or silence in its place when it isn't a number, is infinite or
/// is larger than [`LOUDEST`]. A sound comes through bit for bit. No branch:
/// a loop over a block of these is done several samples at a time.
#[inline]
#[must_use]
pub fn playable(sample: f32) -> f32 {
    // Not a number is never at most anything.
    if sample.abs() <= LOUDEST { sample } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::{LOUDEST, playable};

    #[test]
    fn a_sound_comes_through_bit_for_bit() {
        let sounds = [0.0, -0.0, f32::MIN_POSITIVE, 1.0e-42, 0.1, -0.7, 1.0, -31.6, LOUDEST, -LOUDEST];
        for sound in sounds {
            assert_eq!(playable(sound).to_bits(), sound.to_bits(), "{sound}");
        }
    }

    #[test]
    fn what_no_sound_has_is_silence() {
        for broken in [
            f32::NAN,
            -f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
            LOUDEST.next_up(),
        ] {
            assert_eq!(playable(broken).to_bits(), 0.0_f32.to_bits(), "{broken}");
        }
    }
}
