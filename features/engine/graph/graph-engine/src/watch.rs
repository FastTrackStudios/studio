//! Read a stuck device block without touching the schedule owned by its workers.
use graph::NodeId;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{
            AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    time::Instant,
};

thread_local! {
    // Slot zero belongs to the callback. A worker sets this once, at startup.
    pub(super) static SLOT: Cell<usize> = const { Cell::new(0) };
}

#[repr(align(64))]
#[derive(Default)]
struct Slot {
    node: AtomicU64,
    since: AtomicU64,
}

/// A processor still held by the device team. Worker numbers match the pool.
#[derive(Debug)]
pub struct Claim {
    pub worker: Option<usize>,
    pub node: NodeId,
    pub age_ms: u64,
}

/// Monotonic clock shared by a single device callback and its graph.
pub struct SoundClock {
    origin: Instant,
    entered: AtomicU64,
    completed: AtomicU64,
    last: AtomicU64,
    slots: Box<[Slot]>,
    workers: super::Workers,
}

impl super::GraphProcessor {
    /// Install before creating the ahead pass, while the core is exclusively owned.
    pub fn watch_sound(&mut self) -> Arc<SoundClock> {
        let clock = Arc::new(SoundClock {
            origin: Instant::now(),
            entered: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            last: AtomicU64::new(0),
            slots: (0..=self.workers()).map(|_| Slot::default()).collect(),
            workers: self.pool.handle(),
        });
        Arc::get_mut(&mut self.core).expect("install before handing over steps").clock = Some(clock.clone());
        clock
    }
}

impl SoundClock {
    pub fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64 + 1
    }

    pub fn enter(&self) {
        self.entered.store(self.now_ms(), Release);
    }

    pub fn finish(&self) {
        self.last.store(self.now_ms(), Relaxed);
        self.completed.fetch_add(1, Release);
        self.entered.store(0, Release);
    }

    pub fn progress(&self) -> (u64, u64) {
        (self.completed.load(Acquire), self.last.load(Relaxed))
    }

    pub fn callback_since(&self) -> Option<u64> {
        Some(self.entered.load(Acquire)).filter(|&t| t != 0)
    }

    pub fn unwoken(&self) -> Vec<usize> {
        self.workers.unwoken()
    }

    /// Linux task running this pool slot, for the control-side stall observer.
    #[cfg(target_os = "linux")]
    pub fn worker_tid(&self, worker: usize) -> Option<usize> {
        self.workers.tid(worker)
    }

    pub fn claims(&self) -> Vec<Claim> {
        let now = self.now_ms();
        let mut claims = Vec::new();
        for (index, slot) in self.slots.iter().enumerate() {
            let since = slot.since.load(Acquire);
            if since == 0 {
                continue;
            }
            let raw = slot.node.load(Relaxed);
            claims.push(Claim {
                worker: index.checked_sub(1),
                node: NodeId::new(raw as u32, (raw >> 32) as u32),
                age_ms: now.saturating_sub(since),
            });
        }
        claims.sort_by_key(|claim| std::cmp::Reverse(claim.age_ms));
        claims
    }

    pub(super) fn claim(&self, node: NodeId) -> Running<'_> {
        let slot = &self.slots[SLOT.get()];
        slot.node
            .store(u64::from(node.slot()) | (u64::from(node.generation()) << 32), Relaxed);
        slot.since.store(self.now_ms(), Release);
        Running(&slot.since)
    }
}

pub(super) struct Running<'a>(&'a AtomicU64);
impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(0, Release);
    }
}
