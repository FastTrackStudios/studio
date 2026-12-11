//! A setlist's songs read off the window's thread, in priority order.
//!
//! Opening a setlist shows its Overview at once from the setlist's own
//! information (`library::running_order`: the setlist file and each song's
//! `.song`). Each song's session (megabytes: its chart, its lighting) is
//! read here, on a thread of its own: the song shown first, then the songs
//! after it, then those before. Showing another song moves it to the front.
//! What's read comes back to the window ([`SongLoader::arrived`]): Chart and
//! Lyrics show it, and a row the `.song` left without key, tempo or length
//! takes them from its chart.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use launcher_model::RunningOrder;
use setlist::SetlistId;

use crate::library::{self, SongRead};

/// A song read: which, of which setlist, and what it says.
#[derive(Debug)]
pub struct Arrived {
    pub setlist: SetlistId,
    /// Its place among the set's songs, from 0.
    pub song: usize,
    pub read: SongRead,
}

/// What's left to read, for the setlist open.
#[derive(Default)]
struct Queue {
    order: Option<Arc<RunningOrder>>,
    /// Bumped by each opening: a read for an earlier one is dropped.
    opening: u64,
    wanted: VecDeque<usize>,
    stop: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

/// The reader thread and what it sends back. Dropped: the thread stops
/// after the song it's on.
pub struct SongLoader {
    shared: Arc<Shared>,
    arrived: mpsc::Receiver<Arrived>,
}

impl SongLoader {
    /// The reader, started, waiting for a setlist.
    pub fn start() -> SongLoader {
        let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), wake: Condvar::new() });
        let (send, arrived) = mpsc::channel();
        let reader = shared.clone();
        let spawned = std::thread::Builder::new().name("setlist songs".into()).spawn(move || read_all(&reader, &send));
        if let Err(why) = spawned {
            tracing::warn!(%why, "studio-ios: no thread to read the setlist's songs; Chart waits");
        }
        SongLoader { shared, arrived }
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `order` opened, song `first` shown: everything wanted from it, the
    /// songs after it next, then those before. What was wanted for the
    /// setlist before is dropped.
    pub fn open(&self, order: &RunningOrder, first: usize) {
        let count = order.songs().len();
        let mut queue = self.queue();
        queue.opening += 1;
        queue.order = Some(Arc::new(order.clone()));
        queue.wanted = priority(first, count).collect();
        drop(queue);
        self.shared.wake.notify_one();
    }

    /// Song `song` wanted next, ahead of the rest (it's shown, or played).
    pub fn show(&self, song: usize) {
        let mut queue = self.queue();
        let Some(count) = queue.order.as_ref().map(|order| order.songs().len()) else { return };
        if song >= count {
            return;
        }
        queue.wanted.retain(|wanted| *wanted != song);
        queue.wanted.push_front(song);
        drop(queue);
        self.shared.wake.notify_one();
    }

    /// Nothing more read for the setlist open (another place is shown).
    pub fn close(&self) {
        let mut queue = self.queue();
        queue.opening += 1;
        queue.order = None;
        queue.wanted.clear();
    }

    /// The songs read since last asked, in the order they were read.
    pub fn arrived(&self) -> Vec<Arrived> {
        self.arrived.try_iter().collect()
    }

    /// Whether anything is left to read.
    pub fn busy(&self) -> bool {
        !self.queue().wanted.is_empty()
    }
}

impl Drop for SongLoader {
    fn drop(&mut self) {
        self.queue().stop = true;
        self.shared.wake.notify_one();
    }
}

/// The order songs are read in: `first`, those after it, those before.
fn priority(first: usize, count: usize) -> impl Iterator<Item = usize> {
    let first = first.min(count.saturating_sub(1));
    (first..count).chain(0..first)
}

