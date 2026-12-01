//! The workers a block's independent processors run on beside the
//! real-time thread (old Studio's lane pool, `render/parallel.rs`).
//!
//! The schedule is cut into depths: a processor's depth is one past the
//! deepest processor feeding it, so the processors of one depth read only
//! what earlier depths wrote, and each writes only its own buffers and its
//! own connections' lines. One depth at a time, the real-time thread
//! publishes the depth's steps as a job, wakes as many workers as the depth
//! has steps beyond its own, and claims steps itself; every claim is one
//! compare-and-swap on one word holding the job's generation, its number
//! of steps and its next unclaimed step, so a worker that read a job's
//! claim and wakes late can never claim a step of a later job (its swap
//! fails: the word has moved on), nor a step past the job's end. The
//! real-time thread then waits (spinning: it's a few microseconds, and it
//! must not sleep) until every claimed step is done. Each processor's
//! inputs are merged in its own step, in the order of its connections, so
//! the output is the one thread's, bit for bit, whatever runs where.
//!
//! Real-time safe on the real-time side: no allocation, no lock, nothing
//! waited on but the depth's own steps. Workers park between jobs (they
//! don't spin), are made and joined on the control side.

use std::{
    cell::UnsafeCell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread::{JoinHandle, Thread},
};

/// One step to run: what the job knows how to run, by its index.
pub(crate) trait Steps: Sync {
    /// Run step `index` of the job. Steps of one job never touch the same
    /// processor, nor a buffer another step of it writes.
    fn run(&self, index: usize);
}

/// The most steps one job runs on the workers (the claim word's 16 bits);
/// a job of more runs on the real-time thread alone.
const MOST: usize = 0xffff;

/// A claim word: the job's generation, its number of steps, its next
/// unclaimed step.
const fn claim_word(generation: u32, count: usize, next: usize) -> u64 {
    (generation as u64) << 32 | (count as u64) << 16 | next as u64
}

/// What the workers share with the real-time thread.
struct Shared {
    /// The job's generation (high 32 bits), its number of steps (the next
    /// 16) and its next unclaimed step (the low 16): read and claimed as
    /// one, so a claim is of one job's step, inside it.
    claim: AtomicU64,
    /// How many of the job's steps are done.
    done: AtomicUsize,
    /// The job: written by the real-time thread before it publishes the
    /// generation, read by a worker only after it claims a step of it.
    job: UnsafeCell<Option<*const (dyn Steps + 'static)>>,
    quit: AtomicBool,
}

// SAFETY: `job` is written only by the real-time thread while no step of
// any job is claimable (every claim of the previous generation is done and
// the new generation isn't published yet), and read only by a thread that
// has claimed a step of the generation it belongs to; the steps it points
// to are `Sync` and run on disjoint data (`Steps`).
unsafe impl Sync for Shared {}
// SAFETY: as above; the pointer is only followed under a claim.
unsafe impl Send for Shared {}

/// The pool: its workers, and what it shares with them.
pub(crate) struct Pool {
    shared: Arc<Shared>,
    threads: Vec<Thread>,
    handles: Vec<JoinHandle<()>>,
    generation: u32,
}

impl Pool {
    /// `workers` threads besides the real-time one, parked. On the control
    /// side.
    pub(crate) fn new(workers: usize) -> Pool {
        let shared = Arc::new(Shared {
            claim: AtomicU64::new(0),
            done: AtomicUsize::new(0),
            job: UnsafeCell::new(None),
            quit: AtomicBool::new(false),
        });
        let handles: Vec<JoinHandle<()>> = (0..workers)
            .map(|n| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("graph worker {n}"))
                    .spawn(move || work(&shared))
                    .expect("a graph worker starts")
            })
            .collect();
        let threads = handles.iter().map(|handle| handle.thread().clone()).collect();
        Pool {
            shared,
            threads,
            handles,
            generation: 0,
        }
    }

    /// How many workers it has besides the real-time thread.
    pub(crate) fn workers(&self) -> usize {
        self.threads.len()
    }

    /// Run `count` steps of `steps`, on the workers and this thread, and
    /// return once every one is done. Real-time safe.
    pub(crate) fn run(&mut self, steps: &dyn Steps, count: usize) {
        if count < 2 || count > MOST || self.threads.is_empty() {
            for index in 0..count {
                steps.run(index);
            }
            return;
        }
        self.generation = self.generation.wrapping_add(1).max(1);
        let shared = &*self.shared;
        // SAFETY: no step of any job is claimable now (the last job's are
        // all claimed and done: its word's next is its count, and a swap
        // against an older word fails), so nobody reads `job`; it's read
        // only under a claim of this generation, which ends before this
        // function returns, while `steps` lives.
        unsafe {
            let erased: *const (dyn Steps + '_) = steps;
            *shared.job.get() = Some(core::mem::transmute::<*const (dyn Steps + '_), *const (dyn Steps + 'static)>(erased));
        }
        shared.done.store(0, Ordering::Relaxed);
        shared.claim.store(claim_word(self.generation, count, 0), Ordering::Release);
        for thread in self.threads.iter().take(count - 1) {
            thread.unpark();
        }
        claim_and_run(shared, self.generation);
        while shared.done.load(Ordering::Acquire) < count {
            core::hint::spin_loop();
        }
    }
}

