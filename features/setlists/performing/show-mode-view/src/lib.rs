//! The page a show is begun and ended on, on a phone, a tablet and a
//! computer: the set checked and locked, with everything found that would
//! stop it or spoil it and what to do about each; the whole show recorded,
//! and markers dropped in it; another computer stood by for, and its show
//! taken over; and how the last show went.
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
use standby::StandbyAction;

use model::{Backup, Found, Last, Recording, Shown, Turn};

/// Narrower than this it's one column, a phone's.
const TWO: f64 = 700.0;

/// What a press asks of whoever shows the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// The check and entering take a moment for each song: off the window's
    /// own thread.
    Mode(ShowModeAction),
    Recording(ShowRecordingAction),
    Standby(StandbyAction),
    /// Stand by for the computer at `main`; `pass`: its show link's, unless
    /// this one knows it.
    StandBy {
        main: String,
        pass: String,
    },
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
                    BackupComputer { backup: page.backup.clone() }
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

/// A show isn't taken by a hand that slipped: pressed once, it asks.
#[component]
fn TakeOver() -> Element {
    let asking: EventHandler<Ask> = use_context();
    let mut sure = use_signal(|| false);
    rsx! {
        button {
            class: if sure() { "wide sm-take" } else { "wide" },
            "data-show": "take-over",
            onclick: move |_| {
                if sure() {
                    asking.call(Ask::Standby(StandbyAction::TakeOver));
                }
                sure.toggle();
            },
            if sure() { "Press again to take the show over" } else { "Take the show over" }
        }
    }
}

/// Another computer's show played along with, and taken over.
#[component]
fn BackupComputer(backup: Backup) -> Element {
    let asking: EventHandler<Ask> = use_context();
    let mut main = use_signal(|| None::<String>);
    let mut pass = use_signal(String::new);
    let typed = main().unwrap_or_else(|| backup.settings.main.clone());
    let ready = !typed.trim().is_empty();
    rsx! {
        div { class: "sm-head", b { "Backup computer" } }
        p { class: if backup.well { "sm-checked" } else { "sm-checked bad" }, "data-show-backup": "", "{backup.says}" }
        if let Some(differs) = &backup.differs {
            p { class: "sm-checked bad", "data-show-differs": "", "{differs}" }
        }
        match backup.turn {
            Turn::Alone => rsx! {
                input {
                    class: "sm-typed",
                    "data-show": "standby-main",
                    r#type: "text",
                    placeholder: "Its name or address",
                    value: "{typed}",
                    oninput: move |event| main.set(Some(event.value())),
                }
                input {
                    class: "sm-typed",
                    "data-show": "standby-pass",
                    r#type: "password",
                    placeholder: "Its show link's pass",
                    value: "{pass}",
                    oninput: move |event| pass.set(event.value()),
                }
                button {
                    class: "wide",
                    "data-show": "stand-by",
                    disabled: !ready,
                    onclick: move |_| if ready {
                        asking.call(Ask::StandBy { main: typed.trim().to_owned(), pass: std::mem::take(&mut *pass.write()) });
                    },
                    "Stand by for it"
                }
            },
            Turn::Theirs => rsx! {
                TakeOver {}
                Press { name: "stand-alone", class: "wide", ask: Ask::Standby(StandbyAction::StandAlone), "Stand by no more" }
            },
            Turn::Ours => rsx! {
                Press {
                    name: "give-back",
                    class: "wide",
                    disabled: backup.stays.is_some(),
                    ask: Ask::Standby(StandbyAction::GiveBack),
                    if let Some(why) = &backup.stays { "Give the show back: {why}" } else { "Give the show back" }
                }
                Press { name: "stand-alone", class: "wide", ask: Ask::Standby(StandbyAction::StandAlone), "Keep it for good" }
            },
        }
        if backup.turn != Turn::Ours {
            Press {
                name: "automatic",
                class: "wide",
                on: backup.settings.automatic,
                ask: Ask::Standby(StandbyAction::SetPolicy {
                    automatic: !backup.settings.automatic,
                    quiet_ms: backup.settings.quiet_ms,
                    tone: backup.settings.tone,
                }),
                if backup.settings.automatic { "Takes over by itself once it's quiet" } else { "Takes over only when pressed" }
            }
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
