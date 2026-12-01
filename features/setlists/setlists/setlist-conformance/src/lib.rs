//! TODO: which contract's promises these are. Every implementation of it,
//! fakes included, runs them: `<name>::suite!(<a way to make one>)` in a test.

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {};
}
