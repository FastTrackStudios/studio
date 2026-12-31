//! What's called ([`call`]), across the top of every window of every
//! computer in the session: its words large enough for the far side of a
//! stage, the bars left, and who called it. A press takes it off every
//! screen. Nothing's called: no band, and no room kept for it.

#[cfg(test)]
mod tests;

use call::CallNow;
use dioxus::prelude::*;

/// What the band says.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub text: String,
    /// `in 3 bars`.
    pub when: String,
    /// Who called it; none for what the set has queued.
    pub by: String,
    /// Why it wasn't spoken.
    pub unsaid: Option<String>,
}

/// The band over `now`, if anything's called.
pub fn shown(now: &CallNow) -> Option<Shown> {
    let call = now.calls.standing.as_ref()?;
    Some(Shown {
        text: call.text.clone(),
        when: match now.bars_to_go {
            None => String::new(),
            Some(0) => "now".into(),
            Some(1) => "in 1 bar".into(),
            Some(bars) => format!("in {bars} bars"),
        },
        by: call.by.clone(),
        unsaid: now.unsaid.clone(),
    })
}

/// The band. A press asks for the call to be taken off.
#[component]
pub fn CallBand(call: ReadSignal<Option<Shown>>, on_clear: EventHandler<()>) -> Element {
    let call = call.read();
    let Some(call) = call.as_ref() else {
        return rsx! {};
    };
    rsx! {
        style { {include_str!("band.css")} }
        button {
            class: "call-band",
            "data-call": "",
            aria_label: "{call.text} {call.when}. Press to clear it",
            onclick: move |_| on_clear.call(()),
            b { "{call.text}" }
            span { class: "when", "{call.when}" }
            span { class: "by",
                if let Some(why) = &call.unsaid { i { "{why}" } }
                "{call.by}"
            }
        }
    }
}
