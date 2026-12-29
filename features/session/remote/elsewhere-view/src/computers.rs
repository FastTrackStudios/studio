//! The person's other computers, wherever songs are listed: each one's
//! projects under it, and the code that pairs a new one.

use dioxus::prelude::*;
use home_machine::machines::Machine;

use crate::there::{Line, There, line};

/// What a person asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// The code another computer shows.
    Pair {
        code: String,
    },
    Forget {
        key: String,
    },
    /// See what the computer `key` offers.
    Look {
        key: String,
    },
    /// Open one of its projects, or a copy of it.
    Open {
        project: u64,
        copy: bool,
    },
    /// Go to the song it has open.
    Join,
    /// Leave its song.
    Back,
    /// A buffer as short as the line allows, or a second and a half.
    Listen {
        closely: bool,
    },
}

/// How a pairing goes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pairing {
    Trying,
    Paired(String),
    Failed(String),
}

/// What this device knows of the others.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Known {
    pub computers: Vec<Machine>,
    pub pairing: Option<Pairing>,
    pub problem: Option<String>,
    pub there: Option<There>,
}

const STYLE: &str = include_str!("../assets/computers.css");

/// Them all, and the way to pair another.
#[component]
pub fn Computers(known: ReadSignal<Known>, on: EventHandler<Do>) -> Element {
    let now = known.read();
    let mut pairs = use_signal(|| false);
    // Once it's paired its row says the rest, and the used code goes.
    let paired = use_memo(move || matches!(known.read().pairing, Some(Pairing::Paired(_))));
    use_effect(move || {
        if paired() {
            pairs.set(false);
        }
    });
    let paired = now.computers.iter().filter(|machine| machine.offers);
    rsx! {
        style { {STYLE} }
        div { class: "ew-list", "data-computers": "",
            for machine in paired {
                {
                    let there = now.there.clone().filter(|there| there.key == machine.key);
                    let says = there.as_ref().map(line).unwrap_or_else(|| "Its songs, played there and heard here".into());
                    let (key, open, on_account) = (machine.key.clone(), there.is_some(), machine.by_account.is_some());
                    rsx! {
                        div { key: "{machine.key}", class: "ew-computer",
                            button { class: "ew-row", "data-computer": "{machine.name}", aria_expanded: open,
                                onclick: move |_| on.call(Do::Look { key: key.clone() }),
                                Screen {}
                                span { class: "ew-mid",
                                    span { class: "ew-name", "{machine.name}" }
                                    span { class: "ew-says", "data-computer-line": "", "{says}" }
                                }
                            }
                            if let Some(there) = there {
                                Songs { there, on_account, on }
                            }
                        }
                    }
                }
            }
            button { class: "ew-row", "data-pair": "", aria_expanded: pairs(), onclick: move |_| pairs.toggle(),
                span { class: "ew-tile", "+" }
                span { class: "ew-mid", span { class: "ew-name", "Add a computer" } span { class: "ew-says", "Open its songs here, played there" } }
            }
            if pairs() {
                Pair { pairing: now.pairing.clone(), on }
            } else if let Some(Pairing::Paired(name)) = &now.pairing {
                p { class: "ew-says ew-paired", role: "status", "data-paired": "", "Paired with {name}" }
            }
            if let Some(problem) = &now.problem {
                p { class: "ew-problem", role: "alert", "{problem}" }
            }
        }
    }
}

#[component]
fn Screen() -> Element {
    rsx! {
        span { class: "ew-tile",
            svg { width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round",
                rect { x: "3", y: "4", width: "18", height: "12", rx: "2" }
                path { d: "M9 20h6M12 16v4" }
            }
        }
    }
}

