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
//! **Hot workers.** A block is many depths, each a job a few microseconds
//! long. A worker woken from park for each one costs the real-time thread a
//! wake-up call per worker per depth, and the depth its wake-up latency (on
//! macOS tens of microseconds, past the length of most depths), which the
//! real-time thread spent spinning for a step a late worker claimed. So a
//! worker done with a job stays hot for [`HOT`], watching for the next one
//! (the block's next depth), and parks only after that; the real-time thread
//! wakes only the workers that are parked, and only as many as the job
//! needs beyond the hot ones. Between blocks every worker is parked.
//! Rendering offline, blocks follow each other with no gap to park in, so a
//! worker would watch for ever: there the engine shortens the watch
//! ([`Workers::set_watch`]), and a worker parks as soon as the job it
//! watches for is slow to come (a sandboxed plug-in being waited on), so the
//! cores go to whoever the job waits for.
//!
//! Real-time safe on the real-time side: no allocation, no lock, nothing
//! waited on but the depth's own steps. Workers park between blocks (hot
//! only for [`HOT`] after a job), are made and joined on the control side.
//!
//! **Their priority** ([`Workers::set_priority`]): told the device's block
//! (and on macOS its audio workgroup), each worker makes itself real-time
//! from its own thread the next time it wakes (`realtime_thread`), and says
//! what it was given ([`WorkerReading::granted`]); a worker left at normal
//! priority says why. **Their cost to the real-time thread**: the blocks in
//! which it waited for a worker's step once its own were done, and the
//! longest such wait ([`WorkerReading`]).

mod live;

use std::{
    cell::UnsafeCell,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread::{JoinHandle, Thread},
    time::{Duration, Instant},
};

use realtime_thread::{Granted, Promoted, Role, Workgroup};

/// One step to run: what the job knows how to run, by its index.
pub(crate) trait Steps: Sync {
    /// Run step `index` of the job. Steps of one job never touch the same
    /// processor, nor a buffer another step of it writes.
    fn run(&self, index: usize);
}

/// The most steps one job runs on the workers (the claim word's 16 bits);
/// a job of more runs on the real-time thread alone.
const MOST: usize = 0xffff;

/// How long a worker done with a job watches for the next before it parks:
/// long enough to span the gap between one depth of a block and the next,
/// far shorter than a block.
pub const HOT: Duration = Duration::from_micros(50);

/// The watch for an offline render ([`Workers::set_watch`]): long enough
/// for the gap between one depth and the next, too short to hold a core
/// while the job waits on something slow.
pub const OFFLINE_WATCH: Duration = Duration::from_micros(5);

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
    serial_export: AtomicBool,
    /// The workers parked (bit `n` for worker `n`): the ones a job wakes.
    /// The rest are hot and take the job without a wake-up.
    parked: AtomicU64,
    requested: Box<[AtomicBool]>,
    #[cfg(target_os = "linux")]
    tids: Box<[AtomicUsize]>,
    /// How long a worker watches for the next job before it parks, ns
    /// ([`HOT`] unless the engine says otherwise).
    watch_ns: AtomicU64,
    live_pass: AtomicBool,
    /// The priority the workers are to take, counted up at each change.
    priority: Mutex<Option<WorkerPriority>>,
    priority_changes: AtomicU64,
    /// What each worker was given (`None`: not asked yet).
    granted: Mutex<Vec<Option<Granted>>>,
    /// Blocks in which the real-time thread waited for a worker, and the
    /// longest wait since it was last read, ns.
    waits: AtomicU64,
    longest_wait: AtomicU64,
    /// A step that panicked (a processor's own fault), on whichever thread
    /// ran it: counted done all the same, so nobody waits on it for ever,
    /// and raised again on the real-time thread once every claimed step of
    /// its job is done.
    panicked: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    /// Set with `panicked`: the real-time thread looks at the mutex only
    /// after a step's panic (a std mutex's first lock allocates on macOS).
    any_panicked: AtomicBool,
}

/// The priority the workers are to take: real-time for blocks of `period`,
/// in the device's audio `workgroup` where there is one (macOS).
#[derive(Clone, Debug)]
pub struct WorkerPriority {
    pub period: Duration,
    pub workgroup: Option<Arc<Workgroup>>,
}

