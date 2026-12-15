//! A thread the host owns, where every main-thread call to a plug-in is
//! made: a job is a closure over the thread's own state (which may hold
//! objects that must stay on it), and its answer comes back to the caller.

use std::sync::mpsc;

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

/// The thread, by its queue of jobs. Dropping the last handle ends it,
/// dropping its state there.
pub struct MainThread<S> {
    jobs: mpsc::Sender<Job<S>>,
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
        MainThread { jobs }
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
}
