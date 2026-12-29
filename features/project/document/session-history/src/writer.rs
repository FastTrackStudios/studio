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
/// One that may be done again: refused, it's tried until it's done.
type Again = Box<dyn FnMut(&Store) -> StoreResult<()> + Send>;
/// Something to do with the file that no edit waits on.
type Aside = Box<dyn FnOnce(&Store) + Send>;

enum Job {
    /// A write, and what to call it if it fails.
    Write(Write, &'static str),
    /// One that's tried again with every later one until it's done.
    Again(Again, &'static str),
    /// Those refused, tried again now: first, whether the file is another
    /// from here on.
    Retry(Box<dyn FnOnce(&Store) -> bool + Send>),
    /// Told once every job before it is done.
    Flush(Sender<()>),
    /// Something else to do once they are.
    After(Box<dyn FnOnce() + Send>),
    Aside(Aside),
}

/// The history file, and the thread that writes it.
pub struct Writer {
    store: Arc<Store>,
    /// `None` only while dropping: the queue closed so the thread ends.
    jobs: Option<Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Why the last failed write failed, until a later one succeeds.
    failed: Arc<Mutex<Option<String>>>,
    /// Made elsewhere for the file, and not queued yet ([`Writer::aside`]).
    aside: Made,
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
            aside: Made::default(),
        }
    }

    /// Queue `write`, done after every write queued before it. A failure
    /// is logged as `what` (once while the same one goes on) and kept
    /// ([`Writer::failed`]).
    pub fn write(&self, what: &'static str, write: impl FnOnce(&Store) -> StoreResult<()> + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::Write(Box::new(write), what));
        }
        self.queue_aside();
    }

    /// Queue `write` as [`write`](Self::write) does. Refused (a full disk),
    /// it's tried again with each write after it, and by
    /// [`retry`](Self::retry), until it's done: nothing else has it.
    pub fn write_until_done(&self, what: &'static str, write: impl FnMut(&Store) -> StoreResult<()> + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::Again(Box::new(write), what));
        }
    }

    /// Try again what [`write_until_done`](Self::write_until_done) couldn't,
    /// once `opened` has looked at the file: true when it opened it again,
    /// and what an earlier write failed of says nothing any more.
    pub fn retry_in(&self, opened: impl FnOnce(&Store) -> bool + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::Retry(Box::new(opened)));
        }
    }

    /// Where something that takes a while to make elsewhere is put for the
    /// file: closing doesn't wait for it, nor do it.
    pub fn aside(&self) -> Made {
        self.aside.clone()
    }

    /// Queue what was put [`aside`](Self::aside), if it's made by now. Here,
    /// not where it's made: whoever has this has the session held, so
    /// nobody is reading the file as it's written.
    pub fn queue_aside(&self) {
        let made = self.aside.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let (Some(jobs), Some(made)) = (&self.jobs, made) {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::Aside(made));
        }
    }

    /// `then` on the writer's thread, after every write queued before it.
    pub fn after(&self, then: impl FnOnce() + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends when this writer drops: sending can't fail.
            let _ = jobs.send(Job::After(Box::new(then)));
        }
    }

    /// Run a save at this boundary in the append stream. Only the
    /// requester waits for its result. A failed append precludes a save.
    pub fn at_boundary<T: Send + 'static>(&self, save: impl FnOnce(StoreResult<&Store>) -> T + Send + 'static) -> Receiver<T> {
        let (reply, result) = channel();
        let store = self.store.clone();
        let failed = self.failed.clone();
        self.after(move || {
            let failure = failed.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let answer = match failure {
                Some(why) => Err(crate::store::StoreError::Unwritten(why)),
                None => Ok(&*store),
            };
            let _ = reply.send(save(answer));
        });
        result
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

/// What was made for the file elsewhere ([`Writer::aside`]).
#[derive(Clone, Default)]
pub struct Made(Arc<Mutex<Option<Aside>>>);

impl Made {
    /// `work` with the file, once somebody comes by to queue it.
    pub fn put(&self, work: impl FnOnce(&Store) + Send + 'static) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(work));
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
    // Why the last write that isn't tried again here failed: whoever asked
    // for it asks again.
    let mut last: Option<String> = None;
    let mut refused: Vec<(Again, &'static str)> = Vec::new();
    let say = |why: Option<String>, what: &'static str| {
        let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(why) = why.as_ref().filter(|why| failed.as_ref() != Some(why)) {
            tracing::error!(error = %why, what, "the history file wasn't written");
        }
        *failed = why;
    };
    for job in queue {
        let what = match job {
            Job::Write(write, what) => {
                last = write(store).err().map(|why| why.to_string());
                what
            }
            Job::Again(write, what) => {
                refused.push((write, what));
                what
            }
            Job::Retry(opened) => {
                if opened(store) {
                    last = None;
                }
                "what was refused before"
            }
            Job::After(then) => {
                then();
                continue;
            }
            Job::Aside(work) => {
                work(store);
                continue;
            }
            // The flusher may have stopped waiting: nobody to tell is fine.
            Job::Flush(done) => {
                let _ = done.send(());
                continue;
            }
        };
        // In the order they were asked for: the first refused stops the rest.
        let mut still = None;
        while let Some((write, _)) = refused.first_mut() {
            if let Err(why) = write(store) {
                still = Some(why.to_string());
                break;
            }
            drop(refused.remove(0));
        }
        say(still.or_else(|| last.clone()), what);
    }
}
