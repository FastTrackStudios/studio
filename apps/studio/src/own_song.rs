//! A song that can't open where it is: a file in another song's folder (a
//! folder opens as its one song), or one in a folder that can't be written
//! (its history is kept in it). It's asked about before anything is left or
//! opened: a copy of it in a folder of its own, or the song whose folder it
//! is.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;

use crate::{launcher::Places, screen::Screen};

/// The song asked about, why, and the new folder a copy would be in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Asked {
    song: PathBuf,
    why: Why,
    copy: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
enum Why {
    /// It's in the folder of this song.
    Beside(String),
    /// Its folder can't be written.
    Locked,
}

/// `path`, when it's another song's folder it's in.
pub(crate) fn asked(path: &Path) -> Option<Asked> {
    Some(Asked {
        why: Why::Beside(studio_engine::song_it_is_beside(path)?),
        copy: studio_engine::folder_for(path),
        song: path.to_path_buf(),
    })
}

/// `path`, which didn't open, when that's its folder being locked. The copy
/// goes with the songs made here: beside it may be locked too.
pub(crate) fn locked(places: &Places, path: &Path) -> Option<Asked> {
    studio_engine::is_locked(folder(path)).then(|| Asked {
        why: Why::Locked,
        copy: launcher_home::new_project_folder(&places.songs, Some(&studio_engine::song_name(path))),
        song: path.to_path_buf(),
    })
}

/// The folder of the song at `path`, itself or its file.
fn folder(path: &Path) -> &Path {
    if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(Path::new("."))
    }
}

/// The new folder as it's said: with the one it's made in.
fn place(folder: &Path) -> String {
    let above = folder.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
    format!("{above} / {}", folder.file_name().unwrap_or_default().to_string_lossy())
}

const CHOICE: &str = "display:flex;align-items:baseline;justify-content:space-between;gap:20px;padding:12px 14px;border:1px solid #2a2c31;border-radius:6px;background:#26282d;color:#e8e9ec;font-size:13px;text-align:left;cursor:pointer;";
const FIRST: &str = "border-color:#3b82f6;background:#3b82f6;color:#fff;";
const CLOSE: &str =
    "flex:none;width:32px;height:32px;margin:-6px -8px 0 0;font-size:18px;color:inherit;background:transparent;cursor:pointer;";

/// The question, in front of everything.
#[component]
pub(crate) fn Ask() -> Element {
    let screen: Screen = use_context();
    let mut asking = screen.status.own_song;
    let Some(Asked { song, why, copy }) = asking() else {
        return rsx! {};
    };
    let title = studio_engine::song_name(&song);
    let own = place(&copy);
    let folder = folder(&song).display().to_string();
    let copying = screen.clone();
    let open_copy = EventHandler::new(move |()| {
        asking.set(None);
        crate::launcher::press_open_as_its_own_song(&copying, &song, &copy);
    });
    let (says, button) = match &why {
        Why::Beside(other) => (format!("“{title}” is in the folder of “{other}”"), "Open as its own song"),
        Why::Locked => (format!("“{title}” is in a folder that can’t be written"), "Open a copy"),
    };
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"own-song-ask",
            style:"position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |e:KeyboardEvent| {
                e.stop_propagation();
                match e.key() {
                    Key::Named(NamedKey::Escape) => asking.set(None),
                    Key::Named(NamedKey::Enter) => open_copy.call(()),
                    _ => {}
                }
            },
            crate::dialogs::Escape { close:move |()| asking.set(None) }
            div { style:"display:flex;flex-direction:column;gap:10px;width:520px;max-width:94%;padding:24px;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;",
                div { style:"display:flex;align-items:flex-start;justify-content:space-between;gap:16px;margin-bottom:6px;",
                    strong { style:"font-size:15px;font-weight:600;", "{says}" }
                    button { "data-testid":"own-song-close", title:"Close", style:CLOSE, onclick:move |_| asking.set(None), "×" }
                }
                if why == Why::Locked {
                    div { style:"margin:-6px 0 6px;color:#a1a1aa;overflow-wrap:anywhere;", "{folder}" }
                }
                button { "data-testid":"open-as-its-own-song", style:"{CHOICE}{FIRST}", onclick:move |_| open_copy.call(()),
                    span { style:"flex:none;", "{button}" }
                    span { style:"color:#dbe6fb;font-size:13px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;", "copy in {own}" }
                }
                if let Why::Beside(other) = why {
                    button { "data-testid":"open-the-folders-song", style:CHOICE,
                        onclick:move |_| {
                            asking.set(None);
                            crate::launcher::press_open(&screen, &folder);
                        },
                        span { "Open “{other}”" }
                    }
                }
            }
        }
    }
}