/// How the workers stand: how many, what each was given, and what they
/// cost the real-time thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerReading {
    pub workers: usize,
    /// Each worker's priority (`None`: not asked for one).
    pub granted: Vec<Option<Granted>>,
    /// Blocks, all told, in which the real-time thread waited for a
    /// worker's step once its own were done.
    pub waits: u64,
    /// The longest such wait since the last reading, ns.
    pub longest_wait_ns: u64,
}

/// The control side's hold on the workers: their priority and readings.
#[derive(Clone)]
pub struct Workers {
    shared: Arc<Shared>,
    threads: Vec<Thread>,
}

impl Workers {
    #[cfg(target_os = "linux")]
    pub(super) fn tid(&self, worker: usize) -> Option<usize> {
        Some(self.shared.tids.get(worker)?.load(Ordering::Relaxed)).filter(|&tid| tid != 0)
    }

    pub(super) fn unwoken(&self) -> Vec<usize> {
        let parked = self.shared.parked.load(Ordering::Acquire);
        self.shared
            .requested
            .iter()
            .enumerate()
            .filter_map(|(n, flag)| (parked & (1 << n) != 0 && flag.load(Ordering::Acquire)).then_some(n))
            .collect()
    }

    /// Leave offline printing to its caller while the device needs the
    /// cores. A block already in progress always finishes with its team.
    pub fn set_serial_export(&self, serial: bool) {
        self.shared.serial_export.store(serial, Ordering::Relaxed);
    }

    /// The workers to take `priority` (`None`: as they are), each from its
    /// own thread, at once.
    pub fn set_priority(&self, priority: Option<WorkerPriority>) {
        *self.shared.priority.lock().unwrap_or_else(PoisonError::into_inner) = priority;
        self.shared.priority_changes.fetch_add(1, Ordering::AcqRel);
        for thread in &self.threads {
            thread.unpark();
        }
    }