#[component]
fn Pair(pairing: Option<Pairing>, on: EventHandler<Do>) -> Element {
    let mut typed = use_signal(String::new);
    let trying = pairing == Some(Pairing::Trying);
    let send = move || {
        if !typed.peek().trim().is_empty() {
            on.call(Do::Pair {
                code: typed.peek().trim().to_owned(),
            });
        }
    };
    rsx! {
        // Not a form: Blitz follows one's address, with the code in it.
        div { class: "ew-pair",
            label { r#for: "ew-code", "On that computer, in Session: Settings, Devices, Show a code. Type it here." }
            div { class: "ew-code",
                input { id: "ew-code", "data-pair-code": "", value: "{typed}", placeholder: "Code", autocapitalize: "characters", autocomplete: "off", spellcheck: "false", enterkeyhint: "go",
                    oninput: move |event| typed.set(event.value()),
                    onkeydown: move |event| {
                        // A field's keys are its own, never the window's shortcuts.
                        event.stop_propagation();
                        if event.key().to_string() == "Enter" && !trying {
                            send();
                        }
                    },
                }
                button { r#type: "button", class: "ew-do main", "data-pair-go": "", disabled: trying, onclick: move |_| send(), if trying { "Pairing…" } else { "Pair" } }
            }
            match &pairing {
                Some(Pairing::Failed(why)) => rsx! { p { class: "ew-problem", role: "alert", "{why}" } },
                _ => rsx! {},
            }
        }
    }
}

/// What that computer has. One `on_account` came by itself, not by a code.
#[component]
fn Songs(there: There, on_account: bool, on: EventHandler<Do>) -> Element {
    // A song being opened, or a line that's down, takes nothing more.
    let waits = there.opening.is_some() || there.line != Line::Up;
    let key = there.key.clone();
    let mut forgets = use_signal(|| false);
    let listed = there.projects.iter().any(|project| Some(project.id) == there.open_id);
    rsx! {
        div { class: "ew-songs", "data-computer-songs": "",
            if let Some(name) = there.open.as_ref().filter(|_| !listed) {
                div { class: "ew-song",
                    span { class: "ew-name", "{name}" }
                    button { class: "ew-do main", "data-join": "", disabled: waits, onclick: move |_| on.call(Do::Join), "Join" }
                }
            }
            for project in there.projects.iter().cloned() {
                div { key: "{project.id}", class: "ew-song", "data-there-song": "{project.name}",
                    span { class: "ew-mid",
                        span { class: "ew-name", "{project.name}" }
                        if there.open_id == Some(project.id) { span { class: "ew-says", "Open there now" } }
                    }
                    button { class: "ew-do", "data-open-copy": "", disabled: waits, onclick: move |_| on.call(Do::Open { project: project.id, copy: true }), "Copy" }
                    button { class: "ew-do main", "data-open": "", disabled: waits,
                        onclick: {
                            let open_now = there.open_id == Some(project.id);
                            move |_| on.call(if open_now { Do::Join } else { Do::Open { project: project.id, copy: false } })
                        },
                        if there.open_id == Some(project.id) { "Join" } else { "Open" }
                    }
                }
            }
            if forgets() {
                div { class: "ew-song",
                    span { class: "ew-says",
                        if on_account { "It's taken off your account, and has to sign in again to come back." } else { "It will need a new code to come back." }
                    }
                    button { class: "ew-do", onclick: move |_| forgets.set(false), "Keep" }
                    button { class: "ew-do", "data-forget": "", onclick: move |_| on.call(Do::Forget { key: key.clone() }), "Remove" }
                }
            } else {
                button { class: "ew-quiet", onclick: move |_| forgets.set(true), "Remove this computer" }
            }
        }
    }
}

/// The song's own line, on its pages: where it's played, how far behind it's
/// heard, and how long the sound may wait.
#[component]
pub fn SongLine(there: There, on: EventHandler<Do>) -> Element {
    let says = line(&there);
    rsx! {
        style { {STYLE} }
        div { class: "ew-line", "data-song-line": "",
            span { class: "ew-mid",
                span { class: "ew-name", "{there.name}" }
                span { class: "ew-says", "data-line": "", "{says}" }
            }
            if let Some((project, _)) = there.to_open_again().cloned() {
                button { class: "ew-do main", "data-again": "", disabled: there.opening.is_some(),
                    onclick: move |_| on.call(Do::Open { project, copy: false }), "Open again"
                }
            } else {
                div { class: "ew-choice", role: "group", aria_label: "How long the sound may wait",
                    for (closely , words , why) in [
                        (false, "Mix", "As little behind as the line allows"),
                        (true, "Listen", "A second and a half behind, so nothing the line does is heard"),
                    ] {
                        button { class: if there.closely == closely { "on" }, "data-listen": "{words}", title: "{why}", aria_pressed: there.closely == closely,
                            onclick: move |_| on.call(Do::Listen { closely }), "{words}"
                        }
                    }
                }
            }
            button { class: "ew-do", "data-leave": "", onclick: move |_| on.call(Do::Back), "Leave" }
        }
    }
}
