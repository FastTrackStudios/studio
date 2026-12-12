//! Signal's window: the mode bar over the launcher's frame as Signal
//! (`App::Signal`), the Overview its set's songs and their rigs, Signal's
//! view the rig's pages (`signal-live-view`).

use std::time::Duration;

use dioxus::prelude::*;
use launcher_model::navigation::{Opened, Where};
use launcher_model::phone_page::RigPage;
use launcher_model::{Does, RunningOrder, SessionFacts, SongSheet};
use signal_live_view::{LiveRef, RigHere, RigState};

use crate::host::{HostRef, RigNow};
use crate::mode::Link;
use crate::navigation::{arrive, following, opening, rig_page};

/// How often the links are polled.
const TICK: Duration = Duration::from_millis(50);
/// The mode bar's height, logical px.
pub const MODE_BAR: f64 = 44.0;

/// Signal's window, `width` logical px wide, on `host`.
#[component]
pub fn SignalApp(host: HostRef, width: f64) -> Element {
    // The launcher's frame reads the width as a signal: kept with the prop.
    let mut shown_width = use_signal(|| width);
    if *shown_width.peek() != width {
        shown_width.set(width);
    }
    let home = use_signal(|| host.0.launcher());
    let opens_on = use_hook(|| host.0.opens_on());
    let mut at = use_signal(|| opening(opens_on.clone()));
    let mut order = use_signal(|| opens_on.as_ref().and_then(|set| host.0.order(set)));
    let session = use_signal(|| None::<SessionFacts>);
    let song = use_signal(|| None::<SongSheet>);
    // Counted on each Load, Unload and rig the device changes: the rig's
    // pages are made again from the host.
    let mut made = use_signal(|| 0_u32);
    let mut link = use_signal(|| Link::None);
    let mut playing = use_signal(|| None::<(setlist::EntryId, bool)>);
    {
        let host = host.clone();
        use_future(move || {
            let host = host.clone();
            async move {
                loop {
                    let tick = host.0.tick();
                    if tick.rig_changed {
                        made += 1;
                    }
                    if *link.peek() != tick.link {
                        link.set(tick.link);
                    }
                    if *playing.peek() != tick.following {
                        playing.set(tick.following);
                        if let (Some((entry, _)), Some(order)) = (tick.following, order.peek().as_ref()) {
                            let next = following(&at.peek(), order, entry);
                            if next != *at.peek() {
                                at.set(next);
                            }
                        }
                    }
                    futures_timer::Delay::new(TICK).await;
                }
            }
        });
    }
    let on_does = {
        let host = host.clone();
        move |does: Does| match does {
            Does::Go(next) => {
                let set = next.stack.iter().rev().find_map(|opened| match opened {
                    Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
                    Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
                });
                if set.as_ref() != order.peek().as_ref().map(|order| &order.id) {
                    order.set(set.as_ref().and_then(|set| host.0.order(set)));
                }
                at.set(arrive(next));
            }
            // Signal plays no tracks and makes no projects: the rest is
            // other apps' (refused by the model before it gets here).
            other => tracing::debug!(?other, "not Signal's"),
        }
    };
    let page = match rig_page(at.read().tab()) {
        Some(page) => rsx! { RigPageNow { key: "{made}", host: host.clone(), page, made } },
        None => rsx! {},
    };
    let title = playing().and_then(|(entry, _)| title_of(order.read().as_ref(), entry));
    let rig = use_memo({
        let host = host.clone();
        move || {
            made();
            host.0.rig()
        }
    });
    let mode = host.0.mode();
    rsx! {
        div {
            "data-signal": "",
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:#000; color:#e8e8ea; font:400 14px/1.3 system-ui, sans-serif;",
            ModeBar {
                mode: mode.name(),
                kind: mode.kind(),
                words: mode.words(),
                link: link(),
                following: title.map(|title| (title, playing().is_some_and(|(_, on)| on))),
                rig: rig(),
                on_load: {
                    let host = host.clone();
                    move |load: bool| {
                        host.0.load(load);
                        made += 1;
                    }
                },
            }
            div { style: "position:relative; flex:1 1 0px; min-height:0; display:flex;",
                launcher_view::LauncherPage { home, at, order, session, song, width: shown_width, page, on_does }
            }
        }
    }
}

/// A song's title in `order`, by its entry.
fn title_of(order: Option<&RunningOrder>, entry: setlist::EntryId) -> Option<String> {
    order?.songs().iter().find(|row| row.entry == entry).map(|row| row.title.clone())
}

