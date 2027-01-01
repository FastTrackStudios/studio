//! Model loading is control-side only. Re-read the file on every request
//! so replacing it, including a same-size edit, always takes effect.
use mic_modeling_dsp::MicModel;
use std::sync::{Arc, Mutex, Weak};

const BUDGET: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Models(Mutex<Vec<(Vec<u8>, MicModel)>>);

/// Render copies construct new providers. Drop the cache with the last
/// installed provider, including when the engine closes its project.
pub(super) fn shared() -> Arc<Models> {
    // layout:allow(static) read-only decoded models, held weakly: gone with the last provider
    static LIVE: Mutex<Weak<Models>> = Mutex::new(Weak::new());
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(models) = live.upgrade() {
        return models;
    }
    let models = Arc::new(Models::default());
    *live = Arc::downgrade(&models);
    models
}

impl Models {
    pub(super) fn decode(&self, bytes: Vec<u8>) -> Option<MicModel> {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = entries.iter().position(|(key, _)| *key == bytes) {
            let entry = entries.remove(i);
            let model = entry.1.clone();
            entries.push(entry);
            return Some(model);
        }
        let model = MicModel::from_bytes(&bytes).ok()?;
        let size = bytes.capacity() + model.kernel_bytes();
        if size <= BUDGET {
            let mut used = size;
            let mut keep = entries.len();
            for (key, saved) in entries.iter().rev() {
                used += key.capacity() + saved.kernel_bytes();
                if used > BUDGET {
                    break;
                }
                keep -= 1;
            }
            entries.drain(..keep);
            entries.push((bytes, model.clone()));
        }
        Some(model)
    }
}
