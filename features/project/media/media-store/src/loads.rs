//! Loading in the background: [`media::MediaStore::load_later`]'s side of
//! the store.
//!
//! A file asked for is queued once (asked again while it loads, the same
//! load) and decoded on one of the store's loading threads, never the
//! caller's: opening a session no longer waits for every short file and
//! every FLAC, MP3 or AIFF to decode. What a load ends in is held where
//! [`media::MediaStore::audio`] finds it, or kept as a failure to say for a
//! while (several players may wait for the one file), then tried again;
//! then everyone waiting is woken ([`media::MediaStore::on_loaded`]) and
//! [`Loads::wait`] returns when none is left.
//!
//! The threads hold the queue's state only weakly: dropping the store ends
//! them.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak, mpsc},
    time::{Duration, Instant},
};

use media::{Decoded, Loading, MediaError, MediaId};

/// What the store holds decoded, by the file's path: shared with its loading threads.
pub(crate) type Held = Arc<Mutex<HashMap<PathBuf, Arc<Decoded>>>>;

/// How many files are decoded at once.
const THREADS: usize = 2;

/// How long a load that failed is said to have, to everyone who asked; then,
/// or with the file written again, asking tries again.
const SAID_FAILED: Duration = Duration::from_secs(3);

/// A wake for whoever waits on loads.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// One file to load: where it's held, where it's read from (a proxy's
/// path, when only that is here), at the store's rate.
struct Job {
    key: PathBuf,
    read_from: PathBuf,
    id: MediaId,
    rate: u32,
    quality: crate::Quality,
}

#[derive(Default)]
struct State {
    pending: HashSet<PathBuf>,
    queued: std::collections::VecDeque<Job>,
    failed: HashMap<PathBuf, Failed>,
}

struct Failed {
    at: Instant,
    /// The file as it was, by its length and when it was written.
    file: Stamp,
    why: MediaError,
}

type Stamp = Option<(u64, std::time::SystemTime)>;

