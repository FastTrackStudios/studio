//! A single-threaded executor whose every choice comes from a seed, with
//! simulated time.
//!
//! Why not an existing runtime: tokio's paused clock still polls tasks in
//! its own order, and madsim and turmoil replace tokio itself through a
//! `cfg` and a patched dependency tree. Studio's code below the app edge is
//! mostly threads and frames, not tokio, so a small executor that takes a
//! [`Seed`] and a [`ManualClock`] does the whole job with no dependency.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    fmt,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{Arc, Mutex},
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

use crate::{ManualClock, Rng, Seed};

type TaskId = u64;
type BoxedTask = Pin<Box<dyn Future<Output = ()>>>;

/// Runs futures on the test's own thread. Among the tasks ready to run, the
/// next is chosen by the seed, so different seeds try different orders and
/// one seed always tries the same. Time is a [`ManualClock`]: it moves only
/// through [`advance_clock`](Self::advance_clock), or in
/// [`block_on`](Self::block_on) when nothing else can happen. Clones share
/// one executor.
#[derive(Clone)]
pub struct Executor {
    inner: Rc<Inner>,
}

struct Inner {
    seed: Seed,
    rng: RefCell<Rng>,
    clock: ManualClock,
    tasks: RefCell<HashMap<TaskId, BoxedTask>>,
    /// Woken tasks. Behind a mutex because a `Waker` must be `Send`.
    ready: Arc<Mutex<Vec<TaskId>>>,
    /// When each sleeper wakes: (deadline, order made) → its waker.
    timers: RefCell<BTreeMap<(Duration, u64), Waker>>,
    next_id: Cell<u64>,
}

impl fmt::Debug for Executor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Executor")
            .field("seed", &self.inner.seed)
            .field("now", &self.inner.clock.now())
            .field("tasks", &self.inner.tasks.borrow().len())
            .finish_non_exhaustive()
    }
}

impl Executor {
    /// An executor at time zero whose choices come from `seed`.
    #[must_use]
    pub fn new(seed: Seed) -> Executor {
        Executor {
            inner: Rc::new(Inner {
                seed,
                rng: RefCell::new(seed.fork(0xE8EC).rng()),
                clock: ManualClock::new(),
                tasks: RefCell::default(),
                ready: Arc::default(),
                timers: RefCell::default(),
                next_id: Cell::new(0),
            }),
        }
    }

    /// The seed this executor's choices come from.
    #[must_use]
    pub fn seed(&self) -> Seed {
        self.inner.seed
    }

    /// The executor's clock. Hand it to the code under test (as a
    /// `time::ClockRef`, `Arc::new(executor.clock())`): it reads the same
    /// simulated time the executor's timers wake on.
    #[must_use]
    pub fn clock(&self) -> ManualClock {
        self.inner.clock.clone()
    }

    /// A number in `0..n` from the executor's seed, for the test's own
    /// choices (which peer acts next, what it does).
    pub fn random(&self, n: u64) -> u64 {
        self.inner.rng.borrow_mut().below(n)
    }