    /// How long a worker done with a job watches for the next before it
    /// parks ([`HOT`] to begin with): shorter for an offline render, whose
    /// blocks leave no gap between them to park in.
    pub fn set_watch(&self, watch: Duration) {
        self.shared
            .watch_ns
            .store(u64::try_from(watch.as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// How they stand; the longest wait starts again from here.
    #[must_use]
    pub fn reading(&self) -> WorkerReading {
        WorkerReading {
            workers: self.threads.len(),
            granted: self.shared.granted.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            waits: self.shared.waits.load(Ordering::Relaxed),
            longest_wait_ns: self.shared.longest_wait.swap(0, Ordering::Relaxed),
        }
    }

    /// Until every worker has answered the last priority asked (at most
    /// `limit`): whether they all did. For the control side and tests.
    pub fn settled(&self, limit: Duration) -> bool {
        let began = Instant::now();
        loop {
            let asked = self.shared.priority.lock().unwrap_or_else(PoisonError::into_inner).is_some();
            let granted = self.shared.granted.lock().unwrap_or_else(PoisonError::into_inner);
            if !asked || granted.iter().all(Option::is_some) {
                return true;
            }
            drop(granted);
            if began.elapsed() > limit {
                return false;
            }
            std::thread::yield_now();
        }
    }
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
    /// How long the real-time thread has waited for workers this block, ns.
    block_wait: u64,
    live: live::Live,
    limit: usize,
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
            serial_export: AtomicBool::new(false),
            parked: AtomicU64::new(0),
            #[cfg(target_os = "linux")]
            tids: (0..workers).map(|_| AtomicUsize::new(0)).collect(),
            requested: (0..workers).map(|_| AtomicBool::new(false)).collect(),
            live_pass: AtomicBool::new(false),
            watch_ns: AtomicU64::new(HOT.as_nanos() as u64),
            priority: Mutex::new(None),
            priority_changes: AtomicU64::new(0),
            granted: Mutex::new(vec![None; workers]),
            waits: AtomicU64::new(0),
            longest_wait: AtomicU64::new(0),
            panicked: Mutex::new(None),
            any_panicked: AtomicBool::new(false),
        });
        let handles: Vec<JoinHandle<()>> = (0..workers)
            .map(|n| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("graph worker {n}"))
                    .spawn(move || work(&shared, n))
                    .expect("a graph worker starts")
            })
            .collect();
        let threads = handles.iter().map(|handle| handle.thread().clone()).collect();
        Pool {
            shared,
            threads,
            handles,
            generation: 0,
            block_wait: 0,
            live: live::Live::default(),
            limit: workers,
        }
    }

    /// The control side's hold on the workers.
    pub(crate) fn handle(&self) -> Workers {
        Workers {
            shared: Arc::clone(&self.shared),
            threads: self.threads.clone(),
        }
    }

    /// Only the device side of a split graph adapts. The ahead pass,
    /// full graph and export keep their own dispatch and watch policies.
    pub(crate) fn begin_block(&mut self, live: Option<u64>) -> Option<Instant> {
        // Keep the short watch through the last worker's return to park.
        if live.is_some() != self.shared.live_pass.load(Ordering::Relaxed) {
            self.shared.live_pass.store(live.is_some(), Ordering::Relaxed);
        }
        self.limit = self.threads.len();
        let schedule = live?;
        self.limit = self.live.start(schedule, self.limit);
        Some(Instant::now())
    }

    pub(crate) fn finish_live(&mut self, start: Instant, budget: u64) {
        let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.live.observe(elapsed, budget, self.threads.len());
    }

    pub(crate) fn alone(&self) -> bool {
        self.limit == 0
    }

    /// A block over: whether the real-time thread waited for a worker in
    /// it, counted, and how long, kept if the longest. Real-time safe.
    pub(crate) fn end_block(&mut self) {
        if self.block_wait > 0 {
            self.shared.waits.fetch_add(1, Ordering::Relaxed);
            self.shared.longest_wait.fetch_max(self.block_wait, Ordering::Relaxed);
            self.block_wait = 0;
        }
    }

    pub(crate) fn serial_export(&self) -> bool {
        self.shared.serial_export.load(Ordering::Relaxed)
    }

    /// How many workers it has besides the real-time thread.
    pub(crate) fn workers(&self) -> usize {
        self.threads.len()
    }

    /// Run `count` steps of `steps`, on the workers and this thread, and
    /// return once every one is done. Real-time safe.
    pub(crate) fn run(&mut self, steps: &dyn Steps, count: usize) {
        if !(2..=MOST).contains(&count) || self.alone() {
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
            *shared.job.get() = Some(core::mem::transmute::<*const (dyn Steps + '_), *const (dyn Steps + 'static)>(
                erased,
            ));
        }
        shared.done.store(0, Ordering::Relaxed);
        // Sequentially consistent with the worker's parking (`work`): a
        // worker either sees this job before it parks, or is seen parked.
        shared.claim.store(claim_word(self.generation, count, 0), Ordering::SeqCst);
        let parked = shared.parked.load(Ordering::SeqCst);
        let hot = self.threads.len() - parked.count_ones() as usize;
        let mut wake = (count - 1).min(self.limit).saturating_sub(hot);
        for (n, thread) in self.threads.iter().enumerate() {
            if wake == 0 {
                break;
            }
            if parked & 1 << n != 0 {
                shared.requested[n].store(true, Ordering::Release);
                thread.unpark();
                wake -= 1;
            }
        }
        claim_and_run(shared, self.generation);
        if shared.done.load(Ordering::Acquire) < count {
            // Its own steps done, a worker's not yet: timed (a monotonic
            // read, no allocation).
            let began = Instant::now();
            while shared.done.load(Ordering::Acquire) < count {
                core::hint::spin_loop();
            }
            self.block_wait += u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX).max(1);
        }
        // Every claimed step is done: a step's panic is the caller's now.
        if shared.any_panicked.swap(false, Ordering::AcqRel)
            && let Ok(mut held) = shared.panicked.try_lock()
            && let Some(payload) = held.take()
        {
            drop(held);
            std::panic::resume_unwind(payload);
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
        if shared
            .claim
            .compare_exchange_weak(claim, claim + 1, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            continue;
        }
        // SAFETY: a step of this generation is claimed, so `job` is this
        // generation's and lives until every claimed step is done.
        if let Some(job) = unsafe { *shared.job.get() } {
            // SAFETY: as above. A panicking step is still counted done (or
            // the real-time thread would wait for it for ever, or unwind
            // while workers still run steps of its job).
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { (*job).run(index) }));
            if let Err(payload) = ran {
                let mut held = shared.panicked.lock().unwrap_or_else(PoisonError::into_inner);
                held.get_or_insert(payload);
                shared.any_panicked.store(true, Ordering::Release);
            }
        }
        shared.done.fetch_add(1, Ordering::Release);
    }
}

