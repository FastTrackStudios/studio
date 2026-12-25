//! The history file written on a thread of its own.
//!
//! A step's changes are appended as it's made, and the session folder may be
//! on a slow disk: a network or FUSE drive (Drive) took seconds a write, and
//! the window that made the step waited for each. So every write is queued
//! here and done in order on the writer's thread; whoever edits goes on at
//! once. Reading waits for what's queued first ([`Writer::store`]), so a
//! read always sees every write asked before it.

use std::sync::{
    Arc, Mutex, PoisonError,
    mpsc::{Receiver, Sender, channel},
};

use crate::store::{Store, StoreResult};

/// One write, done on the writer's thread.
type Write = Box<dyn FnOnce(&Store) -> StoreResult<()> + Send>;

enum Job {
    /// A write, and what to call it if it fails.
    Write(Write, &'static str),
    /// Told once every job before it is done.
    Flush(Sender<()>),
    /// Something else to do once they are.
    After(Box<dyn FnOnce() + Send>),
}

/// The history file, and the thread that writes it.
pub struct Writer {
    store: Arc<Store>,
    /// `None` only while dropping: the queue closed so the thread ends.
    jobs: Option<Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Why the last failed write failed, until a later one succeeds.
    failed: Arc<Mutex<Option<String>>>,
}

impl Writer {
    /// `store`, written from now on by a thread of its own.
    pub fn new(store: Store) -> Writer {
        let store = Arc::new(store);
        let failed = Arc::new(Mutex::new(None));
        let (jobs, queue) = channel();
        let thread = std::thread::Builder::new()
            .name("session-history".into())
            .spawn({
                let (store, failed) = (store.clone(), failed.clone());
                move || write_all(&store, &queue, &failed)
            })
            .expect("a thread for the history file starts");
        Writer {
            store,
            jobs: Some(jobs),
            thread: Some(thread),
            failed,
        }
    }

    /// Queue `write`, done after every write queued before it. A failure
    /// is logged as `what` and kept ([`Writer::failed`]).
    pub fn write(&self, what: &'static str, write: impl FnOnce(&Store) -> StoreResult<()> + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::Write(Box::new(write), what));
        }
    }

    /// `then` on the writer's thread, after every write queued before it.
    pub fn after(&self, then: impl FnOnce() + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::After(Box::new(then)));
        }
    }

    /// The store, once every queued write is done: to read it, or to write
    /// something whose result is needed now (a save point).
    pub fn store(&self) -> &Store {
        self.flush();
        &self.store
    }

    /// Wait until every queued write is done.
    pub fn flush(&self) {
        let Some(jobs) = &self.jobs else { return };
        let (done, wait) = channel();
        if jobs.send(Job::Flush(done)).is_ok() {
            // An error means the thread ended (it panicked): nothing to wait for.
            let _ = wait.recv();
        }
    }

    /// Why the last write failed, if none has succeeded since.
    pub fn failed(&self) -> Option<String> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Writer {
    /// Every queued write done before the file closes.
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            // A panic on the thread was logged where it happened.
            let _ = thread.join();
        }
    }
}

/// The writer's thread: each job in order, until the queue closes.
fn write_all(store: &Store, queue: &Receiver<Job>, failed: &Mutex<Option<String>>) {
    for job in queue {
        match job {
            Job::Write(write, what) => {
                let result = write(store);
                let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
                match result {
                    Ok(()) => *failed = None,
                    Err(why) => {
                        tracing::error!(error = %why, what, "the history file wasn't written");
                        *failed = Some(why.to_string());
                    }
                }
            }
            Job::After(then) => then(),
            // The flusher may have stopped waiting: nobody to tell is fine.
            Job::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}
