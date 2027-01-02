//! What was done in this computer's windows and isn't in the song yet. Each
//! window edits a copy of its own and sends it, so an edit is on its way for
//! a moment, while a history step is open or sharing is paused for as long
//! as that is, and one worked out off the window's frames isn't even in its
//! copy. Whoever writes the song down, or renders it, takes all of that in
//! first, straight from the copies.

#[allow(unused_imports)]
use crate::*;

use std::{
    sync::{Condvar, MutexGuard, Weak},
    thread::ThreadId,
    time::Duration,
};

use sync::SharedDocument as _;

/// How long a save waits for an edit being worked out in a window.
const A_SAVE_WAITS: Duration = Duration::from_secs(30);
/// How long leaving the song does, and the app's end.
const LEAVING_WAITS: Duration = Duration::from_secs(2);

/// Said when a window's edit took longer than that.
pub const STILL_ON_ITS_WAY: &str = "An edit was still being made and isn't in it yet. Save again in a moment.";

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A window's copy of the song, as the window has it now.
pub struct AtWindow {
    copy: Mutex<(SessionHost, SharedDocumentRef)>,
    edits: Arc<Edits>,
    has_gone: std::sync::atomic::AtomicBool,
}

/// The edits a window has worked out on a thread of its own, one after the
/// other: how many were asked for, how many are over.
#[derive(Default)]
struct Edits {
    count: Mutex<(u64, u64)>,
    over: Condvar,
    worker: Mutex<Option<ThreadId>>,
}

/// One of them, over when this is dropped.
pub struct Edit(Arc<Edits>);

impl Drop for Edit {
    fn drop(&mut self) {
        held(&self.0.count).1 += 1;
        self.0.over.notify_all();
    }
}

impl Edits {
    /// Those asked for so far are over; `false` when they aren't `within`.
    fn are_over(&self, within: Duration) -> bool {
        // The one being done asks for this itself.
        if *held(&self.worker) == Some(std::thread::current().id()) {
            return true;
        }
        let count = held(&self.count);
        let (asked, over) = *count;
        // No clock is read for nothing: a page has none here.
        if over >= asked || within.is_zero() {
            return over >= asked;
        }
        let waited = self.over.wait_timeout_while(count, within, |(_, over)| *over < asked);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }
}

impl AtWindow {
    #[must_use]
    pub fn new(host: SessionHost, shared: SharedDocumentRef) -> Arc<AtWindow> {
        Arc::new(AtWindow {
            copy: Mutex::new((host, shared)),
            edits: Arc::default(),
            has_gone: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// The window has gone on to a copy of another song.
    pub fn is_on(&self, host: SessionHost, shared: SharedDocumentRef) {
        *held(&self.copy) = (host, shared);
    }

    /// An edit is asked for, to be worked out in its turn.
    #[must_use]
    pub fn edit(&self) -> Edit {
        held(&self.edits.count).0 += 1;
        Edit(self.edits.clone())
    }

    /// This thread works them out.
    pub fn works_here(&self) {
        *held(&self.edits.worker) = Some(std::thread::current().id());
    }

    /// The window is gone: its copy is let go once the song has all of it.
    pub fn goes(&self) {
        self.has_gone.store(true, std::sync::atomic::Ordering::Release);
    }
}

impl Engine {
    /// Take in what's done in `window` before the song is written, from now
    /// till it's gone.
    pub fn has_window(&self, window: Arc<AtWindow>) {
        self.take_in_windows(Duration::ZERO);
        held(&self.windows).push(window);
    }

    /// Everything done in the windows so far is in the song as this returns,
    /// `false` when an edit still being worked out isn't after `within`.
    pub(crate) fn take_in_windows(&self, within: Duration) -> bool {
        let windows = held(&self.windows).clone();
        let mut gone: Vec<Weak<AtWindow>> = Vec::new();
        let mut all = true;
        for window in &windows {
            let has_gone = window.has_gone.load(std::sync::atomic::Ordering::Acquire);
            let is_whole = window.edits.are_over(within);
            let (host, shared) = held(&window.copy).clone();
            if let Err(why) = self.take_in(&host, &shared) {
                tracing::error!(%why, "what was done in a window isn't in the song");
                all = false;
            } else if has_gone && is_whole {
                gone.push(Arc::downgrade(window));
            }
            all &= is_whole;
        }
        held(&self.windows).retain(|window| !gone.iter().any(|gone| gone.as_ptr() == Arc::as_ptr(window)));
        all
    }

    fn take_in(&self, host: &SessionHost, shared: &SharedDocumentRef) -> Result<(), sync::SyncError> {
        let document = host.document();
        // On another song still: it sent what it had of it as it was left.
        if document != self.session.which().1 {
            host.announce();
            return Ok(());
        }
        let Some(missing) = shared.updates_since(self.session.version())? else {
            return Ok(());
        };
        match document {
            Some(document) => self.session.receive_of(document, vec![missing]).map(drop),
            None => self.session.receive(vec![missing]),
        }
    }

    /// Before the song is rendered or listened to: what whoever asks sees in
    /// their window is in it, a step still open and an edit on its way too.
    /// Never waits: it may be the window's own thread that asks.
    pub(crate) fn take_in_what_is_heard(&self) {
        if !self.take_in_windows(Duration::ZERO) {
            tracing::warn!("rendered without an edit still being worked out in a window");
        }
    }

    /// Before the song is saved: what isn't in it is said.
    pub(crate) fn take_in_before_saving(&self) {
        if !self.take_in_windows(A_SAVE_WAITS) {
            self.tell(STILL_ON_ITS_WAY.into());
        }
    }

    pub(crate) fn take_in_before_leaving(&self) {
        if !self.take_in_windows(LEAVING_WAITS) {
            tracing::warn!("a song is left with an edit still being worked out");
        }
    }
}