/// A worker: claims the steps of a job of a generation it hasn't seen; hot
/// for [`HOT`] after it, then parked until woken; taking the priority asked
/// when it changes; gone when told to quit.
fn work(shared: &Shared, n: usize) {
    // Capture once before promotion. Worker names repeat across pools.
    #[cfg(target_os = "linux")]
    if let Ok(path) = std::fs::read_link("/proc/thread-self")
        && let Some(tid) = path.file_name().and_then(|s| s.to_str()).and_then(|s| s.parse().ok())
    {
        shared.tids[n].store(tid, Ordering::Relaxed);
    }
    super::watch::SLOT.set(n + 1);
    let bit = 1u64 << n;
    let mut seen = 0u32;
    let mut asked = 0u64;
    let mut promoted: Option<Promoted> = None;
    loop {
        if shared.quit.load(Ordering::Acquire) {
            return;
        }
        let changes = shared.priority_changes.load(Ordering::Acquire);
        if changes != asked {
            asked = changes;
            // Out of the workgroup it was in first (on this thread).
            drop(promoted.take());
            let priority = shared.priority.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(priority) = priority {
                let now = realtime_thread::promote_current(Role::Worker, priority.period, priority.workgroup.as_ref());
                if let Some(slot) = shared.granted.lock().unwrap_or_else(PoisonError::into_inner).get_mut(n) {
                    *slot = Some(now.granted.clone());
                }
                promoted = Some(now);
            }
        }
        let generation = (shared.claim.load(Ordering::Acquire) >> 32) as u32;
        if generation != seen {
            seen = generation;
            claim_and_run(shared, generation);
            continue;
        }
        if watch(shared, seen, asked) {
            continue;
        }
        // Parked, said before the last look at the job (sequentially
        // consistent with the real-time thread's publishing): a job
        // published after this is either seen here or wakes this worker.
        shared.requested[n].store(false, Ordering::Release);
        shared.parked.fetch_or(bit, Ordering::SeqCst);
        let generation = (shared.claim.load(Ordering::SeqCst) >> 32) as u32;
        if generation == seen && !shared.quit.load(Ordering::Acquire) && shared.priority_changes.load(Ordering::Acquire) == asked {
            std::thread::park();
        }
        shared.parked.fetch_and(!bit, Ordering::SeqCst);
    }
}

/// Hot: watch for a job of a generation after `seen` (or a quit, or a
/// priority asked after `asked`) for at most the watch ([`HOT`] unless set
/// otherwise). Whether one came.
fn watch(shared: &Shared, seen: u32, asked: u64) -> bool {
    let began = Instant::now();
    let mut hot = Duration::from_nanos(shared.watch_ns.load(Ordering::Relaxed));
    if shared.live_pass.load(Ordering::Relaxed) {
        hot = hot.min(Duration::from_micros(5));
    }
    loop {
        for _ in 0..64 {
            if (shared.claim.load(Ordering::Acquire) >> 32) as u32 != seen
                || shared.quit.load(Ordering::Acquire)
                || shared.priority_changes.load(Ordering::Acquire) != asked
            {
                return true;
            }
            core::hint::spin_loop();
        }
        if began.elapsed() >= hot {
            return false;
        }
    }
}

