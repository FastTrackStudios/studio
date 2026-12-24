//! Changes to the setlists kept off the window's thread: each is written
//! to the store by a thread of its own, in the order asked, and what the
//! setlists are after comes back to the window ([`Keeper::arrived`]). A
//! write reads and writes files, seconds on a network or FUSE drive.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use launcher_model::RunningOrder;
use launcher_model::editing::Shelf;
use setlist::{SetlistAction, SetlistId, SetlistStore, SetlistStoreRef};

use crate::files::SongFiles;

/// What to do: `actions`, all or up to the first refused, on `store`.
struct Job {
    store: SetlistStoreRef,
    actions: Vec<SetlistAction>,
    /// The set to show after: one just made.
    then: Option<SetlistId>,
    /// The set showing, read again.
    showing: Option<SetlistId>,
    lights: bool,
}

/// What the setlists are, once what was asked is done.
#[derive(Debug)]
pub struct Kept {
    pub shelf: Shelf,
    /// The set showing, as it is now.
    pub order: Option<RunningOrder>,
    /// Go here: the set just made.
    pub then: Option<SetlistId>,
    /// Why something wasn't kept, in words.
    pub refused: Option<String>,
    /// Whether anything was written.
    pub wrote: bool,
}

/// The thread that keeps changes. Dropped: it ends after what it has.
pub struct Keeper {
    jobs: mpsc::Sender<Job>,
    kept: mpsc::Receiver<Kept>,
    /// Asked for and not back yet.
    waiting: Cell<usize>,
}

/// What a change is made on: the store, the set showing, and whether its
/// songs' lighting shows (Ignition's).
pub struct On {
    pub store: SetlistStoreRef,
    pub showing: Option<SetlistId>,
    pub lights: bool,
}

impl Keeper {
    /// The thread, started: art is read from `files`, a set's own beside it
    /// in `setlists`.
    pub fn start(files: Arc<dyn SongFiles + Send + Sync>, setlists: Option<PathBuf>) -> Keeper {
        let (jobs, asked) = mpsc::channel();
        let (send, kept) = mpsc::channel();
        let started = std::thread::Builder::new().name("setlist edits".into()).spawn(move || {
            for job in asked {
                // The window closed: nobody to tell is fine.
                if send.send(keep(&*files, setlists.as_deref(), job)).is_err() {
                    break;
                }
            }
        });
        if let Err(why) = started {
            tracing::warn!(%why, "home: no thread to keep changes to the setlists");
        }
        Keeper {
            jobs,
            kept,
            waiting: Cell::new(0),
        }
    }

    /// Keep `actions` on `on`'s store, then show `then`; with none, only
    /// read what's there.
    pub fn keep(&self, on: On, actions: Vec<SetlistAction>, then: Option<SetlistId>) {
        let On { store, showing, lights } = on;
        let job = Job {
            store,
            actions,
            then,
            showing,
            lights,
        };
        if self.jobs.send(job).is_ok() {
            self.waiting.set(self.waiting.get() + 1);
        }
    }

    /// What's done since last asked, in order.
    pub fn arrived(&self) -> Vec<Kept> {
        let kept: Vec<Kept> = self.kept.try_iter().collect();
        self.waiting.set(self.waiting.get().saturating_sub(kept.len()));
        kept
    }

    /// Whether anything asked isn't back yet: a later one has more in it.
    pub fn busy(&self) -> bool {
        self.waiting.get() > 0
    }
}

#[tracing::instrument(skip_all, name = "home.keep_setlists", fields(actions = job.actions.len()))]
fn keep(files: &dyn SongFiles, setlists: Option<&std::path::Path>, job: Job) -> Kept {
    let mut wrote = false;
    let refused = job.actions.into_iter().find_map(|action| match job.store.execute(action) {
        Ok(_) => {
            wrote = true;
            None
        }
        Err(why) => Some(why.to_string()),
    });
    let then = job.then.filter(|_| refused.is_none());
    let order = then.as_ref().or(job.showing.as_ref()).and_then(|id| {
        let mut order = crate::running_order(files, &*job.store, id, setlists, false)?;
        if job.lights {
            order.lights = crate::song_lights(files, &order);
        }
        Some(order)
    });
    Kept {
        shelf: Shelf {
            setlists: job.store.setlists(),
            library: job.store.library(),
        },
        order,
        then,
        refused,
        wrote,
    }
}
