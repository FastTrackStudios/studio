//! What the app says about the library and the open chart: Home's line above
//! the library (who it is, or why it's only examples), a song being opened or
//! not opening, and the status line's Saving, Saved, Not saved.

use app_frame::look::{DIM, FAINT, INK, RIM};
use dioxus::prelude::*;

use crate::parts::{ACCENT, ON_ACCENT};
use crate::state::Keyflow;
use crate::supply::{Opening, Saving};

/// Home's lines above the library: the app's banner (with its button), and
/// the song being opened or the one that didn't.
#[component]
pub fn LibraryNotes() -> Element {
    let keyflow: Keyflow = use_context();
    let banner = keyflow.supply.read().as_ref().and_then(|supply| supply.banner.clone());
    // Import refused for want of what the banner offers (signing in) says so
    // with the same button: one of them, not both.
    let said_by_import = keyflow.imports.read().said.is_some() && banner.as_ref().is_some_and(|banner| banner.offer.is_some());
    let banner = banner.filter(|_| !said_by_import);
    let also = keyflow.supply.read().as_ref().map(|supply| supply.also.clone()).unwrap_or_default();
    let size = if keyflow.phone() {
        format!(
            "height:{}px; padding:0 18px; font:700 14px system-ui, sans-serif;",
            crate::arrangement::TOUCH
        )
    } else {
        "padding:6px 14px; font:700 12px system-ui, sans-serif;".to_owned()
    };
    rsx! {
        crate::made_here::MadeHereNote { later: false }
        if let Some(banner) = banner {
            div {
                "data-library-banner": "",
                style: "display:flex; align-items:center; gap:12px; flex-wrap:wrap; padding:12px 16px; border-radius:10px; border:1px solid {RIM}; background:#1D1E22; color:{INK};",
                span { style: "flex:1 1 220px; min-width:0; color:{DIM};", "{banner.text}" }
                if let Some(offer) = banner.offer {
                    button {
                        "data-action": "library.offer",
                        style: "{size} border-radius:999px; border:0; background:{ACCENT}; color:{ON_ACCENT}; cursor:pointer;",
                        onclick: move |_| (offer.press)(),
                        "{offer.label}"
                    }
                }
                for offer in also {
                    button {
                        key: "{offer.label}",
                        "data-action": "library.also",
                        style: "{size} border-radius:999px; border:1px solid {RIM}; background:transparent; color:{INK}; cursor:pointer;",
                        onclick: move |_| (offer.press)(),
                        "{offer.label}"
                    }
                }
            }
        }
        OpeningSong {}
    }
}

