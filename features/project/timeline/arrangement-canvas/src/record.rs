//! Chunks of rows recorded on threads of their own (a browser's raster
//! workers): the frame asks for the chunks it wants, nearest the view
//! first, and draws those that have come back; what hasn't stands in from
//! the zoom before or the overview. No frame waits on a recording.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

use crate::model::{Camera, Lanes};
use crate::paint::{Painted, Painter, Recorded};

/// A chunk's place: its row, whether the row's lanes are folded, and which
/// chunk across.
pub(crate) type ChunkKey = (usize, bool, i64);

/// Which chunks a chunk belongs with: the list of items (a number of its
/// own, never used again) and the zoom they're recorded at.
pub(crate) type SetId = (u64, u64);

/// A chunk to record.
#[derive(Clone)]
pub(crate) struct Job {
    pub set: SetId,
    pub key: ChunkKey,
    pub lanes: Arc<Lanes>,
    pub zoom: f64,
    /// The row's height and share as it's drawn now.
    pub height: f64,
    pub share: f64,
    pub camera: Camera,
}

/// A chunk recorded.
pub(crate) struct Done {
    pub set: SetId,
    pub key: ChunkKey,
    pub recorded: Recorded,
    pub height: f64,
    pub whole: bool,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// Jobs a thread has taken and not finished.
    running: HashSet<(SetId, ChunkKey)>,
    stop: bool,
}

/// The threads that record chunks, and what they've finished.
pub struct Recorders {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    done: mpsc::Receiver<Done>,
    threads: Vec<JoinHandle<()>>,
}

impl Recorders {
    /// `threads` threads, each with a painter of its own; `encode` readies
    /// each recording for the renderer on the thread that made it (vello's
    /// encoding, `anyrender_vello::encode_shared`), so the frame that first
    /// draws it doesn't.
    #[must_use]
    pub fn new(threads: usize, encode: fn(&Recorded)) -> Recorders {
        let queue: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let (send, done) = mpsc::channel();
        let threads = (0..threads.max(1))
            .map(|n| {
                let (queue, send) = (queue.clone(), send.clone());
                std::thread::Builder::new()
                    .name(format!("chunks-{n}"))
                    .spawn(move || record(&queue, &send, encode))
                    .expect("a thread to record chunks")
            })
            .collect();
        Recorders { queue, done, threads }
    }

    /// From now on, these are what's wanted, in order (what was asked
    /// before and not yet taken is dropped).
    pub(crate) fn ask(&self, jobs: impl IntoIterator<Item = Job>) {
        let (lock, wake) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let running = std::mem::take(&mut queue.running);
        queue.jobs = jobs.into_iter().filter(|job| !running.contains(&(job.set, job.key))).collect();
        queue.running = running;
        wake.notify_all();
    }

    /// The chunks finished since the last call.
    pub(crate) fn finished(&self) -> Vec<Done> {
        self.done.try_iter().collect()
    }
}

impl Drop for Recorders {
    fn drop(&mut self) {
        let (lock, wake) = &*self.queue;
        lock.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        wake.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// One thread's work: the next job wanted, recorded with its own painter.
fn record(queue: &(Mutex<Queue>, Condvar), send: &mpsc::Sender<Done>, encode: fn(&Recorded)) {
    let mut painter = Painter::new();
    loop {
        let job = {
            let (lock, wake) = queue;
            let mut queue = lock.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if queue.stop {
                    return;
                }
                if let Some(job) = queue.jobs.pop_front() {
                    queue.running.insert((job.set, job.key));
                    break job;
                }
                queue = wake.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        };
        painter.follow_pages(&job.lanes);
        let (index, folded, k) = job.key;
        let (recorded, whole) = painter.record_chunk(
            &job.lanes,
            index,
            (job.height, job.share, folded),
            job.zoom,
            &job.camera,
            k,
            &mut Painted::default(),
        );
        encode(&recorded);
        queue
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .running
            .remove(&(job.set, job.key));
        if send
            .send(Done {
                set: job.set,
                key: job.key,
                recorded,
                height: job.height,
                whole,
            })
            .is_err()
        {
            return;
        }
    }
}
