//! Home: joining a playing Session first (the band member's whole reason
//! to open Keyflow), then the setlists.

use dioxus::prelude::*;

use crate::model::{Following, JoinCode, Library, Link, Open, followed};

/// Home's page. `on_join`: a code to join; `on_leave`: stop following;
/// `on_set`: a set pressed; `on_chart`: the chart of the song playing.
#[component]
pub fn Home(
    library: ReadSignal<Library>,
    following: ReadSignal<Following>,
    on_join: EventHandler<JoinCode>,
    on_leave: EventHandler<()>,
    on_set: EventHandler<usize>,
    on_chart: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "kf-scroll", "data-keyflow-page": "home",
            h1 { class: "kf-title", "Keyflow" }
            p { class: "kf-lede", "Your charts, in your key, following the band." }
            JoinCard { library, following, on_join, on_leave, on_chart }
            h2 { class: "kf-heading", "Setlists" }
            SetList { library, on_set }
        }
    }
}

/// The join card: the session followed and its song, or the sessions
/// offered with one tap and a field for Session's code.
#[component]
fn JoinCard(
    library: ReadSignal<Library>,
    following: ReadSignal<Following>,
    on_join: EventHandler<JoinCode>,
    on_leave: EventHandler<()>,
    on_chart: EventHandler<()>,
) -> Element {
    let mut typed = use_signal(String::new);
    let mut refused = use_signal(|| None::<String>);
    let now = following();
    let joined = !matches!(now.link, Link::Off | Link::Failed { .. });
    let join_typed = move |_| match JoinCode::parse(&typed()) {
        Ok(code) => {
            refused.set(None);
            on_join.call(code);
        }
        Err(why) => refused.set(Some(why.to_string())),
    };
    let library = library();
    let playing = now.show.as_ref().and_then(|show| {
        followed(&library, show)
            .and_then(|open: Open| open.song(&library))
            .map(|song| (song.title.clone(), show.section.clone()))
    });
    rsx! {
        div { class: "kf-card kf-join", "data-keyflow-join": "{status_word(&now.link)}",
            h2 { class: "kf-heading kf-heading-first", "Join a playing Session" }
            LinkStatus { link: now.link.clone() }
            if joined {
                div { class: "kf-now", style: "margin: 14px 0;",
                    match playing {
                        Some((song, section)) => rsx! {
                            span { class: "kf-now-song", "data-keyflow-now": "{song}", "{song}" }
                            if let Some(section) = section { span { class: "kf-section", "{section}" } }
                        },
                        None => rsx! { span { class: "kf-row-meta", "Waiting for Session to play a song from your setlists." } },
                    }
                }
                div { class: "kf-line",
                    button { class: "kf-button", "data-keyflow-open-chart": "", onclick: move |_| on_chart.call(()), "Open the chart" }
                    button { class: "kf-quiet", "data-keyflow-leave": "", onclick: move |_| on_leave.call(()), "Leave" }
                }
            } else {
                div { style: "margin-top: 14px;",
                    for offer in now.offered.iter().cloned() {
                        button {
                            key: "{offer.code.address}",
                            class: "kf-offer",
                            "data-keyflow-offer": "{offer.code.address}",
                            onclick: move |_| on_join.call(offer.code.clone()),
                            div { class: "kf-row-main",
                                span { class: "kf-row-title", "{offer.label}" }
                                span { class: "kf-row-meta", "{offer.code.address}" }
                            }
                            span { class: "kf-section", "Join" }
                        }
                    }
                    div { class: "kf-line",
                        input {
                            class: "kf-field",
                            "data-keyflow-code": "",
                            placeholder: "Session's join code",
                            value: "{typed}",
                            oninput: move |event| typed.set(event.value()),
                        }
                        button { class: "kf-button", "data-keyflow-join-code": "", onclick: join_typed, "Join" }
                    }
                    if let Some(why) = refused() { p { class: "kf-error", "{why}" } }
                }
            }
        }
    }
}

/// The link's state in a word, for tests and agents.
fn status_word(link: &Link) -> &'static str {
    match link {
        Link::Off => "off",
        Link::Joining { .. } => "joining",
        Link::Up { .. } => "up",
        Link::Lost { .. } => "lost",
        Link::Failed { .. } => "failed",
    }
}

/// The link as a dot and a line.
#[component]
pub fn LinkStatus(link: Link) -> Element {
    let (dot, words) = match &link {
        Link::Off => (
            "kf-dot",
            "Not following a Session. Ask for its join code, or pick one below.".to_owned(),
        ),
        Link::Joining { to } => ("kf-dot", format!("Joining {to}…")),
        Link::Up { to } => ("kf-dot kf-dot-up", format!("Following {to}")),
        Link::Lost { to } => ("kf-dot kf-dot-lost", format!("Lost {to}: carrying on from its last word")),
        Link::Failed { to, why } => ("kf-dot kf-dot-failed", format!("Couldn't join {to}: {why}")),
    };
    rsx! {
        div { class: "kf-status",
            span { class: dot }
            span { "{words}" }
        }
    }
}

/// Every setlist, a row each.
#[component]
pub fn SetList(library: ReadSignal<Library>, on_set: EventHandler<usize>) -> Element {
    let library = library();
    if library.sets.is_empty() {
        return rsx! { div { class: "kf-card kf-row-meta", "No setlists yet. Sets planned on fasttrackstudio.app appear here." } };
    }
    rsx! {
        div { class: "kf-list",
            for (at, set) in library.sets.iter().enumerate() {
                button { key: "{set.id}", class: "kf-row", "data-keyflow-set": "{set.name}", "data-keyflow-set-at": "{at}", onclick: move |_| on_set.call(at),
                    div { class: "kf-row-main",
                        span { class: "kf-row-title", "{set.name}" }
                        span { class: "kf-row-meta",
                            {set.when.clone().map(|when| format!("{when} · ")).unwrap_or_default()}
                            {songs(set.songs.len())}
                        }
                    }
                    span { class: "kf-row-meta", "›" }
                }
            }
        }
    }
}

/// "1 song", "5 songs".
fn songs(count: usize) -> String {
    if count == 1 {
        "1 song".to_owned()
    } else {
        format!("{count} songs")
    }
}
