//! A song file in another song's folder. A folder opens as its one song, so
//! this one is asked about before anything is left or opened: a copy of it
//! in a folder of its own, or the song whose folder it is.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;

use crate::screen::Screen;

/// The file asked about, and the song whose folder it's in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Asked {
    file: PathBuf,
    song: String,
}

/// `path`, when it's another song's folder it's in.
pub(crate) fn asked(path: &Path) -> Option<Asked> {
    Some(Asked {
        song: studio_engine::song_it_is_beside(path)?,
        file: path.to_path_buf(),
    })
}

fn name(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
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
    let Some(Asked { file, song }) = asking() else {
        return rsx! {};
    };
    let title = name(&file);
    let own = place(&studio_engine::folder_for(&file));
    let folder = file.parent().unwrap_or(Path::new(".")).display().to_string();
    let copying = screen.clone();
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"own-song-ask",
            style:"position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |e:KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Named(NamedKey::Escape) { asking.set(None); }
            },
            crate::dialogs::Escape { close:move |()| asking.set(None) }
            div { style:"display:flex;flex-direction:column;gap:10px;width:520px;max-width:94%;padding:24px;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;",
                div { style:"display:flex;align-items:flex-start;justify-content:space-between;gap:16px;margin-bottom:6px;",
                    strong { style:"font-size:15px;font-weight:600;", "“{title}” is in the folder of “{song}”" }
                    button { "data-testid":"own-song-close", title:"Close", style:CLOSE, onclick:move |_| asking.set(None), "×" }
                }
                button { "data-testid":"open-as-its-own-song", style:"{CHOICE}{FIRST}",
                    onclick:move |_| {
                        asking.set(None);
                        crate::launcher::press_open_as_its_own_song(&copying, &file);
                    },
                    span { style:"flex:none;", "Open as its own song" }
                    span { style:"color:#dbe6fb;font-size:13px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;", "copy in {own}" }
                }
                button { "data-testid":"open-the-folders-song", style:CHOICE,
                    onclick:move |_| {
                        asking.set(None);
                        crate::launcher::press_open(&screen, &folder);
                    },
                    span { "Open “{song}”" }
                }
            }
        }
    }
}
