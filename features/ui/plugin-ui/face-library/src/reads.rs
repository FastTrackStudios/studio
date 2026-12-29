//! What a window tells the thread reading the library, and hears from it.

use std::future::poll_fn;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

/// The effects a window has something to draw for, asked of the thread that
/// reads the library.
#[derive(Debug, Clone, Default)]
pub struct Wanted(Arc<(Mutex<Asked>, Condvar)>);

#[derive(Debug, Default)]
struct Asked {
    /// The last asked for first.
    effects: Vec<String>,
    all: bool,
    /// Asked something the reading thread hasn't looked at.
    new: bool,
}

impl Wanted {
    fn change(&self, change: impl FnOnce(&mut Asked)) {
        let (asked, told) = &*self.0;
        let mut asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut asked);
        asked.new = true;
        told.notify_one();
    }

    /// Read `effect`'s packages next, before anything asked for earlier.
    pub fn ask(&self, effect: &str) {
        self.change(|asked| {
            if asked.effects.first().is_none_or(|first| first != effect) {
                asked.effects.retain(|other| other != effect);
                asked.effects.insert(0, effect.to_owned());
            }
        });
    }

    /// Read every effect's packages, those asked for by name first.
    pub fn ask_all(&self) {
        self.change(|asked| asked.all = true);
    }

    /// Which of `left` to read next.
    pub(crate) fn next_of<'a>(&self, left: impl Iterator<Item = &'a String> + Clone) -> Option<String> {
        let asked = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let named = asked.effects.iter().find(|effect| left.clone().any(|other| other == *effect));
        named.or_else(|| left.clone().next().filter(|_| asked.all)).cloned()
    }

    /// Wait until something is asked, `most` at the longest.
    pub(crate) fn wait(&self, most: Duration) {
        let (asked, told) = &*self.0;
        let asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut asked, _) = told
            .wait_timeout_while(asked, most, |asked| !asked.new)
            .unwrap_or_else(PoisonError::into_inner);
        asked.new = false;
    }

    /// Whether anyone is left to ask.
    pub(crate) fn is_shared(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }
}

/// How many times a library was read, and who waits for the next.
#[derive(Debug, Default)]
pub struct Reads {
    count: AtomicU64,
    waiting: Mutex<Vec<Waker>>,
}

impl Reads {
    #[must_use]
    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Acquire)
    }

    /// It was read once more: who waits is told.
    pub fn add(&self) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        self.count.fetch_add(1, Ordering::Release);
        for waker in waiting.drain(..) {
            waker.wake();
        }
    }

    /// The count, once it is past `seen`.
    pub async fn past(&self, seen: u64) -> u64 {
        poll_fn(|context| {
            // Under the lock [`add`](Self::add) counts in: none is missed.
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            let now = self.count();
            if now > seen {
                return Poll::Ready(now);
            }
            if !waiting.iter().any(|waker| waker.will_wake(context.waker())) {
                waiting.push(context.waker().clone());
            }
            Poll::Pending
        })
        .await
    }
}
