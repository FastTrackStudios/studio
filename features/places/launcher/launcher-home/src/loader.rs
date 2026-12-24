//! A setlist's songs read off the window's thread, in priority order.
//!
//! Opening a setlist shows its Overview at once from the setlist's own
//! information ([`running_order`](crate::running_order) without charts: the
//! setlist file and each song's `.song`). Each song's session (megabytes:
//! its chart, its lighting) is read here, on a thread of its own: the song
//! shown first, then the songs after it, then those before. Showing another
//! song moves it to the front. What's read comes back to the window
//! ([`SongLoader::arrived`]): Chart and Lyrics show it, and a row the
//! `.song` left without key, tempo or length takes them from its chart
//! ([`fill_from`](crate::fill_from)).
//!
//! Ported from the iPhone app's own (apps/studio-ios/src/song_loader.rs).

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use launcher_model::RunningOrder;
use setlist::SetlistId;

use crate::files::SongFiles;
use crate::{SongRead, read_song};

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
    /// The reader, started on `files`, waiting for a setlist.
    pub fn start(files: Arc<dyn SongFiles + Send + Sync>) -> SongLoader {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
        });
        let (send, arrived) = mpsc::channel();
        let reader = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("setlist songs".into())
            .spawn(move || read_all(&*files, &reader, &send));
        if let Err(why) = spawned {
            tracing::warn!(%why, "home: no thread to read the setlist's songs; Chart waits");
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
        self.open_but(order, first, |_| false);
    }

    /// [`open`](Self::open), but the songs `had` already: the same set
    /// after a change.
    pub fn open_but(&self, order: &RunningOrder, first: usize, had: impl Fn(usize) -> bool) {
        let count = order.songs().len();
        let mut queue = self.queue();
        queue.opening += 1;
        queue.order = Some(Arc::new(order.clone()));
        queue.wanted = priority(first, count).filter(|song| !had(*song)).collect();
        drop(queue);
        self.shared.wake.notify_one();
    }

    /// Song `song` wanted next, ahead of the rest (it's shown, or played).
    pub fn show(&self, song: usize) {
        let mut queue = self.queue();
        let Some(count) = queue.order.as_ref().map(|order| order.songs().len()) else {
            return;
        };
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
fn read_all(files: &dyn SongFiles, shared: &Shared, send: &mpsc::Sender<Arrived>) {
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
        let _span = tracing::info_span!("home.read_song", song).entered();
        let Some(read) = read_song(files, &order, song) else { continue };
        if shared.queue.lock().unwrap_or_else(PoisonError::into_inner).opening != opening {
            continue;
        }
        if send
            .send(Arrived {
                setlist: order.id.clone(),
                song,
                read,
            })
            .is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Disk;
    use launcher_model::{Row, RowKind};
    use std::time::{Duration, Instant};

    /// A set of three songs whose folders aren't there: each reads at once,
    /// saying so.
    fn order() -> RunningOrder {
        let rows = (0..3)
            .map(|n| Row {
                entry: setlist::EntryId(n),
                what: RowKind::Song {
                    number: n as usize + 1,
                    artist: None,
                    key: None,
                    tempo: None,
                    length: None,
                    folder: Some(format!("/nowhere/song {n}")),
                },
                title: format!("Song {n}"),
                notes: String::new(),
                segue: false,
                art: None,
            })
            .collect();
        RunningOrder {
            id: SetlistId("set".into()),
            name: "Set".into(),
            detail: String::new(),
            venue: String::new(),
            notes: String::new(),
            rows,
            cued: false,
            facts: launcher_model::SetFacts::default(),
            teams: Vec::new(),
            lights: Vec::new(),
            rigs: Vec::new(),
        }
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
        let loader = SongLoader::start(Arc::new(Disk));
        loader.open(&order(), 1);
        assert_eq!(all(&loader, 3), [1, 2, 0]);
        assert!(!loader.busy());
    }

    #[test]
    fn a_song_shown_meanwhile_jumps_the_queue_and_a_new_opening_drops_the_old() {
        let order = order();
        // No reader: the queue alone.
        let (_send, arrived) = mpsc::channel();
        let idle = SongLoader {
            shared: Arc::new(Shared {
                queue: Mutex::new(Queue::default()),
                wake: Condvar::new(),
            }),
            arrived,
        };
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
        let loader = SongLoader::start(Arc::new(Disk));
        loader.open(&order, 0);
        loader.close();
        std::thread::sleep(Duration::from_millis(200));
        assert!(loader.arrived().is_empty(), "an opening closed: its reads dropped");
    }

    #[test]
    fn a_song_still_being_read_shows_its_head_and_its_read_fills_its_row() {
        let order = order();
        let coming = crate::coming(&order, 1).expect("a song");
        assert!(
            coming.loading && coming.none.as_deref().is_some_and(|words| words.contains("Song 1")),
            "{coming:?}"
        );
        assert_eq!(coming.entry, Some(setlist::EntryId(1)));
        assert!(order.rows.iter().all(crate::wants_chart), "no key, tempo or length yet");
        let loader = SongLoader::start(Arc::new(Disk));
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
        assert!(first.read.none.is_some() && !first.read.loading, "{:?}", first.read.none);
        let mut row = order.rows[2].clone();
        let read = SongRead {
            page: chart::ChartPage {
                key: Some("D".into()),
                tempo: Some(120.0),
                ..chart::ChartPage::default()
            },
            ..first.read
        };
        assert!(crate::fill_from(&mut row, &read), "its key and tempo, from its chart");
        assert!(
            matches!(&row.what, RowKind::Song { key: Some(key), tempo: Some(_), .. } if key == "D"),
            "{row:?}"
        );
        assert!(!crate::fill_from(&mut row, &read), "nothing new the second time");
    }
}
