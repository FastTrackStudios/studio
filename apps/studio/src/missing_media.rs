//! The line that says a song's media wasn't where the song names it: how
//! many files were found and are played from where they are, how many are
//! still missing, and a folder to look in for those.

use dioxus::prelude::*;
use media_finding::Finding;

use crate::folder_pick::{For, Pick};
use crate::screen::Screen;

/// What the line says; none when nothing was missing.
#[must_use]
pub fn says(finding: &Finding) -> Option<String> {
    let files = |n: usize| {
        if n == 1 {
            "1 missing file".to_owned()
        } else {
            format!("{n} missing files")
        }
    };
    match (finding.found.len(), finding.missing.len()) {
        (0, 0) => None,
        (0, missing) => Some(files(missing)),
        (found, 0) => Some(format!("{} found", files(found))),
        (found, missing) => Some(format!("{} found · {missing} still missing", files(found))),
    }
}

/// The notices and the missing-files line ask the same question. Only
/// changing the items or finding files can change which repairs were undone.
pub(crate) struct Standing {
    items: item::Items,
    finding: Finding,
    now: Finding,
}

pub(crate) fn current(screen: &Screen) -> Option<Finding> {
    let shown = screen.missing_media.read();
    let mut kept = screen.media_standing.borrow_mut();
    let Some(finding) = shown.as_ref().filter(|finding| !finding.found.is_empty()) else {
        *kept = None;
        return shown.clone();
    };
    let project = screen.project.read();
    if let Some(last) = kept.as_ref()
        && last.items.shares(&project.items)
        && last.finding == *finding
    {
        return Some(last.now.clone());
    }
    let now = finding.standing(audio_item::sources(project.items.all()));
    *kept = Some(Standing {
        items: project.items.clone(),
        finding: finding.clone(),
        now: now.clone(),
    });
    Some(now)
}

#[component]
pub fn MissingMediaHere() -> Element {
    let home = try_use_context::<components::WindowKeys>();
    let screen: Screen = use_context();
    let mut open = screen.status.open;
    let mut listing = use_signal(|| false);
    // As it stands: undone, what was found is missing again.
    let watch = screen.clone();
    let now = use_memo(move || current(&watch))();
    let Some((says, finding)) = now.as_ref().and_then(|finding| Some((says(finding)?, finding))) else {
        return rsx! {};
    };
    let lacks = !finding.missing.is_empty();
    let dot = if lacks { "#f59e0b" } else { "#22c55e" };
    let hand = if lacks { "pointer" } else { "default" };
    let button = "flex:0 0 auto; height:28px; padding:0 12px; display:flex; align-items:center; border-radius:7px; background:#2e2e33; font-size:12px; cursor:pointer;";
    let beside = screen.clone();
    let choosing = screen.clone();
    // Nothing found yet: it may only not have been looked for (a session's
    // files are counted as it opens, never moved).
    let unsought = lacks && finding.found.is_empty();
    rsx! {
        div {
            "data-testid": "missing-media",
            style: "flex:0 0 auto; display:flex; flex-direction:column; border-bottom:1px solid #2e2e33; background:#18181b;",
            div { style: "min-height:40px; display:flex; align-items:center; gap:10px; padding:0 12px; font-size:13px;",
                div { style: "flex:0 0 auto; width:8px; height:8px; border-radius:4px; background:{dot};" }
                div {
                    "data-testid": "missing-media-says",
                    style: "flex:1 1 0; min-width:0; min-height:40px; display:flex; align-items:center; cursor:{hand};",
                    onclick: move |_| if lacks { listing.toggle() },
                    "{says}"
                }
                if unsought {
                    div { "data-testid": "missing-media-find", style: button, onclick: move |_| beside.look_for_media(None), "Find" }
                }
                if lacks {
                    div {
                        "data-testid": "missing-media-folder",
                        style: button,
                        onclick: move |_| {
                            open.set(false);
                            let mut picking = choosing.picking;
                            picking.set(Some(Pick { what: For::MissingMedia, at: choosing.folder_to_start_in() }));
                        },
                        "Choose folder…"
                    }
                }
                div {
                    "data-testid": "missing-media-close",
                    title: "Close",
                    style: "flex:0 0 auto; width:28px; height:28px; display:flex; align-items:center; justify-content:center; font-size:16px; color:#a1a1aa; cursor:pointer;",
                    onclick: move |_| { open.set(false); if let Some(home) = home { home.0.call(()); } },
                    "×"
                }
            }
            if lacks && listing() {
                div { style: "max-height:180px; overflow-y:auto; padding:0 30px 10px; font-size:12px; line-height:20px; color:#a1a1aa;",
                    for path in finding.missing.iter() {
                        div { key: "{path}", style: "white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{path}" }
                    }
                }
            }
        }
    }
}