    /// Start `future`. It runs when the executor runs; await the [`Task`]
    /// for its output, or drop the `Task` to let it run on its own.
    pub fn spawn<T: 'static>(&self, future: impl Future<Output = T> + 'static) -> Task<T> {
        let slot = Rc::new(RefCell::new(Slot {
            output: None,
            waiter: None,
        }));
        let filled = slot.clone();
        let id = self.inner.next_id.replace(self.inner.next_id.get() + 1);
        let task: BoxedTask = Box::pin(async move {
            let output = future.await;
            let waiter = {
                let mut slot = filled.borrow_mut();
                slot.output = Some(output);
                slot.waiter.take()
            };
            if let Some(waiter) = waiter {
                waiter.wake();
            }
        });
        self.inner.tasks.borrow_mut().insert(id, task);
        self.wake(id);
        Task { slot }
    }

    /// A future that finishes once the clock has moved on by `duration`.
    pub fn sleep(&self, duration: Duration) -> Sleep {
        Sleep {
            executor: self.clone(),
            deadline: self.inner.clock.now() + duration,
            order: None,
        }
    }

    /// Run every task that can run, in the seed's order, until none can.
    /// Time does not move.
    pub fn run_until_parked(&self) {
        while let Some(id) = self.next_ready() {
            self.poll_task(id);
        }
    }

    /// Move the clock on by `by`, waking every sleeper whose time came in
    /// order, and run what that makes ready.
    pub fn advance_clock(&self, by: Duration) {
        let until = self.inner.clock.now() + by;
        self.run_until_parked();
        while let Some(deadline) = self.next_deadline().filter(|d| *d <= until) {
            self.inner.clock.advance_to(deadline);
            self.wake_due_timers();
            self.run_until_parked();
        }
        self.inner.clock.advance_to(until);
    }

    /// Run `future` to its end. When nothing can run, the clock jumps to the
    /// next sleeper's time.
    ///
    /// # Panics
    /// When nothing can run and nobody is sleeping, yet `future` hasn't
    /// finished: it would wait for ever, a deadlock.
    pub fn block_on<T: 'static>(&self, future: impl Future<Output = T> + 'static) -> T {
        let task = self.spawn(future);
        loop {
            self.run_until_parked();
            if let Some(output) = task.slot.borrow_mut().output.take() {
                return output;
            }
            let Some(deadline) = self.next_deadline() else {
                panic!(
                    "deadlock at {:?} (seed {}): nothing can run and nothing is sleeping",
                    self.inner.clock.now(),
                    self.inner.seed
                );
            };
            self.inner.clock.advance_to(deadline);
            self.wake_due_timers();
        }
    }

    /// How many spawned tasks haven't finished.
    #[must_use]
    pub fn pending_tasks(&self) -> usize {
        self.inner.tasks.borrow().len()
    }

    fn wake(&self, id: TaskId) {
        lock(&self.inner.ready).push(id);
    }

    /// One ready task, chosen by the seed. A task woken twice runs once.
    fn next_ready(&self) -> Option<TaskId> {
        let mut ready = lock(&self.inner.ready);
        ready.sort_unstable();
        ready.dedup();
        if ready.is_empty() {
            return None;
        }
        let pick = self.inner.rng.borrow_mut().index(ready.len());
        Some(ready.swap_remove(pick))
    }

    fn poll_task(&self, id: TaskId) {
        // Out of the map while it runs, so it can spawn and wake freely.
        let Some(mut task) = self.inner.tasks.borrow_mut().remove(&id) else {
            return;
        };
        let waker = Waker::from(Arc::new(TaskWaker {
            id,
            ready: self.inner.ready.clone(),
        }));
        if task.as_mut().poll(&mut Context::from_waker(&waker)).is_pending() {
            self.inner.tasks.borrow_mut().insert(id, task);
        }
    }

    fn next_deadline(&self) -> Option<Duration> {
        self.inner.timers.borrow().keys().next().map(|(deadline, _)| *deadline)
    }

    fn wake_due_timers(&self) {
        let now = self.inner.clock.now();
        let due: Vec<Waker> = {
            let mut timers = self.inner.timers.borrow_mut();
            let later = timers.split_off(&(now + Duration::from_nanos(1), 0));
            std::mem::replace(&mut *timers, later).into_values().collect()
        };
        due.into_iter().for_each(Waker::wake);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // One thread holds it, briefly; a poisoned lock is a test already failing.
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct TaskWaker {
    id: TaskId,
    ready: Arc<Mutex<Vec<TaskId>>>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        lock(&self.ready).push(self.id);
    }
}

struct Slot<T> {
    output: Option<T>,
    waiter: Option<Waker>,
}

/// A spawned future's output, to await. Dropping it lets the task run on.
#[must_use = "await the task for its output, or drop it to let it run on its own"]
pub struct Task<T> {
    slot: Rc<RefCell<Slot<T>>>,
}

impl<T> Task<T> {
    /// Whether the task has finished (and its output not yet taken).
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.slot.borrow().output.is_some()
    }
}

impl<T> Future for Task<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut slot = self.slot.borrow_mut();
        match slot.output.take() {
            Some(output) => Poll::Ready(output),
            None => {
                slot.waiter = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// [`Executor::sleep`]'s future: finishes once the executor's clock reaches
/// its deadline.
#[must_use = "a sleep does nothing until awaited"]
pub struct Sleep {
    executor: Executor,
    deadline: Duration,
    /// Its place among timers with the same deadline, once registered.
    order: Option<u64>,
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let inner = &self.executor.inner;
        if inner.clock.now() >= self.deadline {
            return Poll::Ready(());
        }
        let order = match self.order {
            Some(order) => order,
            None => inner.next_id.replace(inner.next_id.get() + 1),
        };
        inner.timers.borrow_mut().insert((self.deadline, order), cx.waker().clone());
        self.order = Some(order);
        Poll::Pending
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        if let Some(order) = self.order {
            self.executor.inner.timers.borrow_mut().remove(&(self.deadline, order));
        }
    }
}