/// How many workers to give a graph on this machine: one fewer than its
/// cores (the real-time thread is one), at most seven.
#[must_use]
pub fn workers_for_this_machine() -> usize {
    std::thread::available_parallelism()
        .map_or(0, |cores| cores.get().saturating_sub(1))
        .min(7)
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

    #[test]
    fn the_live_limit_never_carries_over_to_whole_graph_work_and_allocates_nothing() {
        let mut pool = Pool::new(3);
        let steps = Counts((0..8).map(|_| AtomicU32::new(0)).collect());
        for _ in 0..32 {
            pool.begin_block(Some(1));
            pool.live.observe(100, 667, 3);
        }
        pool.begin_block(Some(1));
        assert!(pool.alone());
        let before = pool.generation;
        architect::rt::assert_no_alloc(|| pool.run(&steps, 8));
        assert_eq!(pool.generation, before, "no job published");
        pool.begin_block(None);
        assert_eq!(pool.limit, 3);
        assert!(!pool.shared.live_pass.load(Ordering::Relaxed));
        pool.run(&steps, 8);
        assert_ne!(pool.generation, before);
        assert!(steps.0.iter().all(|n| n.load(Ordering::Relaxed) == 2));
    }

    struct Panics(Vec<AtomicU32>, usize);

    impl Steps for Panics {
        fn run(&self, index: usize) {
            self.0[index].fetch_add(1, Ordering::Relaxed);
            assert!(index != self.1, "step {index} panics");
        }
    }

    /// A step that panics, whichever thread runs it, never leaves the job
    /// waiting: every other step runs, and the panic comes out of `run` on
    /// the calling thread once they all have; the pool works on after.
    #[test]
    fn a_step_that_panics_is_raised_on_the_caller_after_the_rest() {
        let mut pool = Pool::new(3);
        for bad in [0, 5, 31] {
            let steps = Panics((0..32).map(|_| AtomicU32::new(0)).collect(), bad);
            let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pool.run(&steps, 32)));
            assert!(raised.is_err(), "step {bad}'s panic is raised");
            assert!(steps.0.iter().all(|n| n.load(Ordering::Relaxed) == 1), "every step ran once");
        }
        let counts = Counts((0..16).map(|_| AtomicU32::new(0)).collect());
        pool.run(&counts, 16);
        assert!(counts.0.iter().all(|n| n.load(Ordering::Relaxed) == 1), "the pool works on");
    }

    /// Steps that each keep a thread busy for a while, as a processor does.
    struct Busy(Duration);

    impl Steps for Busy {
        fn run(&self, _index: usize) {
            let began = Instant::now();
            while began.elapsed() < self.0 {
                core::hint::spin_loop();
            }
        }
    }

    /// The pool's cost, measured: blocks of `depths` jobs of `width` steps
    /// of `step` each, a block period apart, as the audio thread runs them.
    /// What a block takes on the real-time thread, and how much of it is
    /// spent waiting for workers. Run by hand:
    /// `cargo test -p graph-engine --release --lib pool_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, printed"]
    fn pool_cost() {
        let (workers, depths, width, step, blocks) = (3, 12, 4, Duration::from_micros(20), 400);
        let period = Duration::from_micros(5_333);
        let mut pool = Pool::new(workers);
        let busy = Busy(step);
        let (mut total, mut waited, mut worst) = (Duration::ZERO, 0u64, Duration::ZERO);
        for _ in 0..blocks {
            let began = Instant::now();
            for _ in 0..depths {
                pool.run(&busy, width);
            }
            waited += pool.block_wait;
            pool.end_block();
            let took = began.elapsed();
            total += took;
            worst = worst.max(took);
            std::thread::sleep(period.saturating_sub(took));
        }
        let alone = step * (depths * width) as u32;
        let mean = total / blocks;
        println!(
            "pool_cost: {workers} workers, {depths}x{width} steps of {step:?}: mean block {mean:?} (worst {worst:?}, one thread alone {alone:?}), \
             waiting {:?} a block",
            Duration::from_nanos(waited / u64::from(blocks)),
        );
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
                assert!(
                    counts.0.iter().all(|n| n.load(Ordering::Relaxed) == 1),
                    "{workers} workers, {count} steps, round {round}"
                );
            }
        }
    }
}
