//! A song opened in a running window: on screen first, heard from the
//! playhead a moment later, the rest of its audio behind.
//!
//! The app's start has its own order ([`Engine::open_at_playhead`], then
//! [`Engine::load_remaining`] once the window shows). Here the window is
//! there already, over the last song, and all of it is one call.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use effect_making::Rendering;
use transport::{Transport as _, TransportAction};

use crate::{Engine, Open, OpenError};

/// Done once, as soon as the song opening is the session's document.
pub type OnceInPlace = Box<dyn FnOnce() + Send>;

/// What waits for the next document to be in place: the first of the
/// session's followers does it, before the mix makes anything of the song.
#[derive(Clone, Default)]
pub(crate) struct InPlace(Arc<Mutex<Option<OnceInPlace>>>);

impl InPlace {
    fn waiting(&self) -> std::sync::MutexGuard<'_, Option<OnceInPlace>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `then`, when the next document is in place.
    pub(crate) fn wait(&self, then: OnceInPlace) {
        *self.waiting() = Some(then);
    }

    /// One is: what waited for it is done.
    pub(crate) fn is_now(&self) {
        let then = self.waiting().take();
        if let Some(then) = then {
            then();
        }
    }

    /// None came: what waited for it is let go.
    pub(crate) fn is_not(&self) {
        drop(self.waiting().take());
    }
}

impl Engine {
    /// [`open_song_file`](Self::open_song_file) in a running window.
    /// `in_place` is done as soon as the song is the session's document,
    /// with its effects and audio still to come: the windows take their
    /// copies then. The song opens with the audio at the playhead; what's
    /// left is loaded behind, on a thread of its own, once this is done.
    ///
    /// # Errors
    ///
    /// As [`open_song_file`](Self::open_song_file)'s: the song open stays,
    /// and `in_place` isn't done.
    pub fn open_song_in_window(self: &Arc<Self>, path: &Path, in_place: OnceInPlace) -> Result<Open, OpenError> {
        let opened = self.open_path(path, true, Some(in_place));
        self.in_place.is_not();
        // Refused too: what the song open plays was being told again.
        self.load_remaining();
        opened
    }

    /// `open` something, however it opens (a set's song), `in_place` done as
    /// soon as it's the session's document; not at all if none is opened.
    pub fn with_windows<T>(&self, in_place: OnceInPlace, open: impl FnOnce() -> T) -> T {
        self.in_place.wait(in_place);
        let opened = open();
        self.in_place.is_not();
        opened
    }

    /// The next song opens with what its audio players need at `seconds`;
    /// [`load_remaining`](Self::load_remaining) gives them the rest.
    /// Whatever was left of the song before is for nobody now. A graph that
    /// renders offline always gets the whole song.
    pub(crate) fn opens_at(&self, seconds: f64) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(mix.rendering, Rendering::Live) {
            return;
        }
        self.peak_builder.paused.store(true, std::sync::atomic::Ordering::Release);
        mix.opening += 1;
        mix.opening_at = Some(seconds);
        mix.remaining = Default::default();
        if mix.preparing.is_none() {
            mix.preparing = Some(super::prepare::Loader::new(self));
        }
    }

    /// Whether the song in `folder` is another than the one open.
    pub(crate) fn opens_another(&self, folder: &Path) -> bool {
        let key = crate::parts::setlists::Cooking::key;
        self.session.folder().is_none_or(|open| key(&open) != key(folder))
    }

    /// The document that comes next is `another` song's, in place of this
    /// one: it starts at its own start, not where this one was left, and
    /// doesn't go round this one's loop. Until it's there both are still
    /// this one's: it's left with them, and keeps them if none comes.
    /// `opened`: from its own file, not into the song open. `then` is done
    /// with it.
    pub(crate) fn comes_in_place(&self, another: bool, opened: bool, then: Option<OnceInPlace>) {
        let (transport, mix) = (self.transport.clone(), self.mix.clone());
        let song_transport = opened.then(|| self.song_transport.clone());
        self.in_place.wait(Box::new(move || {
            if another {
                if transport.sent().looping {
                    match transport.execute(TransportAction::SetLooping { on: false }) {
                        // The mix follows the song next: not up to that loop.
                        Ok(()) => {
                            mix.lock().unwrap_or_else(PoisonError::into_inner).set_looping(None);
                        }
                        Err(why) => tracing::warn!(%why, "the song opened goes round the last one's loop"),
                    }
                }
                if let Err(why) = transport.execute(TransportAction::SeekNow { seconds: 0.0 }) {
                    tracing::warn!(%why, "the song opened where the last one was left, not at its start");
                }
            }
            if let Some(song) = song_transport {
                song.opened();
            }
            if let Some(then) = then {
                then();
            }
        }));
    }
}