fn stamp(file: &std::path::Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The loads asked for and how they ended.
#[derive(Default)]
pub(crate) struct Loads {
    state: Mutex<State>,
    /// `state.pending`'s size, read without its lock (every offline block asks).
    count: std::sync::atomic::AtomicUsize,
    /// Loads ended since the store began.
    ended_count: std::sync::atomic::AtomicU64,
    ended: Condvar,
    jobs: Mutex<Option<mpsc::Sender<()>>>,
    wakes: Mutex<Vec<Wake>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Loads {
    /// Where the load of `id` (held at `key`, read from `read_from`) is:
    /// queued now if it isn't already, or just failed.
    pub(crate) fn ask(
        self: &Arc<Self>,
        held: &Held,
        key: PathBuf,
        read_from: PathBuf,
        id: MediaId,
        rate: u32,
        quality: crate::Quality,
    ) -> Loading {
        if lock(held).contains_key(&key) {
            return Loading::Ready;
        }
        let mut state = lock(&self.state);
        state.failed.retain(|_, failed| failed.at.elapsed() < SAID_FAILED);
        if let Some(failed) = state.failed.get(&key) {
            if failed.file == stamp(&read_from) {
                return Loading::Failed { why: failed.why.clone() };
            }
            state.failed.remove(&key);
        }
        if !state.pending.insert(key.clone()) {
            return Loading::Pending;
        }
        self.count.store(state.pending.len(), std::sync::atomic::Ordering::Release);
        state.queued.push_back(Job {
            key: key.clone(),
            read_from,
            id,
            rate,
            quality,
        });
        drop(state);
        let sent = {
            let mut jobs = lock(&self.jobs);
            let sender = jobs.get_or_insert_with(|| self.start(held));
            sender.send(()).is_ok()
        };
        if !sent {
            // No thread to load it: said as a failure, not left pending.
            let mut state = lock(&self.state);
            state.pending.remove(&key);
            state.queued.retain(|job| job.key != key);
            self.count.store(state.pending.len(), std::sync::atomic::Ordering::Release);
            return Loading::Failed {
                why: MediaError::Unreadable {
                    id: MediaId(key.display().to_string()),
                    why: "no thread to load it on".into(),
                },
            };
        }
        Loading::Pending
    }

    /// One wake per queued job. Preserve order within each deadline, even
    /// when a second seek supersedes the first before workers wake.
    pub(crate) fn prefer(&self, ids: &HashSet<MediaId>) {
        if ids.is_empty() || self.pending() == 0 {
            return;
        }
        lock(&self.state).queued.make_contiguous().sort_by_key(|job| !ids.contains(&job.id));
    }

    /// The loading threads, and the queue they take from.
    fn start(self: &Arc<Self>, held: &Held) -> mpsc::Sender<()> {
        let (sender, receiver) = mpsc::channel::<()>();
        let receiver = Arc::new(Mutex::new(receiver));
        for n in 0..THREADS {
            let (loads, held, receiver) = (Arc::downgrade(self), Arc::clone(held), Arc::clone(&receiver));
            let started = std::thread::Builder::new()
                .name(format!("media-load-{n}"))
                .spawn(move || work(&loads, &held, &receiver));
            if let Err(why) = started {
                tracing::warn!(%why, "no thread to load media on");
            }
        }
        sender
    }

    /// Loads asked for and not yet ended.
    pub(crate) fn pending(&self) -> usize {
        self.count.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Wait at most `most` for every load to end; whether none is left.
    pub(crate) fn wait(&self, most: Duration) -> bool {
        let until = Instant::now() + most;
        let mut state = lock(&self.state);
        while !state.pending.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.ended.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    pub(crate) fn ended_count(&self) -> u64 {
        self.ended_count.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn on_loaded(&self, wake: Wake) {
        lock(&self.wakes).push(wake);
    }

    /// `keys`' files came, or changed: a failure of theirs is forgotten,
    /// and whoever follows what loads follows again.
    pub(crate) fn came(&self, keys: &[PathBuf]) {
        {
            let mut state = lock(&self.state);
            for key in keys {
                state.failed.remove(key);
            }
            self.ended_count.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        let wakes = lock(&self.wakes).clone();
        for wake in wakes {
            wake();
        }
    }

    /// `key`'s load ended: its failure kept to say, the waiting woken.
    fn ended(&self, key: &PathBuf, failed: Option<Failed>) {
        {
            let mut state = lock(&self.state);
            state.pending.remove(key);
            if let Some(failed) = failed {
                state.failed.insert(key.clone(), failed);
            }
            // Ended before it's no longer pending: whoever reads that none
            // is pending, then how many ended, has it in one of the two.
            self.ended_count.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            self.count.store(state.pending.len(), std::sync::atomic::Ordering::Release);
        }
        self.ended.notify_all();
        let wakes = lock(&self.wakes).clone();
        for wake in wakes {
            wake();
        }
    }
}

/// A loading thread: takes jobs until the store is gone.
fn work(loads: &Weak<Loads>, held: &Held, receiver: &Mutex<mpsc::Receiver<()>>) {
    loop {
        let Ok(()) = lock(receiver).recv() else { return };
        let Some(loads) = loads.upgrade() else { return };
        let Some(job) = lock(&loads.state).queued.pop_front() else {
            continue;
        };
        let decoded = crate::decode(&job.read_from, job.rate, job.quality);
        match decoded {
            Ok(decoded) => {
                lock(held).insert(job.key.clone(), decoded);
                loads.ended(&job.key, None);
            }
            Err(why) => {
                let failed = Failed {
                    at: Instant::now(),
                    file: stamp(&job.read_from),
                    why: MediaError::Unreadable { id: job.id, why },
                };
                loads.ended(&job.key, Some(failed));
            }
        }
    }
}

#[test]
fn opening_seek_prefers_the_latest_deadline_without_losing_jobs() {
    let loads = Loads::default();
    for name in ["later", "now", "soon", "also now"] {
        lock(&loads.state).queued.push_back(Job {
            key: name.into(),
            read_from: name.into(),
            id: MediaId(name.into()),
            rate: 48000,
            quality: crate::Quality::Good,
        });
    }
    loads.count.store(4, std::sync::atomic::Ordering::Release);
    let prefer = |names: &[&str]| loads.prefer(&names.iter().map(|n| MediaId((*n).into())).collect());
    prefer(&["soon"]);
    prefer(&["now", "also now"]);
    let order = lock(&loads.state).queued.iter().map(|j| j.id.0.clone()).collect::<Vec<_>>();
    assert_eq!(order, ["now", "also now", "soon", "later"]);
}
