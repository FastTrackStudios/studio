//! The `changes` contract's promises, as tests any [`Changes`] can run.
//!
//! A follower is checked through a [`Rig`]: the service, and a way to apply
//! a step to what it follows. The fake records into a log; the engine runs
//! an action on its document. Nothing sleeps.
//!
//! ```ignore
//! changes_conformance::suite!(Fake::new); // Fake::new() -> impl Rig
//! ```

use changes::{Applied, Changes};
use futures_util::{FutureExt, StreamExt};
use session::Author;

/// One follower under test, and a way to apply a step to what it follows.
pub trait Rig {
    type Changes: Changes;

    fn changes(&self) -> &Self::Changes;

    /// Apply one step by `by`, and return the names of the actions it ran
    /// (`contract.action`), in order.
    fn step(&mut self, by: Author) -> Vec<String>;
}

/// A follower starting now reads nothing; after two steps it reads both,
/// in order, each step one revision later than the one before.
pub fn a_follower_reads_each_step_after_its_revision<R: Rig>(mut rig: R) {
    let start = rig.changes().since(None);
    assert!(start.actions.is_empty() && !start.lost, "starting now reads nothing");
    let first = rig.step(Author::LOCAL);
    let second = rig.step(Author::LOCAL);
    let after = rig.changes().since(Some(start.next));
    assert!(!after.lost);
    let names: Vec<&str> = after.actions.iter().map(|a| a.name.as_str()).collect();
    let wanted: Vec<&str> = first.iter().chain(&second).map(String::as_str).collect();
    assert_eq!(names, wanted, "every action, in order");
    let revisions: Vec<u64> = after.actions.iter().map(|a| a.revision).collect();
    assert!(revisions.windows(2).all(|pair| pair[0] <= pair[1]), "revisions never go back");
    assert_eq!(after.actions.first().map(|a| a.revision), Some(start.next));
    assert_eq!(after.next, after.actions.last().map_or(start.next, |a| a.revision + 1));
    assert!(rig.changes().since(Some(after.next)).actions.is_empty(), "nothing after the latest");
}

/// Someone subscribed is told each action of a step as it's applied, with
/// who it was by, and nothing before.
pub fn a_subscriber_is_told_each_action_as_it_is_applied<R: Rig>(mut rig: R) {
    rig.step(Author::LOCAL);
    let mut applied = rig.changes().applied();
    assert!(applied.next().now_or_never().is_none(), "nothing from before it subscribed");
    let names = rig.step(Author::LOCAL);
    let told: Vec<Applied> = (0..names.len())
        .map(|_| applied.next().now_or_never().flatten().expect("told without waiting"))
        .collect();
    assert_eq!(told.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), names);
    assert!(told.iter().all(|a| a.by == Author::LOCAL));
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The changes contract's promises (`changes-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_follower_reads_each_step_after_its_revision() {
                $crate::a_follower_reads_each_step_after_its_revision($new());
            }

            #[test]
            fn a_subscriber_is_told_each_action_as_it_is_applied() {
                $crate::a_subscriber_is_told_each_action_as_it_is_applied($new());
            }
        }
    };
}
