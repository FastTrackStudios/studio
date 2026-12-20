//! Cross-instance spectrum sharing.
//!
//! Pro-Q 4's SC/Ext mode can display the spectrum of *another* plugin instance.
//! Plugins all load into one host process, so a process-global registry keyed by
//! instance id is enough: each instance publishes its latest post-EQ dB spectrum
//! and frequency axis, and any other instance can read a published snapshot.
//!
//! The registry holds `Arc<SharedSpectrum>` per instance; each `SharedSpectrum`
//! double-buffers a dB vector behind a short lock — publishing copies in,
//! reading copies out. Instance ids must be unique per instance.

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

/// Stable identifier for a plugin instance.
pub type InstanceId = u64;

/// Control-thread access to an engine instance. Callbacks capture only the
/// parameter mailboxes, never the analyzer that owns this registration.
pub struct InstanceControls {
    /// End frame of the latest rendered block, applied delay and sample rate.
    pub timing: Box<dyn Fn() -> (u64, u32, f64) + Send + Sync>,
    pub speakers: Box<dyn Fn() -> &'static [&'static str] + Send + Sync>,
    pub mask: Box<dyn Fn(usize) -> Option<u16> + Send + Sync>,
    pub select: Box<dyn Fn(usize, u16) -> bool + Send + Sync>,
    pub values: Box<dyn Fn() -> crate::stage::Values + Send + Sync>,
    pub set: Box<dyn Fn(usize, f64) -> bool + Send + Sync>,
    pub learn: Box<dyn Fn(Option<usize>) -> bool + Send + Sync>,
    pub forget: Box<dyn Fn(usize) + Send + Sync>,
    pub learning: Box<dyn Fn() -> Option<usize> + Send + Sync>,
}

pub fn controls(id: InstanceId) -> Option<Arc<InstanceControls>> {
    get(id)?.controls.lock().clone()
}

pub fn attach_controls(id: InstanceId, controls: InstanceControls) {
    if let Some(entry) = get(id) {
        *entry.controls.lock() = Some(Arc::new(controls));
    }
}

/// A published spectrum slot, shared between a publisher and any readers.
#[derive(Default)]
pub struct SharedSpectrum {
    inner: Mutex<SharedInner>,
    controls: Mutex<Option<Arc<InstanceControls>>>,
    pub(super) analyzer: Mutex<std::sync::Weak<super::Analyzer>>,
}

#[derive(Default, Clone)]
struct SharedInner {
    /// Display label (e.g. track name) for the UI's source picker.
    label: String,
    /// Latest post-EQ dB spectrum.
    db: Vec<f32>,
    /// Frequency (Hz) for each dB bin.
    freq_hz: Vec<f32>,
    /// Bumped on every publish so readers can detect staleness.
    generation: u64,
}

impl SharedSpectrum {
    /// Replace the published spectrum.
    pub fn publish(&self, label: &str, db: &[f32], freq_hz: &[f32]) {
        let mut inner = self.inner.lock();
        if inner.label != label {
            inner.label = label.to_string();
        }
        inner.db.clear();
        inner.db.extend_from_slice(db);
        inner.freq_hz.clear();
        inner.freq_hz.extend_from_slice(freq_hz);
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// Copy the latest spectrum out into `db_out` / `freq_out`. Returns the
    /// publish generation (0 if never published).
    pub fn read_into(&self, db_out: &mut Vec<f32>, freq_out: &mut Vec<f32>) -> u64 {
        let inner = self.inner.lock();
        db_out.clear();
        db_out.extend_from_slice(&inner.db);
        freq_out.clear();
        freq_out.extend_from_slice(&inner.freq_hz);
        inner.generation
    }

    pub(super) fn set_label(&self, label: &str) {
        self.inner.lock().label = label.to_owned();
    }

    /// Current display label.
    pub fn label(&self) -> String {
        self.inner.lock().label.clone()
    }
}

// layout:allow(static) the cross-instance analyser registry, ported as it was; a real shared mutable instance, to be handed in by the assembly when the processor lands
static REGISTRY: Lazy<Mutex<HashMap<InstanceId, Arc<SharedSpectrum>>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Register (or fetch the existing) shared slot for an instance.
pub fn register(id: InstanceId) -> Arc<SharedSpectrum> {
    let mut reg = REGISTRY.lock();
    reg.entry(id).or_insert_with(|| Arc::new(SharedSpectrum::default())).clone()
}

/// Remove an instance's slot (call on plugin teardown).
pub fn unregister(id: InstanceId) {
    REGISTRY.lock().remove(&id);
}

/// Fetch another instance's slot for reading, if it exists.
pub fn get(id: InstanceId) -> Option<Arc<SharedSpectrum>> {
    REGISTRY.lock().get(&id).cloned()
}

/// A display may drive a source whose own editor is closed. The registry
/// holds only a weak reference so closing the instance retires the slot.
pub fn analyzer(id: InstanceId) -> Option<Arc<super::Analyzer>> {
    get(id)?.analyzer.lock().upgrade()
}

/// List `(id, label)` of all instances other than `exclude`, for the source picker.
pub fn list_others(exclude: InstanceId) -> Vec<(InstanceId, String)> {
    REGISTRY
        .lock()
        .iter()
        .filter(|(id, _)| **id != exclude)
        .map(|(id, slot)| (*id, slot.label()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_then_read_across_handles() {
        let a = register(42);
        let b = get(42).expect("registered");
        a.publish("track A", &[-3.0, -6.0], &[100.0, 200.0]);
        let mut db = Vec::new();
        let mut fz = Vec::new();
        let generation = b.read_into(&mut db, &mut fz);
        assert_eq!(db, vec![-3.0, -6.0]);
        assert_eq!(fz, vec![100.0, 200.0]);
        assert!(generation >= 1);
        unregister(42);
        assert!(get(42).is_none());
    }
}
