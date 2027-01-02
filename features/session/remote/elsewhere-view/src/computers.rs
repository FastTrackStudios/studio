//! The person's other computers, wherever songs are listed: each one's
//! projects under it, and the code that pairs a new one.

use dioxus::prelude::*;
use home_machine::machines::Machine;

use crate::there::{There, line};

/// What a person asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Sign in with the person's account, or go on with it once its address
    /// is confirmed.
    SignIn,
    /// Open the page the address is confirmed on.
    Confirm,
    /// Off the account, or no sign-in after all.
    SignOut,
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
    /// Make a new one there, and open it: with no name when it's empty, and
    /// at a new song's tempo when none is said.
    New {
        name: String,
        bpm: Option<f64>,
    },
    /// Go to the song it has open.
    Join,
    /// Leave its song.
    Back,
    /// A buffer as short as the line allows, or a second and a half.
    Listen {
        closely: bool,
    },
    /// Nothing disturbs the sound there from now on, or no more.
    Undisturbed {
        on: bool,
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

/// The person's account here.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Account {
    /// Whose this device is signed in as; none: nobody's.
    pub signed_in: Option<String>,
    /// The page to sign in on is open.
    pub signing_in: bool,
    /// The account takes no devices until its mail address is confirmed.
    pub unconfirmed: bool,
    /// How it goes; empty when there's nothing to say.
    pub says: String,
}

/// `words`, a reason as it's told between programs, as a sentence.
#[must_use]
pub fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().map(|letter| letter.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

/// What this device knows of the others.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Known {
    /// None where nobody can sign in.
    pub account: Option<Account>,
    /// Who a comment on a song is by, here; none where only the host knows.
    pub me: Option<comment::Writer>,
    pub computers: Vec<Machine>,
    pub pairing: Option<Pairing>,
    pub problem: Option<String>,
    pub there: Option<There>,
}

impl Known {
    /// Whether nobody has signed in or paired a computer here yet.
    #[must_use]
    pub fn is_new_here(&self) -> bool {
        !self.computers.iter().any(|machine| machine.offers) && self.account.as_ref().is_none_or(|account| account.signed_in.is_none())
    }
}

pub(crate) const STYLE: &str = include_str!("../assets/computers.css");

/// Them all, and the way to pair another. `apart`: on a Home Screen that
/// keeps what the browser knows from it.
#[component]
pub fn Computers(known: ReadSignal<Known>, #[props(default)] apart: bool, on: EventHandler<Do>) -> Element {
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
            if apart && now.is_new_here() {
                p { class: "ew-says ew-apart", "data-apart": "", "On the Home Screen, Session is separate from your browser: connect once more here." }
            }
            if let Some(account) = now.account.clone() {
                SignedIn { account, on }
            }
            for machine in paired {
                {
                    let key = machine.key.clone();
                    rsx! {
                        div { key: "{machine.key}", class: "ew-row", "data-computer": "{machine.name}",
                            Screen {}
                            span { class: "ew-mid", "{machine.name}" }
                            if now.there.as_ref().is_some_and(|there| there.key == key && there.inside) {
                                button { onclick: move |_| on.call(Do::Back), "Leave" }
                            }
                            if machine.by_account.is_none() {
                                button { onclick: move |_| on.call(Do::Forget { key: key.clone() }), "Forget" }
                            }
                        }
                    }
                }
            }
            button { class: "ew-row", "data-pair": "", aria_expanded: pairs(), onclick: move |_| pairs.toggle(),
                span { class: "ew-tile", "+" }
                span { class: "ew-mid", span { class: "ew-name", "Add a computer" } }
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

/// Signed in with the account, or the way to; and what's in the way.
#[component]
fn SignedIn(account: Account, on: EventHandler<Do>) -> Element {
    let says = (!account.says.is_empty()).then(|| account.says.clone());
    if account.unconfirmed {
        return rsx! {
            div { class: "ew-account", "data-unconfirmed": "",
                p { class: "ew-warn", role: "alert", {says} }
                p { class: "ew-says", "Open your account page, press Send a code and type in the code from the mail. Then come back and connect." }
                div { class: "ew-buttons",
                    button { class: "ew-do main", "data-confirm": "", onclick: move |_| on.call(Do::Confirm), "Confirm my address" }
                    button { class: "ew-do", "data-confirmed": "", onclick: move |_| on.call(Do::SignIn), "Done: connect" }
                    button { class: "ew-do", onclick: move |_| on.call(Do::SignOut), "Cancel" }
                }
            }
        };
    }
    if let Some(whose) = account.signed_in {
        return rsx! {
            div { class: "ew-row ew-computer", "data-signed-in": "",
                Person {}
                span { class: "ew-mid",
                    span { class: "ew-name", "{whose}" }
                    span { class: "ew-says", {says.unwrap_or_else(|| "Your computers are here by themselves".into())} }
                }
                button { class: "ew-do", "data-sign-out": "", onclick: move |_| on.call(Do::SignOut), "Sign out" }
            }
        };
    }
    rsx! {
        button { class: "ew-row ew-computer", "data-sign-in": "", disabled: account.signing_in, onclick: move |_| on.call(Do::SignIn),
            Person {}
            span { class: "ew-mid",
                span { class: "ew-name", if account.signing_in { "Signing in…" } else { "Connect your computers" } }
                span { class: "ew-says ew-wraps", role: "status",
                    {says.unwrap_or_else(|| "Sign in with your FastTrackStudio account, and they're here by themselves. Whoever uses this device can then open and change their songs.".into())}
                }
            }
        }
    }
}

#[component]
fn Person() -> Element {
    rsx! {
        span { class: "ew-tile",
            svg { width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round",
                circle { cx: "12", cy: "8", r: "4" }
                path { d: "M4 20c1.5-4 4.5-6 8-6s6.5 2 8 6" }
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

/// The tempo in `typed`: none when nothing is, or nothing a song can have.
#[must_use]
pub fn tempo(typed: &str) -> Option<f64> {
    let bpm: f64 = typed.trim().replace(',', ".").parse().ok()?;
    (20.0..=400.0).contains(&bpm).then_some(bpm)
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
                span { class: if there.asks_for_a_tap() { "ew-says asks" } else { "ew-says" }, "data-line": "", "{says}" }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_songs_tempo_is_one_a_song_can_have() {
        assert_eq!(tempo(" 92,5 "), Some(92.5));
        assert_eq!(tempo("120"), Some(120.0));
        for typed in ["", "fast", "0", "-90", "1000", "NaN", "inf"] {
            assert_eq!(tempo(typed), None, "{typed}");
        }
    }
}
