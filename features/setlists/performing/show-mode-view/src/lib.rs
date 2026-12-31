//! The page a show is begun and ended on, on a phone, a tablet and a
//! computer: the set checked and locked, with everything found that would
//! stop it or spoil it and what to do about each; the whole show recorded,
//! and markers dropped in it; and how the last show went.
//!
//! What it says is [`model::shown`]'s, from what the engine answers; what a
//! press asks for is an [`Ask`]: the contracts' own actions, so a key and a
//! script do the same.

pub mod model;
#[cfg(test)]
mod tests;

use dioxus::prelude::*;
use show_mode::{ShowModeAction, check::Severity};
use show_recording::ShowRecordingAction;

use model::{Found, Last, Recording, Shown};

/// Narrower than this it's one column, a phone's.
const TWO: f64 = 700.0;

/// What a press asks of whoever shows the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// The check and entering take a moment for each song: off the window's
    /// own thread.
    Mode(ShowModeAction),
    Recording(ShowRecordingAction),
    /// The show recorded in this folder made a song of.
    Import(String),
    /// Back to the page this was opened from.
    Back,
}

/// A press, found by its `name` in the page's tests and by a remote.
#[component]
fn Press(
    name: &'static str,
    #[props(default)] class: &'static str,
    #[props(default)] on: Option<bool>,
    #[props(default)] disabled: bool,
    ask: Ask,
    children: Element,
) -> Element {
    let asking: EventHandler<Ask> = use_context();
    rsx! {
        button {
            class,
            "data-show": name,
            aria_pressed: on.map(|on| if on { "true" } else { "false" }),
            disabled,
            onclick: move |_| if !disabled { asking.call(ask.clone()) },
            {children}
        }
    }
}

/// The page over `shown`, `width` px wide till it's measured. `back` when
/// it was opened from another page. What's pressed goes to `on_ask`.
#[component]
pub fn ShowPage(shown: ReadSignal<Shown>, width: f64, #[props(default)] back: bool, on_ask: EventHandler<Ask>) -> Element {
    let mut drawn = use_signal(|| None::<f64>);
    let columns = if drawn().unwrap_or(width) < TWO { "one" } else { "two" };
    use_context_provider(|| on_ask);
    let page = shown.read();
    rsx! {
        style { {include_str!("show.css")} }
        div {
            class: "sm {columns}",
            "data-show-page": columns,
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size()
                    && size.width > 1.0
                    && *drawn.peek() != Some(size.width)
                {
                    drawn.set(Some(size.width));
                }
            },
            Mode { page: page.clone(), back }
            if let Some(why) = &page.refused {
                p { class: "sm-refused", role: "alert", "data-show-refused": "", "{why}" }
            }
            div { class: "sm-columns",
                div { class: "sm-column",
                    Check { page: page.clone() }
                }
                div { class: "sm-column",
                    Record { recording: page.recording.clone() }
                    if let Some(last) = &page.last { LastShow { last: last.clone() } }
                }
            }
        }
    }
}

/// Whether the show is on, over everything.
#[component]
fn Mode(page: Shown, back: bool) -> Element {
    let says = match (&page.since, page.checking) {
        (Some(since), _) => format!("The show is on, {since}"),
        (None, true) => "Checking the set".to_owned(),
        (None, false) => "Rehearsal".to_owned(),
    };
    let on = page.since.is_some();
    rsx! {
        div { class: if on { "sm-mode on" } else { "sm-mode" }, "data-show-mode": "{says}",
            if back { Press { name: "back", ask: Ask::Back, "Back" } }
            b { "{says}" }
            if on {
                Press { name: "leave", class: "leave", ask: Ask::Mode(ShowModeAction::LeaveShow), "End the show" }
            } else {
                Press { name: "enter", class: "enter", disabled: page.checking || !page.set, ask: Ask::Mode(ShowModeAction::EnterShow), "Start the show" }
            }
        }
        p { class: "sm-means",
            if on { "Nothing can be edited, and work in the background waits." }
            else if page.set { "Starting it checks the set, then locks it: nothing can be edited till it ends." }
            else { "Open a setlist to start its show." }
        }
    }
}

#[component]
fn Check(page: Shown) -> Element {
    rsx! {
        div { class: "sm-head",
            b { "The set" }
            Press { name: "check", disabled: page.checking || !page.set, ask: Ask::Mode(ShowModeAction::CheckShow),
                if page.checking { "Checking" } else { "Check it" }
            }
        }
        if let Some(checked) = &page.checked {
            p { class: "sm-checked", "data-show-checked": "", "{checked}" }
        }
        for (n, found) in page.found.iter().enumerate() {
            Finding { key: "{n}", found: found.clone() }
        }
    }
}

#[component]
fn Finding(found: Found) -> Element {
    let (class, word) = match found.severity {
        Severity::Blocks => ("sm-found stops", "Stops the show"),
        Severity::Warns => ("sm-found warns", "May go wrong"),
        Severity::Notes => ("sm-found", "Worth knowing"),
    };
    rsx! {
        div { class, "data-show-found": "{word}",
            small { "{word}" if !found.place.is_empty() { " · {found.place}" } }
            b { "{found.what}" }
            if !found.fix.is_empty() { span { "{found.fix}" } }
        }
    }
}

/// The whole show recorded, and a marker in it.
#[component]
fn Record(recording: Recording) -> Element {
    let on = recording.length.is_some();
    rsx! {
        div { class: "sm-head", b { "Recording the show" } }
        div { class: if on { "sm-roll on" } else { "sm-roll" }, "data-show-recording": "{on}",
            span { class: "t",
                match &recording.length {
                    Some(length) if recording.waits => rsx! { b { "Waiting for the sound card" } small { "{length} so far" } },
                    Some(length) => rsx! { b { "{length}" } small { "{recording.takes}" } },
                    None => rsx! { b { "Not recording" } small { "{recording.takes}" } },
                }
            }
            if on {
                Press { name: "stop", class: "stop", ask: Ask::Recording(ShowRecordingAction::StopShowRecording), "Stop" }
            } else {
                Press { name: "record", ask: Ask::Recording(ShowRecordingAction::StartShowRecording { folder: None }), "Record" }
            }
        }
        if let Some(trouble) = &recording.trouble {
            p { class: "sm-refused", "{trouble}" }
        }
        Press { name: "marker", class: "wide", ask: Ask::Recording(ShowRecordingAction::DropMarker { name: None, color: None }), "Mark this moment" }
        Press {
            name: "with-show",
            class: "wide",
            on: recording.with_show,
            ask: Ask::Recording(ShowRecordingAction::SetWithShow { on: !recording.with_show }),
            if recording.with_show { "Every show is recorded" } else { "Record every show" }
        }
        if let Some(folder) = recording.last.clone().filter(|_| !on) {
            Press { name: "import", class: "wide", ask: Ask::Import(folder), "Open the last one as a song" }
        }
    }
}

#[component]
fn LastShow(last: Last) -> Element {
    rsx! {
        div { class: "sm-head", b { "{last.title}" } }
        p { class: if last.gaps.is_empty() { "sm-checked" } else { "sm-checked bad" }, "data-show-last": "", "{last.summary}" }
        for (n, gap) in last.gaps.iter().enumerate() {
            div { key: "gap-{n}", class: "sm-gap", "{gap}" }
        }
        for (n, song) in last.songs.iter().enumerate() {
            div { key: "song-{n}", class: "sm-song", span { "{song.title}" } em { "{song.length}" } }
        }
    }
}
