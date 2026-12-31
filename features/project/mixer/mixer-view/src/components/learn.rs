//! A strip's control given to a controller's knob or fader: rows in its
//! right-press list, and while one is waited for, what for, over the strips.

use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::hit::Control;
use mixer_view_model::inserts::Ask;
use mixer_view_model::learn::{self, LEARNED, Learn, Learned};
use mixer_view_model::list::Row;

/// The controllers, where there are any to hear (a computer's engine).
#[derive(Clone, Copy, PartialEq)]
pub struct LearnHost {
    /// What a strip's control has of them now.
    pub learned: Callback<(StripId, Control), Learned>,
    pub ask: Callback<(StripId, Control, Learn)>,
    /// What's waited for, in words.
    pub waiting: ReadSignal<Option<String>>,
}

/// `control`'s rows, none without a host or for one no controller works.
pub(super) fn rows(id: StripId, control: Control) -> Vec<Row<Ask>> {
    let works = LEARNED.iter().any(|(_, is)| *is == control) && !(id == StripId::MASTER && matches!(control, Control::Solo | Control::Arm));
    let Some(host) = try_consume_context::<LearnHost>().filter(|_| works) else {
        return Vec::new();
    };
    let rows = learn::rows(&host.learned.call((id, control)));
    rows.into_iter().map(|row| row.map(&|ask| Ask::Learn(id, control, ask))).collect()
}

/// Every control's, one list inside each row.
pub(super) fn all(id: StripId) -> Vec<Row<Ask>> {
    let each = LEARNED.iter().map(|(name, control)| (name, rows(id, *control)));
    each.filter(|(_, rows)| !rows.is_empty())
        .map(|(name, rows)| Row::Sub((*name).into(), rows))
        .collect()
}

pub(super) fn ask(id: StripId, control: Control, what: Learn) {
    if let Some(host) = try_consume_context::<LearnHost>() {
        host.ask.call((id, control, what));
    }
}

/// What to do now, over the strips' foot, while one is waited for: a press
/// stops waiting.
#[component]
pub(super) fn Waiting() -> Element {
    let Some(host) = try_use_context::<LearnHost>() else {
        return rsx! {};
    };
    let waiting = host.waiting.read();
    let Some(what) = waiting.as_ref() else { return rsx! {} };
    let accent = ::theme::current::use_look().chrome.accent.css();
    rsx! {
        button {
            r#type: "button",
            "data-learn-waiting": "{what}",
            title: "Stop waiting",
            style: "position:absolute; z-index:6; left:8px; bottom:8px; height:28px; max-width:calc(100% - 16px); padding:0 10px; box-sizing:border-box; display:flex; align-items:center; gap:8px; border:1px solid {accent}; border-radius:6px; background:#0b0b0d; color:#f4f4f5; font-size:12px; white-space:nowrap; overflow:hidden; cursor:pointer;",
            onmousedown: move |evt: MouseEvent| evt.stop_propagation(),
            onclick: move |_| host.ask.call((StripId::MASTER, Control::Fader, Learn::Cancel)),
            "Move a knob or fader for {what}"
            span { style: "color:{accent}; font-size:14px;", "×" }
        }
    }
}