/// The reader's loop: the front song read, sent back while its opening is
/// still the latest; until stopped.
fn read_all(shared: &Shared, send: &mpsc::Sender<Arrived>) {
    loop {
        let (order, opening, song) = {
            let mut queue = shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if queue.stop {
                    return;
                }
                if let (Some(order), Some(song)) = (queue.order.clone(), queue.wanted.front().copied()) {
                    queue.wanted.pop_front();
                    break (order, queue.opening, song);
                }
                queue = shared.wake.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let _span = tracing::info_span!("studio_ios.read_song", song).entered();
        let Some(read) = library::read_song(&order, song) else { continue };
        if shared.queue.lock().unwrap_or_else(PoisonError::into_inner).opening != opening {
            continue;
        }
        if send.send(Arrived { setlist: order.id.clone(), song, read }).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Folders;
    use std::time::{Duration, Instant};

    fn made_up() -> (tempfile::TempDir, RunningOrder) {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::in_root(root.path());
        library::give_made_up(&folders, 20_000).unwrap();
        let id = library::setlist_named(&folders, library::MADE_UP_SET).unwrap();
        (root, library::running_order(&folders, &id).unwrap())
    }

    fn all(loader: &SongLoader, count: usize) -> Vec<usize> {
        let started = Instant::now();
        let mut got = Vec::new();
        while got.len() < count {
            assert!(started.elapsed() < Duration::from_secs(10), "read so far: {got:?}");
            got.extend(loader.arrived().into_iter().map(|arrived| arrived.song));
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    #[test]
    fn the_song_shown_is_read_first_then_those_after_then_those_before() {
        assert_eq!(priority(1, 3).collect::<Vec<_>>(), [1, 2, 0]);
        assert_eq!(priority(0, 3).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(priority(9, 3).collect::<Vec<_>>(), [2, 0, 1], "past the end: the last");
        assert_eq!(priority(0, 0).count(), 0);
        let (_root, order) = made_up();
        let loader = SongLoader::start();
        loader.open(&order, 1);
        assert_eq!(all(&loader, 3), [1, 2, 0]);
        assert!(!loader.busy());
    }

    #[test]
    fn a_song_shown_meanwhile_jumps_the_queue_and_a_new_opening_drops_the_old() {
        let (_root, order) = made_up();
        // No reader: the queue alone.
        let (_send, arrived) = mpsc::channel();
        let idle = SongLoader { shared: Arc::new(Shared { queue: Mutex::new(Queue::default()), wake: Condvar::new() }), arrived };
        idle.show(1);
        assert!(idle.queue().wanted.is_empty(), "no setlist open: nothing wanted");
        idle.open(&order, 0);
        idle.show(2);
        assert_eq!(idle.queue().wanted, [2, 0, 1]);
        idle.show(9);
        assert_eq!(idle.queue().wanted, [2, 0, 1], "no such song");
        idle.close();
        assert!(!idle.busy());
        // A reader: closed meanwhile, nothing more comes.
        let loader = SongLoader::start();
        loader.open(&order, 0);
        loader.close();
        std::thread::sleep(Duration::from_millis(200));
        assert!(loader.arrived().is_empty(), "an opening closed: its reads dropped");
    }

    #[test]
    fn the_overview_is_whole_from_the_song_files_before_any_session_is_read() {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::in_root(root.path());
        library::give_made_up(&folders, 20_000).unwrap();
        for (n, (song, _)) in library::MADE_UP.iter().enumerate() {
            let folder = folders.songs.join(song);
            let id = song.to_lowercase().replace(' ', "-");
            std::fs::write(folder.join(format!("{song}.song")), format!("version 1\nid {id}\ntitle \"{song}\"\nsession \".\"\nkey D\ntempo {}\nlength 200.5\n", 100 + n)).unwrap();
            // Its session unreadable: anything that read it would find nothing.
            std::fs::write(library::session_file(&folder).unwrap(), "not a session").unwrap();
        }
        let id = library::setlist_named(&folders, library::MADE_UP_SET).unwrap();
        let order = library::running_order(&folders, &id).unwrap();
        let facts: Vec<(Option<String>, Option<f64>, Option<f64>)> = order
            .songs()
            .iter()
            .map(|row| match &row.what {
                launcher_model::RowKind::Song { key, tempo, length, .. } => (key.clone(), *tempo, *length),
                _ => unreachable!("songs"),
            })
            .collect();
        assert_eq!(facts, [0, 1, 2].map(|n| (Some("D".to_owned()), Some(100.0 + f64::from(n)), Some(200.5))), "the Overview's rows, from the .song files alone");
        assert!(order.rows.iter().all(|row| !library::wants_chart(row)));
        // Chart, meanwhile: the song's head, and that it's coming.
        let coming = library::coming(&order, 1).unwrap();
        assert!(coming.loading && coming.none.as_deref().is_some_and(|words| words.contains("Paper Boats")), "{coming:?}");
        assert_eq!(coming.sheet.tempo, Some(101.0));
        // The sessions come after, off this thread (here, saying they don't read).
        let loader = SongLoader::start();
        loader.open(&order, 2);
        let started = Instant::now();
        let first = loop {
            if let Some(first) = loader.arrived().into_iter().next() {
                break first;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(first.song, 2, "the song shown first");
        assert!(first.read.none.is_some(), "{:?}", first.read.none);
    }
}
