//! Deterministic tests: the same run, every run (the style guide's
//! `testing/_index.md`, "Determinism"). Nothing here reads the real clock or
//! the real scheduler, so a test built on it cannot be flaky by timing:
//!
//! - [`ManualClock`]: a [`time::Clock`] that moves only when the test says.
//! - [`Executor`]: a single-threaded executor that polls ready tasks in an
//!   order chosen from the seed, with simulated time ([`Executor::sleep`]).
//! - [`Link`]: a one-way fake connection whose delay and loss come from the
//!   seed, timed on a [`ManualClock`].
//! - [`Journey`]: a person's first run, step by step, timed on a
//!   [`ManualClock`] and held to a [`Budget`] (`docs/onboarding/`).
//! - [`check`] and [`test!`]: run a test once per seed; `SEED=<n>` re-runs one
//!   case, `ITERATIONS=<n>` explores many, and a failure names its seed.
//!
//! Real threads (the audio thread, a sandboxed plug-in) are not run here: a
//! test drives them itself, calling `process` block by block.
//!
//! ```
//! use std::time::Duration;
//! use deterministic::{Executor, Seed};
//!
//! deterministic::check(8, |seed: Seed| {
//!     let executor = Executor::new(seed);
//!     let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
//!     for name in ["a", "b"] {
//!         let (executor2, log) = (executor.clone(), log.clone());
//!         executor.spawn(async move {
//!             executor2.sleep(Duration::from_millis(10)).await;
//!             log.borrow_mut().push(name);
//!         });
//!     }
//!     executor.advance_clock(Duration::from_millis(10));
//!     assert_eq!(log.borrow().len(), 2, "both woke, in the order seed {seed} chose");
//! });
//! ```

mod clock;
mod executor;
mod journey;
mod link;
mod seed;

pub use clock::ManualClock;
pub use executor::{Executor, Sleep, Task};
pub use journey::{Budget, Journey, Report, Step};
pub use link::{Conditions, Delay, Link, Loss, Sent};
pub use seed::{Rng, Seed, check, run_seeds, seeds};

#[cfg(test)]
mod tests;
