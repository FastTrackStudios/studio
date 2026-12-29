//! What a window asked for and stops itself (an undo takes a best comp back
//! while it's still worked out), besides whoever cancels its job.

use std::sync::Arc;

use jobs::{Job, JobError, JobId, Jobs, JobsRef};

/// Whether what was asked for is no longer wanted: never, by default.
#[derive(Clone, Default)]
pub struct Stop {
    unwanted: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    began: Option<Arc<dyn Fn(JobId) + Send + Sync>>,
    quietly: bool,
}

impl Stop {
    #[must_use]
    pub fn when(unwanted: impl Fn() -> bool + Send + Sync + 'static) -> Stop {
        Stop {
            unwanted: Some(Arc::new(unwanted)),
            ..Stop::default()
        }
    }

    /// `began` is told of each job as it starts.
    #[must_use]
    pub fn telling(self, began: impl Fn(JobId) + Send + Sync + 'static) -> Stop {
        Stop {
            began: Some(Arc::new(began)),
            ..self
        }
    }

    /// Nobody asked for it: its jobs aren't on the board.
    #[must_use]
    pub fn quietly(self) -> Stop {
        Stop { quietly: true, ..self }
    }

    #[must_use]
    pub fn unwanted(&self) -> bool {
        self.unwanted.as_ref().is_some_and(|unwanted| unwanted())
    }

    /// `jobs`, with each job asked to stop once this says so.
    #[must_use]
    pub fn among(&self, jobs: &JobsRef) -> JobsRef {
        Arc::new(Stopped {
            jobs: jobs.clone(),
            stop: self.clone(),
        })
    }
}

struct Stopped {
    jobs: JobsRef,
    stop: Stop,
}

/// What a job that isn't on the board has for a number.
const UNLISTED: JobId = JobId(u64::MAX);

impl Jobs for Stopped {
    fn start(&self, label: String, total: u64, cancellable: bool) -> JobId {
        if self.stop.quietly {
            return UNLISTED;
        }
        let id = self.jobs.start(label, total, cancellable);
        if let Some(began) = &self.stop.began {
            began(id);
        }
        id
    }

    fn progress(&self, id: JobId, done: u64, total: u64) -> Result<(), JobError> {
        if id == UNLISTED {
            return Ok(());
        }
        self.jobs.progress(id, done, total)
    }

    fn finish(&self, id: JobId) {
        if id != UNLISTED {
            self.jobs.finish(id);
        }
    }

    fn is_cancelled(&self, id: JobId) -> bool {
        self.stop.unwanted() || self.jobs.is_cancelled(id)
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

#[test]
fn it_says_which_job_it_started_and_a_quiet_one_is_on_no_board() {
    use std::sync::Mutex;
    let board: JobsRef = Arc::new(job_board::EngineJobs::new());
    let told = Arc::new(Mutex::new(Vec::new()));
    let telling = Stop::default().telling({
        let told = told.clone();
        move |id| told.lock().unwrap().push(id)
    });
    let one = telling.among(&board).start("One".into(), 2, true);
    assert_eq!(*told.lock().unwrap(), [one]);

    let quiet = Stop::when(|| true).quietly().among(&board);
    let other = quiet.start("Other".into(), 2, true);
    quiet.progress(other, 1, 2).unwrap();
    assert!(quiet.is_cancelled(other), "it stops all the same");
    quiet.finish(other);
    assert_eq!(board.list().iter().map(|job| job.id).collect::<Vec<_>>(), [one]);
}
