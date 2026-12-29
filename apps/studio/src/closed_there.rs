//! A song joined from another app of this computer, once that app has closed
//! it: this one stays, and opens it here when asked. When it's opened there
//! again it's joined again, by itself.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use dioxus::prelude::*;

/// The song this app joined, and whether the one that had it has closed it.
#[derive(Clone)]
pub struct Joined {
    song: String,
    closed: Arc<AtomicBool>,
    open_here: Arc<dyn Fn() + Send + Sync>,
}

impl Joined {
    /// The song in `folder`, opened as this app's own by `open_here`.
    #[must_use]
    pub fn new(folder: &Path, open_here: impl Fn() + Send + Sync + 'static) -> Joined {
        Joined {
            song: studio_engine::song_name(folder),
            closed: Arc::default(),
            open_here: Arc::new(open_here),
        }
    }

    /// The app that had it has closed it.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}

/// Whether the song is open in another app again: `host` has it now, and the
/// one it was joined from was at `was`.
#[must_use]
pub fn opened_again(host: Option<&Path>, was: &Path) -> bool {
    host.is_some_and(|host| host != was)
}

/// What a program is started again with: what it was started with (`args`),
/// and the song's folder where that didn't name it.
#[must_use]
pub fn again_with(args: impl IntoIterator<Item = std::ffi::OsString>, unnamed: Option<PathBuf>) -> Vec<std::ffi::OsString> {
    args.into_iter().chain(unnamed.map(PathBuf::into_os_string)).collect()
}

/// Over the whole window once the song is closed there: nothing done to it
/// here would be kept.
#[component]
pub(crate) fn Over() -> Element {
    let screen: crate::screen::Screen = use_context();
    let mut opening = use_signal(|| false);
    let hub = screen.platform.hub.as_ref().filter(|_| (screen.status.closed_there)());
    let Some(Joined { song, open_here, .. }) = hub.and_then(|hub| hub.borrow().joined().cloned()) else {
        return rsx! {};
    };
    rsx! {
        div { role: "dialog", "aria-modal": "true", tabindex: "0", "data-testid": "closed-there",
            style: "position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted: move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
            div { style: "display:flex;flex-direction:column;gap:14px;width:440px;max-width:94%;padding:24px;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;line-height:1.45;",
                strong { style: "font-size:15px;font-weight:600;", "“{song}” was closed in the other app" }
                div { style: "color:#b6b8bf;", "Open it here to go on with it. If it's opened there again, this window joins it by itself." }
                button { "data-testid": "open-here", disabled: opening(),
                    style: "align-self:flex-end;padding:9px 16px;border:1px solid #3b82f6;border-radius:6px;background:#3b82f6;color:#fff;font-size:13px;cursor:pointer;",
                    onclick: move |_| {
                        opening.set(true);
                        open_here();
                    },
                    if opening() { "Opening…" } else { "Open here" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_open_there_again_once_someone_new_has_it() {
        let was = Path::new("/run/user/1/session-7.sock");
        assert!(!opened_again(None, was));
        assert!(!opened_again(Some(was), was), "the one that's closing it, still answering");
        assert!(opened_again(Some(Path::new("/run/user/1/session-8.sock")), was));
    }

    #[test]
    fn started_again_on_the_song_it_was_on() {
        let args = ["--null".into(), "/songs/One".into()];
        assert_eq!(again_with(args.clone(), None), args);
        // Session opened its last song by itself: that one is named now.
        assert_eq!(again_with([], Some("/songs/One".into())), ["/songs/One"]);
    }
}