/// The mode, the link, the song Session plays, and the rig with Load or
/// Unload: along the top of every page.
#[component]
fn ModeBar(
    mode: &'static str,
    kind: &'static str,
    words: String,
    link: Link,
    following: Option<(String, bool)>,
    rig: RigNow,
    on_load: EventHandler<bool>,
) -> Element {
    let (rig_words, press, label) = match &rig {
        RigNow::None { failed: Some(why) } => (format!("No rig loaded: {why}"), "load", "Load rig"),
        RigNow::None { failed: None } => ("No rig loaded".to_owned(), "load", "Load rig"),
        RigNow::Asked => ("Loading on the device…".to_owned(), "unload", "Unload"),
        RigNow::Playing { profile, device } => (format!("{profile} · {device}"), "unload", "Unload"),
    };
    let load = press == "load";
    rsx! {
        div {
            "data-signal-mode": kind,
            title: "{words}",
            style: "flex:0 0 {MODE_BAR}px; display:flex; align-items:center; gap:12px; padding:0 12px; border-bottom:1px solid #1d1f24; background:#0b0c0f; box-sizing:border-box; white-space:nowrap; overflow:hidden;",
            b { style: "color:#5fd38d; font-weight:700;", "Signal" }
            span { "data-signal-mode-name": "", style: "padding:2px 8px; border-radius:10px; background:#16261c; color:#8fe0ad;", "{mode}" }
            if link != Link::None {
                span { "data-signal-link": link.kind(), style: "color:#9aa0aa;", "{link.words()}" }
            }
            if let Some((title, on)) = following {
                span { "data-signal-following": "{title}", style: "color:#e8e8ea; overflow:hidden; text-overflow:ellipsis;",
                    if on { "Session plays " } else { "Session is on " }
                    b { "{title}" }
                }
            }
            span { style: "flex:1;" }
            span { "data-signal-rig": rig.kind(), style: "color:#9aa0aa; overflow:hidden; text-overflow:ellipsis;", "{rig_words}" }
            button {
                "data-signal-press": press,
                style: "flex:none; padding:6px 12px; border-radius:8px; border:1px solid #2b5d3d; background:#143021; color:#bff0d0; font:600 13px system-ui, sans-serif;",
                onclick: move |_| on_load.call(load),
                "{label}"
            }
        }
    }
}

/// A rig page as the rig is now: the host's `live` (the rig playing, else
/// the profile unplugged), with Load and Unload in its sidebar too.
#[component]
fn RigPageNow(host: HostRef, page: RigPage, made: Signal<u32>) -> Element {
    let live = use_hook(|| host.0.live());
    let state = match host.0.rig() {
        RigNow::Playing { .. } | RigNow::Asked => RigState::Loaded,
        RigNow::None { failed } => RigState::Controller { failed },
    };
    {
        let host = host.clone();
        use_context_provider(|| RigHere {
            state,
            on_load: EventHandler::new(move |load: bool| {
                host.0.load(load);
                made += 1;
            }),
        });
    }
    let live = LiveRef(live);
    rsx! {
        div { "data-home-switches": "", "data-signal-page": page_name(page), style: "position:absolute; inset:0; display:flex; padding:12px 12px 96px; box-sizing:border-box;",
            match page {
                RigPage::Profile => rsx! { signal_live_view::SignalProfile { live } },
                RigPage::Switches => rsx! { signal_live_view::SignalSwitches { live } },
                RigPage::Macros => rsx! { signal_live_view::SignalMacros { live } },
                RigPage::Browser => rsx! { signal_live_view::SignalBrowser { live } },
            }
        }
    }
}

/// A rig page's name, for a script.
fn page_name(page: RigPage) -> &'static str {
    match page {
        RigPage::Profile => "signal",
        RigPage::Switches => "switches",
        RigPage::Macros => "macros",
        RigPage::Browser => "browser",
    }
}

/// Where a window opened on `set` starts, for a caller that draws it
/// itself.
#[must_use]
pub fn starts_at(set: Option<setlist::SetlistId>) -> Where {
    opening(set)
}

impl SignalAppProps {
    /// [`SignalApp`]'s props, for a window or a test that makes the
    /// virtual DOM itself (they're not built by literal outside this crate).
    #[must_use]
    pub fn new(host: HostRef, width: f64) -> SignalAppProps {
        SignalAppProps { host, width }
    }
}
