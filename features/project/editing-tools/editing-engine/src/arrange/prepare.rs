//! Read just the requested parts of recordings. Share the results with
//! each arranger for this open song. Reading a long WAV must never pin
//! the whole file in the playback cache.
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use item::Item;
use item_editing::ArrangeError;
use media::{MediaId, MediaStore as _, MediaStoreRef};

use super::{Together, analysis::Analysis, as_recorded};
use crate::{EditingEngine, Work, cache::Cache};

#[derive(Clone)]
pub struct Preparation {
    media: MediaStoreRef,
    rate: f64,
    folder: Arc<Mutex<String>>,
    cache: Cache,
    // A request only consults the original items from its immutable snapshot.
    hits: std::collections::HashMap<item::ItemId, std::sync::Weak<Analysis>>,
}

impl Preparation {
    #[must_use]
    pub fn new(media: MediaStoreRef, rate: u32, folder: Arc<Mutex<String>>) -> Self {
        Self {
            media,
            rate: f64::from(rate),
            folder,
            cache: Cache::default(),
            hits: Default::default(),
        }
    }

    pub fn clear(&self) {
        self.cache.clear()
    }

    fn folder(&self) -> PathBuf {
        self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().into()
    }

    fn eligible(&self, item: &Item) -> bool {
        item.kind == audio_item::KIND && item.length > 0. && item.length * self.rate <= 1_500_000.
    }

    fn get(&self, folder: &Path, item: &Item, resume: &dyn Fn() -> bool) -> Option<Arc<Analysis>> {
        if !self.eligible(item) {
            return None;
        }
        let key = self.cache.key(folder, item, self.rate, resume)?;
        self.cache.get(folder, key)
    }

    pub fn prepare(&self, item: &Item, tempo: &tempo_map::TempoMap, resume: &dyn Fn() -> bool) {
        if !self.eligible(item) || !resume() {
            return;
        }
        let folder = self.folder();
        let Some(key) = self.cache.key(&folder, item, self.rate, resume) else {
            return;
        };
        if self.cache.get(&folder, key).is_some() || !resume() {
            return;
        }
        let Some(source) = editing::service::source_of(item) else { return };
        let Ok(file) = self.media.read(MediaId(source.into())) else {
            return;
        };
        if f64::from(file.rate()) != self.rate {
            return;
        }
        drop(file);
        let Ok(heard) = crate::audio::read(&self.media, &[as_recorded(item)], (item.position, item.end()), self.rate) else {
            return;
        };
        let Some(data) = Analysis::measure(&heard, tempo, item.end(), resume) else {
            return;
        };
        if resume() && folder == self.folder() && self.cache.key(&folder, item, self.rate, resume) == Some(key) {
            let _ = self.cache.store(&folder, key, Arc::new(data));
        }
    }
}

impl EditingEngine {
    #[must_use]
    pub fn with_preparation(mut self, prepared: Preparation) -> Self {
        self.prepared = Some(prepared);
        self
    }

    pub(crate) fn measured(&self, item: &Item) -> Option<Arc<Analysis>> {
        let prep = self.prepared.as_ref()?;
        if let Some(hit) = prep.hits.get(&item.id).and_then(std::sync::Weak::upgrade) {
            return Some(hit);
        }
        prep.get(&prep.folder(), item, &|| true)
    }

    pub(super) fn prepare_missing(&mut self, tempo: &tempo_map::TempoMap, sets: &[Together]) -> Result<(), ArrangeError> {
        let Some(prep) = &mut self.prepared else { return Ok(()) };
        let folder = prep.folder();
        let missing: Vec<_> = sets
            .iter()
            .flat_map(|set| &set.heard)
            .filter(|item| {
                if let Some(hit) = prep.get(&folder, item, &|| false) {
                    prep.hits.insert(item.id, Arc::downgrade(&hit));
                    false
                } else {
                    prep.eligible(item)
                }
            })
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let work = Mutex::new(Work::start(self.jobs.as_ref(), "Analysing audio".into(), missing.len() as u64));
        let index = AtomicUsize::new(0);
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let running = || !cancelled.load(Ordering::Relaxed);
        let longest = missing
            .iter()
            .map(|item| (item.length * prep.rate) as usize)
            .max()
            .unwrap_or_default();
        let workers = (1_500_000 / longest.max(1)).clamp(1, 4).min(missing.len());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while running() {
                        let Some(item) = missing.get(index.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        prep.prepare(item, tempo, &running);
                        if work.lock().unwrap_or_else(std::sync::PoisonError::into_inner).step().is_err() {
                            cancelled.store(true, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        if running() {
            Ok(())
        } else {
            Err(super::nothing("Analysis cancelled"))
        }
    }
}

/// One pending list, replaced when a newer edit arrives. A fader move
/// shares the item list and never wakes this worker.
pub struct Worker {
    pending: Arc<Mutex<Option<(item::Items, tempo_map::TempoMap)>>>,
    seen: Mutex<Option<item::Items>>,
    wake: std::sync::mpsc::SyncSender<()>,
    pub preparation: Preparation,
}

impl Preparation {
    pub fn start(&self, idle: impl Fn() -> bool + Send + 'static, lower: fn() -> bool) -> Worker {
        let (wake, receiver) = std::sync::mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None::<(item::Items, tempo_map::TempoMap)>));
        let weak = Arc::downgrade(&pending);
        let preparation = self.clone();
        let _ = std::thread::Builder::new().name("clip analysis".into()).spawn(move || {
            let _ = lower();
            while receiver.recv().is_ok() {
                let Some((items, tempo)) = weak.upgrade().and_then(|p| p.lock().ok()?.take()) else {
                    continue;
                };
                let resume = || loop {
                    if !weak.upgrade().is_some_and(|p| p.lock().is_ok_and(|latest| latest.is_none())) {
                        return false;
                    }
                    if idle() {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                };
                for item in items.all().iter().filter(|i| i.kind == audio_item::KIND) {
                    if !resume() {
                        break;
                    }
                    preparation.prepare(item, &tempo, &resume);
                }
            }
        });
        Worker {
            pending,
            seen: Mutex::default(),
            wake,
            preparation: self.clone(),
        }
    }
}

impl Worker {
    pub fn want(&self, project: &project::ProjectState) {
        let items = &project.items;
        let Ok(mut seen) = self.seen.lock() else { return };
        if seen.as_ref().is_some_and(|old| old.shares(items)) {
            return;
        }
        *seen = Some(items.clone());
        *self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((items.clone(), project.tempo.clone()));
        let _ = self.wake.try_send(());
    }
    pub fn forget(&self) {
        self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        self.preparation.clear();
    }
}
