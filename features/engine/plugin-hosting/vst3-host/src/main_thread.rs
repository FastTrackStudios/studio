//! A thread the host owns, where every main-thread call to a plug-in is
//! made: a job is a closure over the thread's own state (which may hold
//! objects that must stay on it), and its answer comes back to the caller.
//! Started idling, it also runs a chore between jobs, at least so often
//! (an open editor's timers and file descriptors). Adopted by a main loop
//! (macOS: AppKit's thread, where a plug-in's view must be), it's that
//! loop's thread instead, its jobs run whenever the loop steps it.

use std::{sync::mpsc, time::Duration};

use plugin_host::{MainLoop, Waker};

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

/// The thread, by its queue of jobs. Dropping the last handle ends it,
/// dropping its state there.
pub struct MainThread<S> {
    jobs: mpsc::Sender<Job<S>>,
    /// Wakes the main loop that adopted it, to run a job at once.
    wake: Option<Waker>,
}

impl<S: Default + 'static> MainThread<S> {
    /// A thread called `name`, its state made on it.
    pub fn start(name: &str) -> MainThread<S> {
        let (jobs, queue) = mpsc::channel::<Job<S>>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut state = S::default();
                for job in queue {
                    job(&mut state);
                }
            })
            .expect("a thread for the host");
        MainThread { jobs, wake: None }
    }

    /// A thread called `name` that also runs `idle` after each job, and
    /// whenever `every` passes with none.
    pub fn start_idling(name: &str, every: Duration, mut idle: impl FnMut(&mut S) + Send + 'static) -> MainThread<S> {
        let (jobs, queue) = mpsc::channel::<Job<S>>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut state = S::default();
                loop {
                    match queue.recv_timeout(every) {
                        Ok(job) => job(&mut state),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    idle(&mut state);
                }
            })
            .expect("a thread for the host");
        MainThread { jobs, wake: None }
    }

    /// The thread a main loop steps: its state made there, and at each
    /// step the jobs waiting run, each followed by `idle` (once with none),
    /// until the last handle goes. As an idling thread, a job asked after
    /// another finds the chore done between them. Never called from that
    /// loop's thread (a call would wait for itself).
    pub fn adopted(main_loop: &dyn MainLoop, mut idle: impl FnMut(&mut S) + Send + 'static) -> MainThread<S> {
        let (jobs, queue) = mpsc::channel::<Job<S>>();
        let wake = main_loop.adopt(Box::new(move || {
            let mut state = S::default();
            Box::new(move || {
                let mut ran = false;
                loop {
                    match queue.try_recv() {
                        Ok(job) => {
                            job(&mut state);
                            idle(&mut state);
                            ran = true;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => return false,
                    }
                }
                if !ran {
                    idle(&mut state);
                }
                true
            })
        }));
        MainThread { jobs, wake: Some(wake) }
    }

    /// Run `job` on the thread and wait for what it gives.
    pub fn call<R: Send + 'static>(&self, job: impl FnOnce(&mut S) -> R + Send + 'static) -> R {
        let (answer, answered) = mpsc::sync_channel(1);
        self.jobs
            .send(Box::new(move |state| {
                // The caller waits on the other end; it's there.
                let _ = answer.send(job(state));
            }))
            .expect("the host's thread lives as long as the host");
        if let Some(wake) = &self.wake {
            wake();
        }
        answered.recv().expect("a job always answers (a panic in one would end the thread)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_run_in_order_on_one_thread_with_its_state() {
        let thread: MainThread<Vec<u32>> = MainThread::start("test");
        let here = std::thread::current().id();
        let there = thread.call(move |state| {
            state.push(1);
            std::thread::current().id()
        });
        assert_ne!(here, there);
        thread.call(|state| state.push(2));
        assert_eq!(thread.call(|state| state.clone()), [1, 2]);
        assert_eq!(thread.call(|_| std::thread::current().id()), there);
    }

    #[test]
    fn an_idling_thread_runs_its_chore_with_no_jobs_too() {
        let (ran, runs) = mpsc::channel();
        let thread: MainThread<u32> = MainThread::start_idling("test", Duration::from_millis(1), move |count| {
            *count += 1;
            let _ = ran.send(*count);
        });
        // Two chores came with no job asked for.
        assert_eq!(runs.recv().unwrap(), 1);
        assert_eq!(runs.recv().unwrap(), 2);
        assert!(thread.call(|count| *count) >= 2);
    }

    /// A main loop stepped by hand: what it adopted, made on the first step.
    #[derive(Default)]
    struct SteppedByHand {
        work: std::sync::Mutex<Option<plugin_host::MainThreadWork>>,
    }

    impl MainLoop for SteppedByHand {
        fn adopt(&self, work: plugin_host::MainThreadWork) -> Waker {
            *self.work.lock().unwrap() = Some(work);
            Box::new(|| {})
        }
    }

    #[test]
    fn an_adopted_thread_runs_its_chore_after_each_job_as_an_idling_one_does() {
        let main_loop = SteppedByHand::default();
        let thread: MainThread<Vec<&str>> = MainThread::adopted(&main_loop, |done: &mut Vec<&str>| done.push("chore"));
        let mut step = main_loop.work.lock().unwrap().take().unwrap()();
        // Two jobs waiting for one step: the second finds the chore done
        // after the first (the host's editors tended between two calls).
        thread.jobs.send(Box::new(|done| done.push("first"))).unwrap();
        thread.jobs.send(Box::new(|done| done.push("second"))).unwrap();
        assert!(step());
        let (answer, answered) = mpsc::channel();
        thread.jobs.send(Box::new(move |done| answer.send(done.clone()).unwrap())).unwrap();
        assert!(step());
        assert_eq!(answered.recv().unwrap(), ["first", "chore", "second", "chore"]);
        // A step with no job still runs it.
        assert!(step());
        let (answer, answered) = mpsc::channel();
        thread.jobs.send(Box::new(move |done| answer.send(done.len()).unwrap())).unwrap();
        assert!(step());
        assert_eq!(answered.recv().unwrap(), 6, "the reading job's chore, then the empty step's");
        drop(thread);
        assert!(!step(), "the last handle gone, the loop lets it go");
    }
}
