//! What a thread that must never stall (a window's) spent its time on:
//! every span that closes on it is kept, with how long it was open, until
//! the next [`take`]. When a frame comes late, the window takes them and
//! says which ran longest ([`Hitch`]): a freeze names its cause.
//!
//! [`Watch`] is the layer ([`crate::setup::init`] adds it); a thread is
//! watched once it calls [`watch_this_thread`]. On any other thread a span
//! costs the layer one thread-local read.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// The most spans kept between two takes: a frame of a few thousand spans
/// keeps its longest, and a stalled thread never grows without bound.
const KEPT: usize = 4_096;

thread_local! {
    static CLOSED: RefCell<Option<Vec<(&'static str, Duration)>>> = const { RefCell::new(None) };
}

/// Keep the spans that close on this thread from now on.
pub fn watch_this_thread() {
    CLOSED.with(|closed| {
        closed.borrow_mut().get_or_insert_with(Vec::new);
    });
}

/// The spans that closed on this thread since the last take, longest
/// first, each name once (its longest), at most `most` of them. Empty on a
/// thread that isn't watched.
pub fn take(most: usize) -> Vec<(&'static str, Duration)> {
    CLOSED.with(|closed| {
        let Some(closed) = closed.borrow_mut().as_mut().map(std::mem::take) else {
            return Vec::new();
        };
        let mut longest: Vec<(&'static str, Duration)> = Vec::new();
        for (name, length) in closed {
            match longest.iter_mut().find(|(kept, _)| *kept == name) {
                Some((_, kept)) => *kept = (*kept).max(length),
                None => longest.push((name, length)),
            }
        }
        longest.sort_by_key(|(_, length)| std::cmp::Reverse(*length));
        longest.truncate(most);
        longest
    })
}

/// A frame that came late: how late, how much of the wait the thread was
/// working (not waiting for the next frame), and what it ran longest.
#[derive(Debug, Clone, PartialEq)]
pub struct Hitch {
    pub gap: Duration,
    pub busy: Duration,
    pub longest: Vec<(&'static str, Duration)>,
}

impl Hitch {
    /// The spans, as `name 12.3 ms, …`.
    #[must_use]
    pub fn spans(&self) -> String {
        self.longest
            .iter()
            .map(|(name, length)| format!("{name} {:.1} ms", length.as_secs_f64() * 1e3))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// When a span opened.
struct Opened(Instant);

/// The layer: each span's opening time, and its length kept when it closes
/// on a watched thread.
pub struct Watch;

impl<S> tracing_subscriber::Layer<S> for Watch
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, _: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if !CLOSED.with(|closed| closed.borrow().is_some()) {
            return;
        }
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(Opened(Instant::now()));
        }
    }

    fn on_close(&self, id: Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(&id) else { return };
        let Some(opened) = span.extensions().get::<Opened>().map(|opened| opened.0) else {
            return;
        };
        let name = span.metadata().name();
        CLOSED.with(|closed| {
            if let Some(closed) = closed.borrow_mut().as_mut()
                && closed.len() < KEPT
            {
                closed.push((name, opened.elapsed()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn a_watched_thread_says_what_it_ran_longest_and_another_says_nothing() {
        let subscriber = tracing_subscriber::registry().with(Watch);
        tracing::subscriber::with_default(subscriber, || {
            watch_this_thread();
            for spin in [1, 3, 2] {
                let _span = tracing::info_span!("work").entered();
                let from = Instant::now();
                while from.elapsed() < Duration::from_millis(spin) {
                    std::hint::spin_loop();
                }
            }
            {
                let _span = tracing::info_span!("other").entered();
            }
            let taken = take(5);
            assert_eq!(
                taken.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
                ["work", "other"],
                "longest first, each once"
            );
            assert!(taken[0].1 >= Duration::from_millis(3), "a name's longest: {taken:?}");
            assert!(take(5).is_empty(), "taken: nothing until more closes");
            let elsewhere = std::thread::spawn(|| {
                let _span = tracing::info_span!("there").entered();
                drop(_span);
                take(5)
            });
            assert!(elsewhere.join().unwrap().is_empty(), "a thread not watched keeps nothing");
        });
    }
}
