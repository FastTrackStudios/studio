//! Pages fitted on threads of their own: a frame that meets a page with no
//! fit holding its size asks for one and draws the nearest it has (its
//! numbers carried past their span: a page is linear in its size, so it's
//! nearly always right) until the exact one comes back. No frame waits on a
//! page laid out and recorded six times.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

use crate::model::Lanes;

/// What a page's values are at any inputs.
#[derive(Clone)]
pub(crate) enum ValuesOf {
    /// The same at every size (a row's ground).
    Fixed(theme::pages::Values),
    /// A head's: what stands by its height, at that height.
    Head(crate::model::Head),
    /// An item's: its fades from the inputs, and its name a stand-in when
    /// items alike share the fit.
    Item { values: theme::pages::Values, stand_in: bool },
}

impl ValuesOf {
    pub(crate) fn at(&self, x: &[f64; 4]) -> theme::pages::Values {
        match self {
            ValuesOf::Fixed(values) => values.clone(),
            ValuesOf::Head(head) => head.values_at(x[1]),
            ValuesOf::Item { values, stand_in } => {
                let values = values.clone().num("item.fade_in", x[2]).num("item.fade_out", x[3]);
                if *stand_in {
                    values.text("item.name", crate::paint::STAND_IN)
                } else {
                    values
                }
            }
        }
    }
}

/// A page to fit: by its key, over spans holding its inputs.
pub(crate) struct Job {
    /// Which look's pages it was asked under ([`crate::paint`]'s count of
    /// looks): a fit made for a look since left is dropped.
    pub pages: u64,
    pub key: (u64, &'static str),
    pub page: &'static str,
    pub spans: [(f64, f64); 4],
    pub inputs: [f64; 4],
    pub values: ValuesOf,
    pub lanes: Arc<Lanes>,
}

/// A page fitted (or found not to fit around its inputs).
pub(crate) struct Done {
    pub pages: u64,
    pub key: (u64, &'static str),
    /// The spans it was asked over (what a failure is remembered by).
    pub asked: [(f64, f64); 4],
    pub fit: Option<crate::paint::Fit>,
    /// How many fits it tried.
    pub tries: usize,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    stop: bool,
}

/// The threads that fit pages, and what they've finished.
pub struct Fitters {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    done: mpsc::Receiver<Done>,
    threads: Vec<JoinHandle<()>>,
}

impl Fitters {
    #[must_use]
    pub fn new(threads: usize) -> Fitters {
        let queue: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let (send, done) = mpsc::channel();
        let threads = (0..threads.max(1))
            .map(|n| {
                let (queue, send) = (queue.clone(), send.clone());
                std::thread::Builder::new()
                    .name(format!("fits-{n}"))
                    .spawn(move || work(&queue, &send))
                    .expect("a thread to fit pages")
            })
            .collect();
        Fitters { queue, done, threads }
    }

    /// Threads that never come back: every page asked for stays unfitted.
    #[cfg(test)]
    pub(crate) fn stuck() -> Fitters {
        Fitters {
            queue: Arc::default(),
            done: mpsc::channel().1,
            threads: Vec::new(),
        }
    }

    pub(crate) fn ask(&self, job: Job) {
        let (lock, wake) = &*self.queue;
        lock.lock().unwrap_or_else(PoisonError::into_inner).jobs.push_back(job);
        wake.notify_one();
    }

    pub(crate) fn finished(&self) -> Vec<Done> {
        self.done.try_iter().collect()
    }
}

impl Drop for Fitters {
    fn drop(&mut self) {
        let (lock, wake) = &*self.queue;
        lock.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        wake.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn work(queue: &(Mutex<Queue>, Condvar), send: &mpsc::Sender<Done>) {
    loop {
        let job = {
            let (lock, wake) = queue;
            let mut queue = lock.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if queue.stop {
                    return;
                }
                // The newest first: what's in view now, before what a flick
                // has already gone past.
                if let Some(job) = queue.jobs.pop_back() {
                    break job;
                }
                queue = wake.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let mut tries = 0;
        let fit = crate::paint::search(&job.lanes, job.page, &|x| job.values.at(x), job.spans, &job.inputs, &mut tries);
        if send
            .send(Done {
                pages: job.pages,
                key: job.key,
                asked: job.spans,
                fit,
                tries,
            })
            .is_err()
        {
            return;
        }
    }
}
