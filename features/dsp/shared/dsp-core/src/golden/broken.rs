//! An effect plays on after a sample no sound has.

/// The samples no sound has: not a number, infinite, and as large as an
/// `f32` goes.
pub const BROKEN: [f32; 5] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN];

/// How many frames an effect is given at a time.
pub const FRAMES: usize = 512;

const RATE: f32 = 48_000.0;
/// Blocks played before the broken sample, and in each loudness after it.
const BEFORE: usize = 48;
const WINDOW: usize = 24;

/// The [`BROKEN`] samples that stop an effect for good: played a tone with
/// one in it, it doesn't sound as it does without, within a decibel, from
/// `seconds` after it. Empty for an effect that plays on.
///
/// `new` makes the effect as what it does with a block of [`FRAMES`] frames
/// at 48 kHz: takes what goes in, and gives what came out.
#[must_use]
pub fn stopped_by_a_broken_sample<Play: FnMut(&[f32]) -> Vec<f32>>(new: impl Fn() -> Play, seconds: f32) -> Vec<f32> {
    let after = (seconds * RATE) as usize / FRAMES + 1;
    let clean = loudness(&mut new(), None, after);
    BROKEN
        .into_iter()
        .filter(|broken| {
            let heard = loudness(&mut new(), Some(*broken), after);
            // Not a number, in either, is never within a decibel.
            !clean
                .iter()
                .zip(&heard)
                .all(|(clean, heard)| (clean - heard).abs() <= 0.12 * clean.max(1.0e-4))
        })
        .collect()
}

/// How loud `play` is over each of four quarters of a second, from `after`
/// blocks past the broken sample.
fn loudness(play: &mut impl FnMut(&[f32]) -> Vec<f32>, broken: Option<f32>, after: usize) -> [f32; 4] {
    let mut power = |n: usize| {
        let mut sound: Vec<f32> = (n * FRAMES..(n + 1) * FRAMES)
            .map(|k| 0.5 * (k as f32 / RATE * 220.0 * core::f32::consts::TAU).sin())
            .collect();
        if let Some(broken) = broken
            && n == BEFORE
        {
            sound[17] = broken;
        }
        let out = play(&sound);
        out.iter().map(|sample| sample * sample).sum::<f32>() / out.len() as f32
    };
    for n in 0..BEFORE + after {
        let _ = power(n);
    }
    core::array::from_fn(|quarter| {
        let first = BEFORE + after + quarter * WINDOW;
        ((first..first + WINDOW).map(&mut power).sum::<f32>() / WINDOW as f32).sqrt()
    })
}

#[cfg(test)]
mod tests {
    use super::stopped_by_a_broken_sample;

    /// A one-pole filter, taking its input as it is or through `playable`.
    fn filter(take: fn(f32) -> f32) -> impl FnMut(&[f32]) -> Vec<f32> {
        let mut held = 0.0_f32;
        move |sound| {
            let step = |sample: &f32| {
                held += 0.2 * (take(*sample) - held);
                held
            };
            sound.iter().map(step).collect()
        }
    }

    #[test]
    fn a_filter_is_stopped_unless_it_takes_only_what_is_playable() {
        assert_eq!(
            stopped_by_a_broken_sample(|| filter(|sample| sample), 0.25).len(),
            3,
            "not a number and the infinities"
        );
        assert!(stopped_by_a_broken_sample(|| filter(crate::playable), 0.25).is_empty());
    }
}
