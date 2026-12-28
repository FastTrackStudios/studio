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
use jobs::Jobs as _;

#[derive(Clone)]
pub struct Preparation {
    media: MediaStoreRef,
    rate: f64,
    folder: Arc<Mutex<String>>,
    cache: Cache,
    // A request only consults the original items from its immutable snapshot.
    hits: std::collections::HashMap<item::ItemId, Arc<Analysis>>,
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

    /// Identify the source files of a rendered mix. A request can decline
    /// hashing a new file by returning false from the callback.
    pub fn fingerprint(&self, sources: &[String], resume: &dyn Fn() -> bool) -> Option<[u8; 32]> {
        let folder = self.folder();
        let mut hash = blake3::Hasher::new();
        for source in sources.iter().collect::<std::collections::BTreeSet<_>>() {
            hash.update(&self.cache.digest(&folder, &folder.join(source), resume)?);
        }
        Some(*hash.finalize().as_bytes())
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
        if self.cache.present(&folder, key) || !resume() {
            return;
        }
        let Some(data) = self.range(item, tempo, resume) else { return };
        if resume() && folder == self.folder() && self.cache.key(&folder, item, self.rate, resume) == Some(key) {
            let _ = self.cache.store(&folder, key, Arc::new(data));
        }
    }

    fn range(&self, item: &Item, tempo: &tempo_map::TempoMap, resume: &dyn Fn() -> bool) -> Option<Analysis> {
        let source = editing::service::source_of(item)?;
        let file = self.media.read(MediaId(source.into())).ok()?;
        if f64::from(file.rate()) != self.rate {
            return None;
        }
        drop(file);
        let heard = crate::audio::read(&self.media, &[as_recorded(item)], (item.position, item.end()), self.rate).ok()?;
        Analysis::measure(&heard, tempo, item.end(), resume)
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
        if let Some(hit) = prep.hits.get(&item.id).cloned() {
            return Some(hit);
        }
        prep.get(&prep.folder(), item, &|| true)
    }

    pub(super) fn prepare_missing(
        &mut self,
        tempo: &tempo_map::TempoMap,
        sets: &[Together],
        work: &mut Work<'_>,
    ) -> Result<(), ArrangeError> {
        let Some(prep) = &mut self.prepared else { return Ok(()) };
        let folder = prep.folder();
        let mut available = crate::cache::BUDGET;
        let missing: Vec<_> = sets
            .iter()
            .flat_map(|set| &set.heard)
            .filter(|item| {
                if let Some(hit) = prep.get(&folder, item, &|| false) {
                    if hit.bytes() <= available {
                        available -= hit.bytes();
                        prep.hits.insert(item.id, hit);
                    }
                    false
                } else {
                    prep.eligible(item)
                }
            })
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        work.total = missing.len() as u64 + 1;
        let board = work.jobs.zip(work.id);
        let work = Mutex::new(work);
        // A cold request must not hash a long take to read a short selection.
        // These values live for this request only. The idle worker owns
        // content validation and publication for subsequent edits.
        let cold = Mutex::new(Vec::new());
        let remaining = AtomicUsize::new(available);
        let index = AtomicUsize::new(0);
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let running = || !cancelled.load(Ordering::Relaxed) && !board.is_some_and(|(jobs, id)| jobs.is_cancelled(id));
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
                        if let Some(data) = prep.range(item, tempo, &running)
                            && remaining
                                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(data.bytes()))
                                .is_ok()
                        {
                            cold.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push((item.id, Arc::new(data)));
                        }
                        if work.lock().unwrap_or_else(std::sync::PoisonError::into_inner).step().is_err() {
                            cancelled.store(true, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        prep.hits
            .extend(cold.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner));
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
    last_change: Arc<Mutex<std::time::Instant>>,
    wake: std::sync::mpsc::SyncSender<()>,
    pub preparation: Preparation,
}

impl Preparation {
    pub fn start(
        &self,
        jobs: jobs::JobsRef,
        idle: impl Fn() -> bool + Send + 'static,
        lower: fn() -> bool,
        levels: impl Fn(&[track::TrackId], &dyn Fn() -> bool) + Send + 'static,
    ) -> Worker {
        let (wake, receiver) = std::sync::mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None::<(item::Items, tempo_map::TempoMap)>));
        let weak = Arc::downgrade(&pending);
        let last_change = Arc::new(Mutex::new(std::time::Instant::now()));
        let changed = last_change.clone();
        let preparation = self.clone();
        let _ = std::thread::Builder::new().name("clip analysis".into()).spawn(move || {
            if !lower() {
                tracing::debug!("clip analysis priority unavailable");
            }
            while receiver.recv().is_ok() {
                let Some((items, tempo)) = weak.upgrade().and_then(|p| p.lock().ok()?.take()) else {
                    continue;
                };
                let resume = || loop {
                    if !weak.upgrade().is_some_and(|p| p.lock().is_ok_and(|latest| latest.is_none())) {
                        return false;
                    }
                    if idle() && available(&changed, &jobs) {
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
                if resume() {
                    let tracks = items
                        .all()
                        .iter()
                        .filter(|item| item.kind == audio_item::KIND && !item.muted)
                        .map(|item| item.track)
                        .collect::<std::collections::BTreeSet<_>>();
                    levels(&tracks.into_iter().collect::<Vec<_>>(), &resume);
                }
            }
        });
        Worker {
            pending,
            seen: Mutex::default(),
            last_change,
            wake,
            preparation: self.clone(),
        }
    }
}

impl Worker {
    pub fn want(&self, project: &project::ProjectState) {
        // Even a fader gesture should pause a running measurement. Only
        // replacing items schedules another pass.
        *self.last_change.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = std::time::Instant::now();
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

/// Let a series of gestures finish. An export or any other foreground
/// job owns the disk until it releases its progress entry.
fn available(last_change: &Mutex<std::time::Instant>, jobs: &jobs::JobsRef) -> bool {
    use jobs::Jobs as _;
    let age = last_change.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elapsed();
    age >= std::time::Duration::from_millis(300) && jobs.list().is_empty()
}

#[test]
fn clip_preparation_yields_to_edits_and_foreground_jobs() {
    use jobs::Jobs as _;
    let jobs: jobs::JobsRef = Arc::new(jobs_fake::BoardJobs::new());
    let now = std::time::Instant::now();
    let change = Mutex::new(now);
    assert!(!available(&change, &jobs));
    *change.lock().unwrap() = now - std::time::Duration::from_secs(1);
    assert!(available(&change, &jobs));
    let id = jobs.start("Rendering".into(), 100, true);
    assert!(!available(&change, &jobs));
    jobs.finish(id);
    assert!(available(&change, &jobs));
}
