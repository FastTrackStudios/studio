//! A notice about the open song in the status list,
//! its list under it when it's clicked.

use dioxus::prelude::*;

/// As many rows as are listed without being asked for.
const FEW: usize = 8;

/// Closing the list leaves the notice available while its rows remain.
#[component]
pub fn ListedLine(name: &'static str, says: Option<String>, rows: Vec<String>, onreview: Option<EventHandler<()>>) -> Element {
    let home = try_use_context::<components::WindowKeys>();
    let status = try_use_context::<crate::screen::Screen>().map(|s| s.status.open);
    // Folded out or in by hand; until then it lists what's few.
    let mut asked = use_signal(|| None::<bool>);
    let Some(says) = says else {
        return rsx! {};
    };
    let shown = rows;
    let listing = asked().unwrap_or(shown.len() <= FEW);
    rsx! {
        div {
            "data-testid": name,
            style: "flex:0 0 auto; display:flex; flex-direction:column; border-bottom:1px solid #2e2e33; background:#18181b;",
            div { style: "min-height:40px; display:flex; align-items:center; gap:10px; padding:0 12px; font-size:13px;",
                div { style: "flex:0 0 auto; width:8px; height:8px; border-radius:4px; background:#f59e0b;" }
                div {
                    "data-testid": "{name}-says",
                    style: "flex:1 1 0; min-width:0; min-height:40px; display:flex; align-items:center; cursor:pointer;",
                    onclick: move |_| asked.set(Some(!listing)),
                    "{says}"
                    span { style: "padding-left:8px; color:#a1a1aa;", if listing { "▾" } else { "▸" } }
                }
                if let Some(review)=onreview {
                    button { "data-testid":"review-effects",style:"color:#90bfff;background:#212d40;padding:6px 12px;border-radius:4px;",onclick:move |_|review.call(()),"Replace with ours…"}
                }
                div {
                    "data-testid": "{name}-close",
                    title: "Close",
                    style: "flex:0 0 auto; width:28px; height:28px; display:flex; align-items:center; justify-content:center; font-size:16px; color:#a1a1aa; cursor:pointer;",
                    onclick: move |_| {
                        if let Some(mut open) = status { open.set(false); } else { asked.set(Some(false)); }
                        if let Some(home) = home { home.0.call(()); }
                    },
                    "×"
                }
            }
            if listing {
                div { style: "max-height:180px; overflow-y:auto; padding:0 30px 10px; font-size:12px; line-height:20px; color:#a1a1aa;",
                    for (at, row) in shown.into_iter().enumerate() {
                        div { key: "{at}", "data-listed": "{name}", style: "overflow-wrap:anywhere;", "{row}" }
                    }
                }
            }
        }
    }
}

/// How a song imported differs from its file.
#[component]
pub fn NotImportedHere() -> Element {
    let screen: crate::screen::Screen = use_context();
    let rows = (screen.not_imported)();
    rsx! {
        ListedLine { name: "not-imported", says: differs(rows.len()), rows: rows.to_vec() }
    }
}

/// What its line says of `count` differences.
#[must_use]
pub fn differs(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 thing differs from the REAPER project".to_owned()),
        n => Some(format!("{n} things differ from the REAPER project")),
    }
}
