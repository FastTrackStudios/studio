//! A level or a mix that is turned while sound goes through it: it glides to
//! where it's set, where a step would click.

/// The time it takes most of the way, seconds.
const SECONDS: f64 = 0.004;
/// Nearer than this, it's there.
const THERE: f64 = 1e-5;

/// One value, gliding. The first it's told it starts at, so a setting that
/// never moves is played exactly.
#[derive(Debug, Clone, Copy)]
pub struct Glide {
    now: f64,
    /// How far it goes in a sample, of what is left.
    step: f64,
    started: bool,
}

impl Glide {
    /// For sound at `rate` Hz.
    #[must_use]
    pub fn new(rate: f64) -> Glide {
        Glide {
            now: 0.0,
            step: (1.0 / (SECONDS * rate.max(1.0))).min(1.0),
            started: false,
        }
    }

    /// The value for the next sample, on its way to `target`. Real-time safe.
    #[inline]
    pub fn next(&mut self, target: f64) -> f64 {
        if self.now != target {
            let left = target - self.now;
            // Not a number, there or just begun: `target` as it is.
            if self.started && left.abs() > THERE {
                self.now += left * self.step;
            } else {
                self.now = target;
            }
        }
        self.started = true;
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_where_it_is_told_and_glides_from_there() {
        let mut glide = Glide::new(48_000.0);
        assert_eq!(glide.next(0.5), 0.5);
        let mut before = 0.5;
        for _ in 0..48_000 / 10 {
            let now = glide.next(1.0);
            assert!((0.0..0.01).contains(&(now - before)), "no step: {before} to {now}");
            before = now;
        }
        assert_eq!(before, 1.0, "there, exactly");
    }
}
