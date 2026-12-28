//! A pending recording participates in the existing media loading
//! notifications, including after restarting with just the recipe.
use super::{Render, pending};
use media::{Loading, MediaError, MediaId, MediaInfo, MediaStore, MediaStoreRef};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use time::SampleRate;

#[derive(Default)]
struct State {
    pending: BTreeMap<PathBuf, Option<String>>,
    ended: u64,
    wake: Vec<Arc<dyn Fn() + Send + Sync>>,
}
#[derive(Default)]
struct Loads {
    state: Mutex<State>,
    changed: Condvar,
}

pub struct GlueFiles {
    inner: MediaStoreRef,
    loads: Arc<Loads>,
    folder: Mutex<PathBuf>,
    next: std::sync::OnceLock<std::sync::mpsc::Sender<PathBuf>>,
    render: Render,
    make: fn(SampleRate) -> MediaStoreRef,
    jobs: Option<jobs::JobsRef>,
}

impl Loads {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn finish(&self, path: PathBuf, result: Result<(), String>) {
        let wake = {
            let mut state = self.lock();
            if let Err(why) = result {
                state.pending.insert(path, Some(why));
            } else {
                state.pending.remove(&path);
            }
            state.ended += 1;
            state.wake.clone()
        };
        self.changed.notify_all();
        for wake in wake {
            wake()
        }
    }
}

/// Wrap the playback store. Recovery has an independent reader at the
/// original rate and cannot follow a change of song midway through a job.
pub fn with_glue_files(
    inner: MediaStoreRef,
    render: Render,
    make: fn(SampleRate) -> MediaStoreRef,
    jobs: Option<jobs::JobsRef>,
) -> GlueFiles {
    GlueFiles {
        inner,
        loads: Arc::default(),
        folder: Mutex::new(PathBuf::from(".")),
        next: Default::default(),
        render,
        make,
        jobs,
    }
}

impl GlueFiles {
    fn writer(&self) -> &std::sync::mpsc::Sender<PathBuf> {
        self.next.get_or_init(|| {
            let (next, asked) = std::sync::mpsc::channel::<PathBuf>();
            let worker = self.loads.clone();
            let playback = self.inner.clone();
            let (make, render, jobs) = (self.make, self.render, self.jobs.clone());
            let _ = std::thread::Builder::new().name("printing glue".into()).spawn(move || {
                for path in asked {
                    let result = pending::complete(&path, render, &playback, make, jobs.as_ref());
                    if let Err(why) = &result {
                        tracing::warn!(%why, "glue recording remains pending");
                    }
                    worker.finish(path, result);
                }
            });
            next
        })
    }

    fn ask(&self, id: &MediaId, wait: bool) -> Result<bool, MediaError> {
        if !id.0.contains("Glue-") {
            return Ok(false);
        }
        let folder = self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(path) = pending::pending(id, &folder) else {
            return Ok(false);
        };
        let failed = |why| MediaError::Unreadable { id: id.clone(), why };
        let mut state = self.loads.lock();
        if !state.pending.contains_key(&path) {
            if path.exists() {
                return Ok(false);
            }
            self.writer()
                .send(path.clone())
                .map_err(|_| failed("Glue writer unavailable".into()))?;
            state.pending.insert(path.clone(), None);
        }
        loop {
            match state.pending.get(&path) {
                None => return Ok(false),
                Some(Some(why)) => return Err(failed(why.clone())),
                Some(None) if !wait => return Ok(true),
                Some(None) => state = self.loads.changed.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner),
            }
        }
    }
}

impl GlueFiles {
    /// Wait for a pending print on a synchronous read.
    /// # Errors
    /// A failed print or an unreadable source.
    pub fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError> {
        self.ask(&id, true)?;
        self.inner.load(id)
    }
    pub fn audio(&self, id: MediaId) -> Option<Arc<media::Decoded>> {
        self.inner.audio(id)
    }
    pub fn set_folder(&self, folder: String) {
        *self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = PathBuf::from(&folder);
        self.inner.set_folder(folder);
    }
    pub fn stream(&self, id: MediaId, from: u64, way: media::Way) -> Option<Arc<media::Window>> {
        if self.ask(&id, false).ok()? {
            return None;
        }
        self.inner.stream(id, from, way)
    }
    pub fn underruns(&self) -> u64 {
        self.inner.underruns()
    }
    /// Open the finished file at its original rate.
    /// # Errors
    /// A failed print or an unreadable source.
    pub fn read(&self, id: MediaId) -> Result<Box<dyn media::Frames>, MediaError> {
        self.ask(&id, true)?;
        self.inner.read(id)
    }
    pub fn availability(&self, id: MediaId) -> media::Availability {
        match self.ask(&id, false) {
            Ok(true) => media::Availability::Here,
            Err(_) => media::Availability::Offline,
            Ok(false) => self.inner.availability(id),
        }
    }
    pub fn load_later(&self, id: MediaId) -> Loading {
        match self.ask(&id, false) {
            Ok(true) => Loading::Pending,
            Err(why) => Loading::Failed { why },
            Ok(false) => self.inner.load_later(id),
        }
    }
    pub fn on_loaded(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.loads.lock().wake.push(wake.clone());
        self.inner.on_loaded(wake);
    }
    pub fn loads_pending(&self) -> usize {
        self.inner.loads_pending() + self.loads.lock().pending.values().filter(|x| x.is_none()).count()
    }
    pub fn loads_ended(&self) -> u64 {
        self.inner.loads_ended() + self.loads.lock().ended
    }
    pub fn wait_loaded(&self, most: Duration) -> bool {
        let start = std::time::Instant::now();
        let (guard, timeout) = self
            .loads
            .changed
            .wait_timeout_while(self.loads.lock(), most, |s| s.pending.values().any(Option::is_none))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(guard);
        !timeout.timed_out() && self.inner.wait_loaded(most.saturating_sub(start.elapsed()))
    }
}
