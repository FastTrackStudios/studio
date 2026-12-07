//! Studio's end of the frames: what the link thread hears from the viewer,
//! kept for the panel to draw, and what the panel says back.
//!
//! The link thread hands every message it reads to [`Feed::heard`]: a new
//! set of buffers is mapped, a new frame becomes the newest (the one it
//! replaces, never shown, is released at once, so the viewer always has a
//! slot to draw into). The panel takes the newest frame's pixels
//! ([`Feed::take`]) when it paints, and that releases it; it says the size
//! it is ([`Feed::want_size`]) and passes on the pointer and the keys
//! ([`Feed::say`]). Both sides hold a clone; nothing here waits on the
//! viewer.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::ring::{Layout, Ring};
use crate::wire::{ToStudio, ToViewer};

/// One frame announced and not yet shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    buffers: u64,
    slot: u8,
    seq: u64,
}

#[derive(Default)]
struct State {
    /// Where messages to the viewer go, while one is connected.
    outbox: Option<Sender<ToViewer>>,
    ring: Option<(u64, Ring)>,
    newest: Option<Pending>,
    /// The size the panel is, and the size last told to the viewer.
    wanted: Option<(u32, u32)>,
    told: Option<(u32, u32)>,
    /// Frames received from this viewer, and shown.
    received: u64,
    shown: u64,
}

impl State {
    fn say(&mut self, message: ToViewer) {
        if let Some(outbox) = &self.outbox
            && outbox.send(message).is_err()
        {
            self.outbox = None;
        }
    }

    fn tell_size(&mut self) {
        if let Some((width, height)) = self.wanted
            && self.outbox.is_some()
            && self.told != self.wanted
        {
            self.told = self.wanted;
            self.say(ToViewer::Size { width, height });
        }
    }
}

/// The frames from one viewer at a time, shared by the link thread and the
/// panel.
#[derive(Clone, Default)]
pub struct Feed(Arc<(Mutex<State>, Condvar)>);

/// What a panel took: the frame's pixels are copied in the closure given
/// [`Feed::take`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    pub layout: Layout,
    pub seq: u64,
}

