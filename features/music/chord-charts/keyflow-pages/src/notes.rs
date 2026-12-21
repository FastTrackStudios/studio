//! What the app says about the library and the open chart: Home's line above
//! the library (who it is, or why it's only examples), a song being opened or
//! not opening, and the status line's Saving, Saved, Not saved.

use app_frame::look::{DIM, FAINT, INK, RIM};
use dioxus::prelude::*;

use crate::parts::ACCENT;
use crate::state::Keyflow;
use crate::supply::Opening;

/// Home's lines above the library: the app's banner (with its button), and
/// the song being opened or the one that didn't.
#[component]
pub fn LibraryNotes() -> Element {
    let keyflow: Keyflow = use_context();
    let banner = keyflow.supply.read().as_ref().and_then(|supply| supply.banner.clone());
    let opening = keyflow.opening.read().clone();
    let mut opening_signal = keyflow.opening;
    rsx! {
        if let Some(banner) = banner {
            div {
                "data-library-banner": "",
                style: "display:flex; align-items:center; gap:12px; flex-wrap:wrap; padding:12px 16px; border-radius:10px; border:1px solid {RIM}; background:#171016; color:{INK};",
                span { style: "flex:1 1 220px; min-width:0; color:{DIM};", "{banner.text}" }
                if let Some(offer) = banner.offer {
                    button {
                        "data-action": "library.offer",
                        style: "padding:6px 14px; border-radius:999px; border:0; background:{ACCENT}; color:#0B0B0F; font:700 12px system-ui, sans-serif; cursor:pointer;",
                        onclick: move |_| (offer.press)(),
                        "{offer.label}"
                    }
                }
            }
        }
        if let Some(said) = opening.said() {
            div {
                "data-opening-song": if matches!(opening, Opening::Failed { .. }) { "failed" } else { "reading" },
                role: "status",
                style: "display:flex; align-items:center; gap:12px; padding:10px 14px; border-radius:8px; border:1px solid {RIM}; background:#171016; color:{INK};",
                span { style: "flex:1 1 0; min-width:0;", "{said}" }
                if matches!(opening, Opening::Failed { .. }) {
                    button {
                        "data-action": "library.dismiss",
                        style: "padding:4px 10px; border-radius:6px; border:1px solid {RIM}; background:transparent; color:{DIM}; font-size:12px; cursor:pointer;",
                        onclick: move |_| opening_signal.set(Opening::Idle),
                        "Dismiss"
                    }
                }
            }
        }
    }
}

/// The status line's word on the open chart's changes: Saving…, Saved, or
/// Not saved and why. Nothing until something has changed.
#[component]
pub fn SaveMark() -> Element {
    let keyflow: Keyflow = use_context();
    let saving = keyflow.saving.read().clone();
    let Some(said) = saving.said() else { return rsx! {} };
    let ink = if matches!(saving, crate::supply::Saving::Failed(_)) {
        "#FD7273"
    } else {
        FAINT
    };
    let said_in_full = said.clone();
    use crate::supply::Saving;
    let kind = match saving {
        Saving::Saving => "saving",
        Saving::Saved => "saved",
        Saving::Merged => "merged",
        Saving::KeptAs(_) => "kept-as-copy",
        Saving::Failed(_) | Saving::Idle => "failed",
    };
    rsx! {
        span { "data-save": "{kind}", title: "{said_in_full}", style: "color:{ink}; max-width:40%; overflow:hidden; text-overflow:ellipsis;", "{said}" }
    }
}
