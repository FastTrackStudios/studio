//! The list over the panel a face's file button opens: the files on offer,
//! narrowed by what's typed, the chosen one lit. The arrow keys go through
//! it, Enter takes the one they are at, Escape (the panel's, which has the
//! key after this) puts it away.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::html::{ScrollLogicalPosition, ScrollToOptions};
use dioxus::prelude::*;

use crate::files::{Offered, matching, place, stepped};
use crate::window::take_keyboard;

/// The rows made at once: a library of thousands opens as fast as a small
/// one, the rest on their button at the end.
const ROWS: usize = 200;

const COVER: &str = "position:absolute; inset:0; z-index:20; display:flex; flex-direction:column; background:#0d0d0ef7; color:#e4e4e4; font-family:inherit;";
const HEAD: &str = "display:flex; align-items:center; gap:14px; padding:10px 16px; border-bottom:1px solid #ffffff14;";
const FIELD: &str = "flex:1; min-width:0; height:36px; padding:0 14px; border-radius:10px; border:1px solid #ffffff1f; background:#050506; color:#f7f7f7; font-size:15px; outline:none;";
const CLOSE: &str = "flex:none; width:36px; height:36px; border-radius:18px; border:1px solid #ffffff1f; background:linear-gradient(180deg,#2a2a2c,#161617); color:#c6c6c6; font-size:18px; line-height:1;";
const LIST: &str = "flex:1; min-height:0; overflow:auto; padding:8px 10px; display:flex; flex-direction:column; gap:2px;";

/// A row's look: the chosen file is a raised cap with the light on its
/// edge, the one the keys are at has a rim.
fn row(chosen: bool, at: bool) -> String {
    let ground = if chosen {
        "background:linear-gradient(180deg,#323234,#1c1c1e); color:#f7f7f7; box-shadow:inset 0 1px 0 #ffffff33, 0 0 14px #ffffff14;"
    } else if at {
        "background:#1a1a1c; color:#f7f7f7;"
    } else {
        "background:transparent; color:#e4e4e4;"
    };
    let rim = if at { "#ffffff3d" } else { "transparent" };
    format!(
        "flex:none; display:flex; align-items:center; justify-content:space-between; gap:16px; min-height:44px; padding:0 14px; border-radius:10px; border:1px solid {rim}; text-align:left; font-size:15px; font-family:inherit; {ground}"
    )
}

/// `offered`, for the picker called `label` of a block that holds `chosen`.
/// It holds the keyboard while it's open, ready to be typed in. `on_pick`:
/// the file to play, or none of them.
#[component]
pub(crate) fn FilePicker(
    label: String,
    offered: Vec<Offered>,
    chosen: Option<String>,
    narrow: Signal<String>,
    on_pick: EventHandler<Option<String>>,
    on_close: EventHandler<()>,
) -> Element {
    let _typing = use_hook(|| Rc::new(keyboard_focus::claim()));
    let mut field: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    let mut most = use_signal(|| ROWS);
    let shown = matching(&offered, &narrow.read());
    let more = shown.len().saturating_sub(most());
    let paths: Vec<String> = shown.iter().take(most()).map(|file| file.path.clone()).collect();
    // Where the keys are: at what plays, until something is typed.
    let mut at = use_signal(|| None::<usize>);
    let playing = paths.iter().position(|path| chosen.as_ref() == Some(path));
    let here = at().or(playing.filter(|_| narrow.read().is_empty())).unwrap_or(0);
    let rows: Rc<RefCell<BTreeMap<String, Rc<MountedData>>>> = use_hook(Rc::default);
    let keys = {
        let (rows, paths) = (Rc::clone(&rows), paths.clone());
        move |e: KeyboardEvent| {
            if e.key() == Key::Named(NamedKey::Enter) {
                e.prevent_default();
                if let Some(path) = paths.get(here) {
                    on_pick.call(Some(path.clone()));
                }
                return;
            }
            let by = match e.key() {
                Key::Named(NamedKey::ArrowDown) => 1,
                Key::Named(NamedKey::ArrowUp) => -1,
                Key::Named(NamedKey::PageDown) => 10,
                Key::Named(NamedKey::PageUp) => -10,
                _ => return,
            };
            e.prevent_default();
            let to = stepped(here, by, paths.len());
            at.set(Some(to));
            if let Some(row) = paths.get(to).and_then(|path| rows.borrow().get(path).cloned()) {
                spawn(async move {
                    let nearest = ScrollToOptions {
                        behavior: ScrollBehavior::Instant,
                        vertical: ScrollLogicalPosition::Nearest,
                        horizontal: ScrollLogicalPosition::Nearest,
                    };
                    // A host that can't scroll leaves it to the wheel.
                    let _ = row.scroll_to_with_options(nearest).await;
                });
            }
        }
    };
    rsx! {
        div { "data-file-picker": "{label}", style: COVER, onkeydown: keys,
            // A click in the list leaves the typing on.
            onpointerup: move |_| take_keyboard(field),
            div { style: HEAD,
                span { style: "font-size:15px; font-weight:600; color:#f7f7f7;", "{label}" }
                input { "data-file-narrow": "",
                    onmounted: move |e| {
                        field.set(Some(e.data()));
                        take_keyboard(field);
                    },
                    style: FIELD, placeholder: "Search", value: "{narrow}",
                    oninput: move |e| {
                        at.set(None);
                        narrow.set(e.value());
                    } }
                button { "data-file-close": "", "aria-label": "Close", style: CLOSE, onclick: move |_| on_close.call(()), "×" }
            }
            div { style: LIST,
                if chosen.is_some() && narrow.read().is_empty() {
                    button { "data-file-none": "", style: "{row(false, false)} color:#8f8f8f;", onclick: move |_| on_pick.call(None), "None" }
                }
                if shown.is_empty() {
                    div { style: "margin:auto; font-size:15px; color:#8f8f8f;", "No files" }
                }
                for (n, file) in shown.into_iter().take(most()).enumerate() {
                    {
                        let (rows, path, pick) = (Rc::clone(&rows), file.path.clone(), file.path.clone());
                        rsx! {
                            button { key: "{file.path}", "data-file": "{file.path}",
                                style: row(playing == Some(n), here == n),
                                onmounted: move |e| { rows.borrow_mut().insert(path.clone(), e.data()); },
                                onclick: move |_| on_pick.call(Some(pick.clone())),
                                span { style: "min-width:0; overflow:hidden; white-space:nowrap; text-overflow:ellipsis;", "{file.name}" }
                                span { style: "flex:none; max-width:40%; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; color:#8f8f8f; font-size:12px;", {place(&file.path)} }
                            }
                        }
                    }
                }
                if more > 0 {
                    button { "data-file-more": "", style: "{row(false, false)} color:#8f8f8f;", onclick: move |_| *most.write() += ROWS, "{more} more" }
                }
            }
        }
    }
}