impl Feed {
    #[must_use]
    pub fn new() -> Feed {
        Feed::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait at most `within` for this viewer's frames to number
    /// `at_least`; whether they did.
    #[must_use]
    pub fn wait_for_frames(&self, at_least: u64, within: Duration) -> bool {
        let until = Instant::now() + within;
        let mut state = self.state();
        while state.received < at_least {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.0.1.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    /// A viewer connected: messages for it go to `outbox`, starting with
    /// the panel's size if it's known.
    pub fn connect(&self, outbox: Sender<ToViewer>) {
        let mut state = self.state();
        state.outbox = Some(outbox);
        state.told = None;
        state.received = 0;
        state.tell_size();
    }

    /// The viewer is gone: its buffers and frames with it.
    pub fn disconnect(&self) {
        let mut state = self.state();
        state.outbox = None;
        state.ring = None;
        state.newest = None;
        state.told = None;
    }

    /// One message the viewer sent.
    ///
    /// # Errors
    /// Its buffers couldn't be mapped.
    pub fn heard(&self, message: &ToStudio) -> Result<(), String> {
        let mut state = self.state();
        match message {
            ToStudio::Buffers { id, name, width, height, stride, slots } => {
                let layout = Layout { width: *width, height: *height, stride: *stride, slots: *slots };
                let ring = Ring::open(name, layout).map_err(|why| format!("the viewer's frames ({name}): {why}"))?;
                state.ring = Some((*id, ring));
                state.newest = None;
            }
            ToStudio::Frame { buffers, slot, seq, .. } => {
                state.received += 1;
                let frame = Pending { buffers: *buffers, slot: *slot, seq: *seq };
                if let Some(old) = state.newest.replace(frame) {
                    state.say(ToViewer::Release { buffers: old.buffers, slot: old.slot });
                }
            }
            ToStudio::Ready { .. } | ToStudio::Failed { .. } => {}
        }
        drop(state);
        self.0.1.notify_all();
        Ok(())
    }

    /// The panel is `width` × `height` physical pixels: what the viewer
    /// renders at (told once a size changes, and to each new viewer).
    pub fn want_size(&self, width: u32, height: u32) {
        let mut state = self.state();
        state.wanted = Some((width.max(1), height.max(1)));
        state.tell_size();
    }

    /// The pointer or a key, for the viewer.
    pub fn say(&self, message: ToViewer) {
        self.state().say(message);
    }

    /// The newest frame, if there's one not shown yet: its pixels to
    /// `copy` (rows `layout.stride` bytes apart), then given back.
    pub fn take<R>(&self, copy: impl FnOnce(&[u8], Taken) -> R) -> Option<R> {
        let mut state = self.state();
        let frame = state.newest.take()?;
        let (id, ring) = state.ring.as_ref()?;
        if *id != frame.buffers {
            return None;
        }
        let pixels = ring.slot(frame.slot)?;
        let copied = copy(pixels, Taken { layout: ring.layout(), seq: frame.seq });
        state.shown += 1;
        state.say(ToViewer::Release { buffers: frame.buffers, slot: frame.slot });
        Some(copied)
    }

    /// Whether a frame is waiting to be shown.
    #[must_use]
    pub fn fresh(&self) -> bool {
        self.state().newest.is_some()
    }

    /// Whether a viewer is connected.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.state().outbox.is_some()
    }

    /// Frames this viewer has sent, and frames shown.
    #[must_use]
    pub fn counts(&self) -> (u64, u64) {
        let state = self.state();
        (state.received, state.shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_frame_shown_is_given_back_and_one_never_shown_is_given_back_when_a_newer_comes() {
        let (outbox, sent) = mpsc::channel();
        let feed = Feed::new();
        feed.want_size(4, 2);
        feed.connect(outbox);
        assert_eq!(sent.try_recv().unwrap(), ToViewer::Size { width: 4, height: 2 }, "a new viewer is told the panel's size");
        let mut viewer = Ring::create(Layout::packed(4, 2, 3)).unwrap();
        feed.heard(&ToStudio::Buffers { id: 1, name: viewer.name().into(), width: 4, height: 2, stride: 16, slots: 3 }).unwrap();
        viewer.slot_mut(0).unwrap().fill(10);
        viewer.slot_mut(1).unwrap().fill(20);
        feed.heard(&ToStudio::Frame { buffers: 1, slot: 0, seq: 1, render_us: 0 }).unwrap();
        feed.heard(&ToStudio::Frame { buffers: 1, slot: 1, seq: 2, render_us: 0 }).unwrap();
        assert_eq!(sent.try_recv().unwrap(), ToViewer::Release { buffers: 1, slot: 0 }, "the older frame, never shown, is given back");
        let first = feed.take(|pixels, taken| (pixels[0], taken.seq)).unwrap();
        assert_eq!(first, (20, 2), "the newest");
        assert_eq!(sent.try_recv().unwrap(), ToViewer::Release { buffers: 1, slot: 1 });
        assert!(feed.take(|_, _| ()).is_none(), "nothing new");
        assert_eq!(feed.counts(), (2, 1));
    }

    #[test]
    fn a_size_is_told_once_and_again_to_the_next_viewer() {
        let feed = Feed::new();
        let (outbox, sent) = mpsc::channel();
        feed.connect(outbox);
        feed.want_size(100, 50);
        feed.want_size(100, 50);
        assert_eq!(sent.try_iter().count(), 1);
        feed.disconnect();
        assert!(!feed.connected());
        let (outbox, sent) = mpsc::channel();
        feed.connect(outbox);
        assert_eq!(sent.try_recv().unwrap(), ToViewer::Size { width: 100, height: 50 });
    }

    #[test]
    fn frames_of_old_buffers_are_not_shown() {
        let feed = Feed::new();
        let (outbox, _sent) = mpsc::channel();
        feed.connect(outbox);
        let viewer = Ring::create(Layout::packed(2, 2, 2)).unwrap();
        feed.heard(&ToStudio::Buffers { id: 2, name: viewer.name().into(), width: 2, height: 2, stride: 8, slots: 2 }).unwrap();
        feed.heard(&ToStudio::Frame { buffers: 1, slot: 0, seq: 9, render_us: 0 }).unwrap();
        assert!(feed.take(|_, _| ()).is_none());
    }
}
