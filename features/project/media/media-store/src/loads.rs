//! Loading in the background: [`media::MediaStore::load_later`]'s side of
//! the store.
//!
//! A file asked for is queued once (asked again while it loads, the same
//! load) and decoded on one of the store's loading threads, never the
//! caller's: opening a session no longer waits for every short file and
//! every FLAC, MP3 or AIFF to decode. What a load ends in is held where
//! [`media::MediaStore::audio`] finds it, or kept as a failure to say once;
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

/// A wake for whoever waits on loads.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// One file to load: where it's held, where it's read from (a proxy's
/// path, when only that is here), at the store's rate.
struct Job {
    key: PathBuf,
    read_from: PathBuf,
    id: MediaId,
    rate: u32,
}

#[derive(Default)]
struct State {
    pending: HashSet<PathBuf>,
    failed: HashMap<PathBuf, MediaError>,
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
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
    wakes: Mutex<Vec<Wake>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Loads {
    /// Where the load of `id` (held at `key`, read from `read_from`) is:
    /// queued now if it isn't already, a failure said once.
    pub(crate) fn ask(self: &Arc<Self>, held: &Held, key: PathBuf, read_from: PathBuf, id: MediaId, rate: u32) -> Loading {
        if lock(held).contains_key(&key) {
            return Loading::Ready;
        }
        let mut state = lock(&self.state);
        if let Some(why) = state.failed.remove(&key) {
            return Loading::Failed { why };
        }
        if !state.pending.insert(key.clone()) {
            return Loading::Pending;
        }
        self.count.store(state.pending.len(), std::sync::atomic::Ordering::Release);
        drop(state);
        let job = Job {
            key: key.clone(),
            read_from,
            id,
            rate,
        };
        let sent = {
            let mut jobs = lock(&self.jobs);
            let sender = jobs.get_or_insert_with(|| self.start(held));
            sender.send(job).is_ok()
        };
        if !sent {
            // No thread to load it: said as a failure, not left pending.
            let mut state = lock(&self.state);
            state.pending.remove(&key);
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

    /// The loading threads, and the queue they take from.
    fn start(self: &Arc<Self>, held: &Held) -> mpsc::Sender<Job> {
        let (sender, receiver) = mpsc::channel::<Job>();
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
    fn ended(&self, key: &PathBuf, failed: Option<MediaError>) {
        {
            let mut state = lock(&self.state);
            state.pending.remove(key);
            if let Some(why) = failed {
                state.failed.insert(key.clone(), why);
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
fn work(loads: &Weak<Loads>, held: &Held, receiver: &Mutex<mpsc::Receiver<Job>>) {
    loop {
        let Ok(job) = lock(receiver).recv() else { return };
        let decoded = crate::decode(&job.read_from, job.rate);
        let Some(loads) = loads.upgrade() else { return };
        match decoded {
            Ok(decoded) => {
                lock(held).insert(job.key.clone(), decoded);
                loads.ended(&job.key, None);
            }
            Err(why) => loads.ended(&job.key, Some(MediaError::Unreadable { id: job.id, why })),
        }
    }
}
