//! A song joined from another app of this computer, once that app has closed
//! it: this one stays, and opens it here when asked. When it's opened there
//! again it's joined again, by itself.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use dioxus::prelude::*;

/// The song this app joined, once the one that had it has closed it.
#[derive(Clone)]
pub struct Joined {
    closed: Arc<Mutex<Option<Closed>>>,
    ask: Arc<dyn Fn() + Send + Sync>,
}

/// A song closed in the app it was joined from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Closed {
    song: String,
    /// It's asked for here.
    opening: bool,
    /// Why it isn't open here, though it was asked for.
    refused: Option<String>,
}

impl Joined {
    /// `ask` has the song opened here.
    #[must_use]
    pub fn new(ask: impl Fn() + Send + Sync + 'static) -> Joined {
        Joined {
            closed: Arc::default(),
            ask: Arc::new(ask),
        }
    }

    /// The app that had the song in `folder` has closed it.
    pub fn close(&self, folder: &Path) {
        *self.locked() = Some(Closed {
            song: studio_engine::song_name(folder),
            opening: false,
            refused: None,
        });
    }

    /// It couldn't be opened here: `why`. It can be asked for again.
    pub fn refuse(&self, why: String) {
        if let Some(closed) = self.locked().as_mut() {
            (closed.opening, closed.refused) = (false, Some(why));
        }
    }

    /// Whether what's `shown` of it isn't how it is: how it is.
    pub(crate) fn changed(&self, shown: Option<&Closed>) -> Option<Option<Closed>> {
        let closed = self.locked();
        (closed.as_ref() != shown).then(|| closed.clone())
    }

    /// Asked for here: once, however often it's pressed.
    fn open_here(&self) {
        if let Some(closed) = self.locked().as_mut().filter(|closed| !closed.opening) {
            (closed.opening, closed.refused) = (true, None);
            (self.ask)();
        }
    }

    fn locked(&self) -> MutexGuard<'_, Option<Closed>> {
        self.closed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Which song the app this one joined has open: the one it was joined on,
/// then whichever that app goes to.
#[derive(Debug)]
pub struct Song {
    /// Its folder; none while it isn't known (a setlist's song).
    folder: Option<PathBuf>,
    document: u64,
    /// When it was seen that this one is open, ms since 1970.
    since: i64,
}

impl Song {
    /// How long before the others see it an app may note the song it opens.
    const BEFORE: i64 = 5_000;

    /// Joined on the song in `folder`, which is `document` here.
    #[must_use]
    pub const fn joined(folder: PathBuf, document: u64) -> Song {
        Song {
            folder: Some(folder),
            document,
            since: 0,
        }
    }

    /// `document` is open at `now`. When it's another one, its folder is the
    /// `latest` any app opened, with when, as soon as that says it.
    pub fn look(&mut self, document: u64, now: i64, latest: impl FnOnce() -> Option<(PathBuf, i64)>) {
        if self.document != document {
            (self.folder, self.document, self.since) = (None, document, now);
        }
        if self.folder.is_none() {
            let since = self.since - Song::BEFORE;
            self.folder = latest().filter(|(_, at)| *at >= since).map(|(folder, _)| folder);
        }
    }

    #[must_use]
    pub fn folder(self) -> Option<PathBuf> {
        self.folder
    }
}

/// What a program is started again with: what it was started with (`args`),
/// and the song's folder where that isn't the one it was started on (the
/// last one named is the one opened).
#[must_use]
pub fn again_with(args: impl IntoIterator<Item = OsString>, other: Option<PathBuf>) -> Vec<OsString> {
    args.into_iter().chain(other.map(PathBuf::into_os_string)).collect()
}

/// A program's file, from what the system says it was started from: once an
/// update has put a new one in its place, Linux says that behind its name.
#[must_use]
pub fn in_place(started_from: PathBuf) -> PathBuf {
    let name = started_from.to_str().and_then(|name| name.strip_suffix(" (deleted)"));
    match name.map(PathBuf::from) {
        Some(new) if !started_from.exists() => new,
        _ => started_from,
    }
}

/// Over the app's page once the song is closed there: nothing done to it here
/// would be kept. Ignition's own bar, with BLACK OUT, stays above it.
#[component]
pub(crate) fn Over() -> Element {
    let screen: crate::screen::Screen = use_context();
    let Some(Closed { song, opening, refused }) = (screen.status.closed_there)() else {
        return rsx! {};
    };
    let Some(joined) = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().joined().cloned()) else {
        return rsx! {};
    };
    let lights = crate::launch::product() == crate::launch::Product::Ignition;
    rsx! {
        div { role: "dialog", "aria-modal": "true", tabindex: "0", "data-testid": "closed-there",
            style: "position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted: move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
            // It stays until the song is open again: Escape shuts nothing.
            components::OnTop { on_close: |()| () }
            div { style: "display:flex;flex-direction:column;gap:14px;width:440px;max-width:94%;padding:24px;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;line-height:1.45;",
                strong { style: "font-size:15px;font-weight:600;", "“{song}” was closed in the other app" }
                div { style: "color:#b6b8bf;",
                    "Open it here to go on with it. If it's opened there again, this window joins it by itself."
                    if lights { " The lights go out for a moment while it opens." }
                }
                if let Some(why) = refused {
                    div { role: "alert", "data-testid": "closed-there-refused", style: "color:#f0b36a;", "{why}" }
                }
                button { "data-testid": "open-here", disabled: opening,
                    style: "align-self:flex-end;padding:9px 16px;border:1px solid #3b82f6;border-radius:6px;background:#3b82f6;color:#fff;font-size:13px;cursor:pointer;",
                    onclick: move |_| joined.open_here(),
                    if opening { "Opening…" } else { "Open here" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_is_the_one_the_other_app_went_to() {
        let latest = |folder: &'static str, at| move || Some((PathBuf::from(folder), at));
        let mut song = Song::joined("/songs/One".into(), 1);
        song.look(1, 10_000, || panic!("it's known"));
        // It opens another: here before it's noted among the latest.
        song.look(2, 60_000, latest("/songs/One", 1_000));
        assert_eq!(song.folder, None, "the one before is not it");
        song.look(2, 61_000, latest("/songs/Two", 59_000));
        song.look(2, 90_000, || panic!("it's known"));
        assert_eq!(song.folder(), Some("/songs/Two".into()));
    }

    #[test]
    fn a_song_in_no_folder_is_not_taken_for_the_one_before() {
        let mut song = Song::joined("/songs/One".into(), 1);
        for now in [60_000, 61_000, 90_000] {
            song.look(2, now, || Some(("/songs/One".into(), 1_000)));
        }
        assert_eq!(song.folder(), None);
    }

    #[test]
    fn started_again_on_the_song_it_was_on() {
        let args = ["--null".into(), "/songs/One".into()];
        assert_eq!(again_with(args.clone(), None), args);
        // Session opened its last song by itself: that one is named now.
        assert_eq!(again_with([], Some("/songs/One".into())), ["/songs/One"]);
        assert_eq!(again_with(args, Some("/songs/Two".into())), ["--null", "/songs/One", "/songs/Two"]);
    }

    #[test]
    fn a_program_replaced_since_it_started_is_the_new_one() {
        assert_eq!(in_place("/apps/session (deleted)".into()), Path::new("/apps/session"));
        assert_eq!(in_place("/apps/session".into()), Path::new("/apps/session"));
        let root = tempfile::tempdir().expect("a folder");
        let there = root.path().join("mine (deleted)");
        std::fs::create_dir(&there).expect("made");
        assert_eq!(in_place(there.clone()), there, "it's called so");
    }
}
