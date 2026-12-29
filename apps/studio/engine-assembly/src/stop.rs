//! What a window asked for and stops itself (an undo takes a best comp back
//! while it's still worked out), besides whoever cancels its job.

use std::sync::Arc;

use jobs::{Job, JobError, JobId, Jobs, JobsRef};

/// Whether what was asked for is no longer wanted: never, by default.
#[derive(Clone, Default)]
pub struct Stop(Option<Arc<dyn Fn() -> bool + Send + Sync>>);

impl Stop {
    #[must_use]
    pub fn when(unwanted: impl Fn() -> bool + Send + Sync + 'static) -> Stop {
        Stop(Some(Arc::new(unwanted)))
    }

    #[must_use]
    pub fn unwanted(&self) -> bool {
        self.0.as_ref().is_some_and(|unwanted| unwanted())
    }

    /// `jobs`, with each job asked to stop once this says so.
    pub(crate) fn among(&self, jobs: &JobsRef) -> JobsRef {
        match &self.0 {
            Some(unwanted) => Arc::new(Stopped {
                jobs: jobs.clone(),
                unwanted: unwanted.clone(),
            }),
            None => jobs.clone(),
        }
    }
}

struct Stopped {
    jobs: JobsRef,
    unwanted: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Jobs for Stopped {
    fn start(&self, label: String, total: u64, cancellable: bool) -> JobId {
        self.jobs.start(label, total, cancellable)
    }

    fn progress(&self, id: JobId, done: u64, total: u64) -> Result<(), JobError> {
        self.jobs.progress(id, done, total)
    }

    fn finish(&self, id: JobId) {
        self.jobs.finish(id);
    }

    fn is_cancelled(&self, id: JobId) -> bool {
        (self.unwanted)() || self.jobs.is_cancelled(id)
    }

    fn list(&self) -> Vec<Job> {
        self.jobs.list()
    }

    fn cancel(&self, id: JobId) -> Result<(), JobError> {
        self.jobs.cancel(id)
    }
}

#[test]
fn what_is_unwanted_stops_and_so_does_a_cancelled_job() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let board: JobsRef = Arc::new(job_board::EngineJobs::new());
    let unwanted = Arc::new(AtomicBool::new(false));
    let stop = Stop::when({
        let unwanted = unwanted.clone();
        move || unwanted.load(Ordering::Relaxed)
    });
    let jobs = stop.among(&board);
    let (one, other) = (jobs.start("One".into(), 2, true), jobs.start("Other".into(), 2, true));
    board.cancel(one).unwrap();
    assert!(jobs.is_cancelled(one) && !jobs.is_cancelled(other));
    unwanted.store(true, Ordering::Relaxed);
    assert!(jobs.is_cancelled(other) && !board.is_cancelled(other));
    assert!(!Stop::default().among(&board).is_cancelled(other), "never unwanted");
}