impl Drop for Pool {
    /// On the control side: every worker told to go, woken, and joined.
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        for thread in &self.threads {
            thread.unpark();
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

/// Claim steps of generation `generation` and run them until none is left.
fn claim_and_run(shared: &Shared, generation: u32) {
    loop {
        let claim = shared.claim.load(Ordering::Acquire);
        if (claim >> 32) as u32 != generation {
            return;
        }
        let (count, index) = ((claim >> 16 & 0xffff) as usize, (claim & 0xffff) as usize);
        if index >= count {
            return;
        }
        if shared.claim.compare_exchange_weak(claim, claim + 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
            continue;
        }
        // SAFETY: a step of this generation is claimed, so `job` is this
        // generation's and lives until every claimed step is done.
        if let Some(job) = unsafe { *shared.job.get() } {
            // SAFETY: as above.
            unsafe { (*job).run(index) };
        }
        shared.done.fetch_add(1, Ordering::Release);
    }
}

/// A worker: parked until a job of a generation it hasn't seen, then claim
/// its steps; gone when told to quit.
fn work(shared: &Shared) {
    let mut seen = 0u32;
    loop {
        if shared.quit.load(Ordering::Acquire) {
            return;
        }
        let generation = (shared.claim.load(Ordering::Acquire) >> 32) as u32;
        if generation == seen {
            std::thread::park();
            continue;
        }
        seen = generation;
        claim_and_run(shared, generation);
    }
}

/// How many workers to give a graph on this machine: one fewer than its
/// cores (the real-time thread is one), at most seven.
#[must_use]
pub fn workers_for_this_machine() -> usize {
    std::thread::available_parallelism().map_or(0, |cores| cores.get().saturating_sub(1)).min(7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    struct Counts(Vec<AtomicU32>);

    impl Steps for Counts {
        fn run(&self, index: usize) {
            self.0[index].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Every step of every job runs exactly once, whatever the workers.
    #[test]
    fn every_step_of_every_job_runs_once() {
        for workers in [0, 1, 3, 7] {
            let mut pool = Pool::new(workers);
            // Jobs of every size back to back: a worker late from a short
            // job must never claim a step of the long one after it.
            for round in 0..2_000 {
                let count = [1, 2, 5, 64, 3, 17][round % 6];
                let counts = Counts((0..count).map(|_| AtomicU32::new(0)).collect());
                pool.run(&counts, count);
                assert!(counts.0.iter().all(|n| n.load(Ordering::Relaxed) == 1), "{workers} workers, {count} steps, round {round}");
            }
        }
    }
}
