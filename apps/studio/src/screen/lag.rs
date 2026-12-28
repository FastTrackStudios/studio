//! Time from a retained history step appearing to its confirmation on disk.
//! Waiting must never occupy the window or the serial edit worker.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};
use telemetry::metric;

use crate::studio::Apart;

#[derive(Default)]
struct Pending {
    issued: u64,
    failed: bool,
    keys: VecDeque<Instant>,
}

impl Pending {
    fn push(&mut self, now: Instant) -> u64 {
        self.issued += 1;
        self.keys.push_back(now);
        self.issued
    }

    fn through(&mut self, number: u64) {
        let keep = (self.issued - number) as usize;
        self.keys.drain(..self.keys.len().saturating_sub(keep));
    }

    fn report(&self, now: Instant, confirmed: Option<bool>) {
        let lag_steps = self.keys.len() as u64;
        let lag_ms = self.keys.front().map_or(0, |oldest| now.duration_since(*oldest).as_millis() as u64);
        let last_key_ms = self.keys.back().map_or(0, |last| now.duration_since(*last).as_millis() as u64);
        tracing::info!(
            { metric::UI_DOCUMENT_LAG_STEPS } = lag_steps,
            { metric::UI_DOCUMENT_LAG_MS } = lag_ms,
            lag_steps,
            lag_ms,
            last_key_ms,
            confirmed,
            "window document lag"
        );
    }
}

type Confirmation = (u64, Apart, sync::Version);

pub(super) struct Lag {
    pending: Arc<Mutex<Pending>>,
    written: mpsc::Sender<Confirmation>,
}

impl Lag {
    pub(super) fn start() -> Self {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let (written, wait) = mpsc::channel::<Confirmation>();
        let observed = pending.clone();
        let started = std::thread::Builder::new().name("history-lag".into()).spawn(move || {
            while let Ok(first) = wait.recv() {
                let (number, apart, version) = wait.try_iter().last().unwrap_or(first);
                let confirmed = apart.confirmed(&version);
                let mut pending = observed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let now = Instant::now();
                pending.failed = !confirmed;
                pending.report(now, Some(confirmed));
                if confirmed {
                    pending.through(number);
                    pending.report(now, None);
                }
            }
        });
        if let Err(why) = started {
            tracing::warn!(%why, "cannot observe history confirmation");
        }
        Self { pending, written }
    }

    pub(super) fn waiting(&self) -> Result<bool, &'static str> {
        let pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.failed {
            return Err("The last edit has not been confirmed on disk.");
        }
        Ok(!pending.keys.is_empty())
    }

    pub(super) fn shown(&self) -> u64 {
        let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        let number = pending.push(now);
        pending.report(now, None);
        number
    }

    pub(super) fn observe(&self, number: u64, apart: Apart, version: sync::Version) {
        let _ = self.written.send((number, apart, version));
    }
}

#[test]
fn confirmation_leaves_newer_keys_pending() {
    let mut pending = Pending::default();
    let first = Instant::now();
    let last = first + std::time::Duration::from_millis(10);
    pending.push(first);
    let second = pending.push(first);
    let third = pending.push(last);
    pending.through(second);
    assert_eq!(pending.keys, [last]);
    pending.through(third);
    assert!(pending.keys.is_empty());
}
