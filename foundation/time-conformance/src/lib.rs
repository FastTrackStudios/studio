//! What every [`time::Clock`] promises. Each implementation runs these,
//! fakes included, with `time_conformance::suite!(<a way to make one>)` in a
//! test, so no implementation can drift from the others.

use time::{Clock, Seconds};

/// A clock starts at zero or later, and never goes backwards.
pub fn a_clock_never_goes_backwards<C: Clock>(new: impl Fn() -> C) {
    let clock = new();
    let first = clock.elapsed();
    assert!(first >= Seconds(0.0), "a clock starts at zero or later, not {first:?}");
    let mut last = first;
    for _ in 0..1_000 {
        let now = clock.elapsed();
        assert!(now >= last, "a clock never goes backwards: {now:?} after {last:?}");
        last = now;
    }
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Clock`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The clock's promises (`time-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_clock_never_goes_backwards() {
                $crate::a_clock_never_goes_backwards($new);
            }
        }
    };
}

#[cfg(test)]
mod tests;
