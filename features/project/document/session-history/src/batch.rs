//! One batch on disk and one collecting changes. The writer takes the
//! latter before touching the drive, so no editor waits on its I/O.
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use super::{LoroProject, Upto};

#[derive(Clone, Default)]
pub(super) struct Waiting(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    since: Option<Instant>,
    next: Option<Batch>,
}

pub(super) struct Batch {
    pub from: Upto,
    pub upto: Upto,
    pub updates: Vec<Vec<u8>>,
    pub snapshot: Option<(usize, Vec<u8>)>,
    bytes: usize,
    started: Instant,
}

impl Waiting {
    /// True if a new writer job is needed. A retry already covers every
    /// unconfirmed update, including those collected after the failed one.
    pub fn push(&self, doc: &LoroProject, from: Upto, upto: Upto, retry: bool, snapshot: Option<Vec<u8>>) -> bool {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let schedule = queue.next.is_none();
        let started = Instant::now();
        queue.since.get_or_insert(started);
        let batch = queue.next.get_or_insert_with(|| Batch {
            from: from.clone(),
            upto: from.clone(),
            updates: Vec::new(),
            snapshot: None,
            bytes: 0,
            started,
        });
        if retry {
            batch.from = from.clone();
        }
        // For a prolonged outage keep a single Loro delta instead of
        // accumulating an unbounded list of buffers. Undo steps live in
        // the document and retain their own versions.
        let fold = retry || batch.updates.len() >= 256 || batch.bytes >= 8 * 1024 * 1024 && batch.updates.len() > 1;
        let delta = if fold {
            batch.updates.clear();
            batch.snapshot = None;
            batch.bytes = 0;
            doc.missing_from(&batch.from.version)
        } else {
            doc.missing_from(&from.version)
        };
        batch.bytes += delta.len();
        batch.updates.push(delta);
        batch.upto = upto;
        if let Some(data) = snapshot {
            batch.snapshot = Some((batch.updates.len(), data));
        }
        tracing::debug!(target: "studio::edits", rows = batch.updates.len(), bytes = batch.bytes,
            snapshot_bytes = batch.snapshot.as_ref().map_or(0, |(_, data)| data.len()),
            age_ms = batch.started.elapsed().as_millis(), "waiting for history");
        schedule
    }

    pub fn take(&self) -> Batch {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .next
            .take()
            .expect("one writer job per batch")
    }

    pub fn written(&self) {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        queue.since = queue.next.as_ref().map(|batch| batch.started);
    }

    pub fn age(&self) -> Option<Duration> {
        self.0.try_lock().ok()?.since.map(|since| since.elapsed())
    }
}
