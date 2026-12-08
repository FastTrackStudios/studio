//! The jobs contract's promises, as tests any [`Jobs`] can run. Every
//! implementation, fakes included, runs them with one line in a test file:
//!
//! ```ignore
//! jobs_conformance::suite!(Engine::new); // Engine::new() -> impl Jobs
//! ```

use jobs::{JobError, JobId, Jobs};

fn ids(jobs: &impl Jobs) -> Vec<JobId> {
    jobs.list().iter().map(|job| job.id).collect()
}

/// A job started is listed, with its label, its progress and whether it
/// can stop, until it finishes.
pub fn started_work_is_listed_until_it_finishes<J: Jobs>(new: impl Fn() -> J) {
    let jobs = new();
    assert!(jobs.list().is_empty(), "a new engine has no work going on");
    let render = jobs.start("Rendering the mix".into(), 100, true);
    let open = jobs.start("Opening the song".into(), 0, false);
    assert_eq!(ids(&jobs), [render, open], "oldest first");
    jobs.progress(render, 40, 100).expect("a running job moves on");
    let listed = jobs.list();
    assert_eq!(
        (listed[0].label.as_str(), listed[0].done, listed[0].total, listed[0].cancellable),
        ("Rendering the mix", 40, 100, true)
    );
    assert!(!listed[1].cancellable);
    jobs.finish(render);
    assert_eq!(ids(&jobs), [open]);
}

/// No id is used again for another job.
pub fn ids_are_never_used_again<J: Jobs>(new: impl Fn() -> J) {
    let jobs = new();
    let first = jobs.start("One".into(), 1, true);
    jobs.finish(first);
    let second = jobs.start("Two".into(), 1, true);
    assert_ne!(first, second);
}

/// Cancelling work that can stop marks it, and it stays listed until the
/// work finishes; the work sees it.
pub fn cancel_asks_work_that_can_stop_to_stop<J: Jobs>(new: impl Fn() -> J) {
    let jobs = new();
    let render = jobs.start("Rendering the mix".into(), 10, true);
    assert!(!jobs.is_cancelled(render));
    jobs.cancel(render).expect("cancellable work can be asked to stop");
    assert!(jobs.is_cancelled(render));
    assert!(jobs.list()[0].cancelled, "listed, marked, until the work notices");
    jobs.finish(render);
    assert!(jobs.list().is_empty());
}

/// Work that can't stop part way, and work that isn't running, are refused.
pub fn cancel_is_refused_for_work_that_cant_stop_or_isnt_running<J: Jobs>(new: impl Fn() -> J) {
    let jobs = new();
    let open = jobs.start("Opening the song".into(), 0, false);
    assert_eq!(jobs.cancel(open), Err(JobError::NotCancellable { id: open }));
    jobs.finish(open);
    assert_eq!(jobs.cancel(open), Err(JobError::NotRunning { id: open }));
    assert_eq!(jobs.progress(open, 1, 1), Err(JobError::NotRunning { id: open }));
    assert!(!jobs.is_cancelled(open));
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The jobs contract's promises (`jobs-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn started_work_is_listed_until_it_finishes() {
                $crate::started_work_is_listed_until_it_finishes($new);
            }

            #[test]
            fn ids_are_never_used_again() {
                $crate::ids_are_never_used_again($new);
            }

            #[test]
            fn cancel_asks_work_that_can_stop_to_stop() {
                $crate::cancel_asks_work_that_can_stop_to_stop($new);
            }

            #[test]
            fn cancel_is_refused_for_work_that_cant_stop_or_isnt_running() {
                $crate::cancel_is_refused_for_work_that_cant_stop_or_isnt_running($new);
            }
        }
    };
}