/// The song being read to be opened, or why it couldn't be.
#[component]
pub(crate) fn OpeningSong() -> Element {
    let keyflow: Keyflow = use_context();
    let mut opening_signal = keyflow.opening;
    let opening = opening_signal.read().clone();
    rsx! {
        if let Some(said) = opening.said() {
            div {
                "data-opening-song": if matches!(opening, Opening::Failed { .. }) { "failed" } else { "reading" },
                role: "status",
                style: "display:flex; align-items:center; gap:12px; padding:10px 14px; border-radius:8px; border:1px solid {RIM}; background:#1D1E22; color:{INK};",
                span { style: "flex:1 1 0; min-width:0;", "{said}" }
                if matches!(opening, Opening::Failed { .. }) {
                    button {
                        "data-action": "library.dismiss",
                        style: "padding:4px 10px; border-radius:6px; border:1px solid {RIM}; background:transparent; color:{DIM}; font-size:12px; cursor:pointer;",
                        onclick: move |_| {
                            opening_signal.set(Opening::Idle);
                            // The button goes, and would take the keyboard with it.
                            keyflow.page_takes_keys();
                        },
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
    let ink = if matches!(saving, Saving::Failed(_)) { "#FD7273" } else { FAINT };
    let said_in_full = said.clone();
    let kind = kind_of(&saving);
    rsx! {
        span { "data-save": "{kind}", title: "{said_in_full}", style: "color:{ink}; max-width:40%; overflow:hidden; text-overflow:ellipsis;", "{said}" }
    }
}

/// How a [`Saving`] is named for a test or an agent.
fn kind_of(saving: &Saving) -> &'static str {
    match saving {
        Saving::Saving => "saving",
        Saving::Saved | Saving::Here | Saving::HereForNow => "saved",
        Saving::Waiting(_) => "waiting",
        Saving::Merged => "merged",
        Saving::KeptAs(_) => "kept-as-copy",
        Saving::Failed(_) | Saving::Idle => "failed",
    }
}

/// What the chart's line begins with on a phone, in a word or two: how its
/// changes are kept (the rest of it is [`PhoneSaveNote`]'s).
#[must_use]
pub fn phone_line(saving: &Saving) -> &'static str {
    match saving {
        Saving::Idle => "",
        Saving::Saving => "Saving…",
        Saving::Saved | Saving::Merged => "Saved",
        // Short: the keys leave it half the width of a phone, after "Next: bar 12".
        Saving::Here | Saving::Waiting(_) => "Kept here",
        Saving::HereForNow => "Kept for now",
        Saving::KeptAs(_) => "Kept as a copy",
        Saving::Failed(_) => "Not saved",
    }
}

/// How the changes were kept, on a phone, when that isn't plainly Saved: a
/// change merged in, a copy made, or not saved and why, in full.
#[component]
pub fn PhoneSaveNote() -> Element {
    let keyflow: Keyflow = use_context();
    let saving = keyflow.saving.read().clone();
    if !matches!(saving, Saving::Merged | Saving::KeptAs(_) | Saving::Waiting(_) | Saving::Failed(_)) {
        return rsx! {};
    }
    let ink = if matches!(saving, Saving::Failed(_)) {
        "#FD7273"
    } else {
        "var(--as-text)"
    };
    rsx! {
        div {
            "data-save": kind_of(&saving),
            role: "status",
            style: "position:relative; z-index:2; flex:none; padding:8px 16px; background:var(--as-surface); border-top:1px solid var(--as-border); color:{ink}; font-size:13px; line-height:1.3;",
            "{saving.said().unwrap_or_default()}"
        }
    }
}

/// What isn't as it should be with the chart's document, for as long as it's shown.
#[component]
pub fn DocumentNote() -> Element {
    let keyflow: Keyflow = use_context();
    let Some(said) = keyflow.document_note() else { return rsx! {} };
    let place = if keyflow.phone() {
        "position:relative; z-index:2; flex:none; padding:8px 16px; background:var(--as-surface); border-top:1px solid var(--as-border); font-size:13px; line-height:1.3;"
    } else {
        "max-width:50%; overflow:hidden; text-overflow:ellipsis;"
    };
    rsx! {
        div { "data-document-note": "", role: "status", title: "{said}", style: "{place} color:#FD7273;", "{said}" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_device_keeps_is_no_reason_to_ask_before_leaving() {
        assert!(!Saving::Here.unsaved() && !Saving::Waiting(String::new()).unsaved());
        assert!(Saving::Saving.unsaved() && Saving::Failed(String::new()).unsaved());
    }

    #[test]
    fn a_phones_line_says_it_in_a_word_or_two() {
        assert_eq!(phone_line(&Saving::Idle), "");
        assert_eq!(phone_line(&Saving::Saving), "Saving…");
        assert_eq!(phone_line(&Saving::Saved), "Saved");
        assert_eq!(phone_line(&Saving::Here), "Kept here");
        assert_eq!(phone_line(&Saving::HereForNow), "Kept for now");
        assert_eq!(phone_line(&Saving::Waiting("No connection".into())), "Kept here");
        assert_eq!(phone_line(&Saving::Failed("no network".into())), "Not saved");
        assert_eq!(phone_line(&Saving::KeptAs("Tide 2".into())), "Kept as a copy");
    }
}
