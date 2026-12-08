//! Sessions: the studio work as records (the prototype's Records page,
//! `pageSessions`: a grid of covers, each with its tracks' stages), then
//! every session, filtered by its tags and a search (old Studio's Library:
//! `.search.lib`, `.tagrow`, `.tagchip`). Tags are a session's own and
//! those its sets give it: a show's `live`, studio work's `studio`.

use dioxus::prelude::*;
use launcher_model::{Press, RecordCard, SessionCard, all_tags, artist_and_length, filter_sessions, stage_hue};

use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::{Bar, Cover, Page, Picture};

/// The Sessions place.
#[component]
pub fn SessionsView(records: Vec<RecordCard>, sessions: Vec<SessionCard>, folder: String, on_press: EventHandler<Press>) -> Element {
    let mut chosen = use_signal(Vec::<String>::new);
    let mut search = use_signal(String::new);
    let tags = all_tags(&sessions);
    let picked = chosen();
    let shown = filter_sessions(&sessions, &picked, &search());
    let count = shown.len();
    rsx! {
        Page {
            Bar { title: "Sessions".to_string() }
            div { class: "body",
                if !records.is_empty() {
                    div { class: "dayhead", span { "Studio" } }
                    div { class: "lgrid2",
                        for record in records {
                            RecordTile { record, on_press }
                        }
                    }
                }
                div { class: "dayhead", span { "All sessions" } }
                div { class: "search lib",
                    Icon { name: I::Search, size: 18, w: 2.0 }
                    input {
                        placeholder: "Search sessions, artists, tags",
                        value: "{search}",
                        oninput: move |e: FormEvent| search.set(e.value()),
                    }
                }
                div { class: "tagrow",
                    for (tag, n) in tags {
                        {
                            let on = picked.contains(&tag);
                            let flip = tag.clone();
                            rsx! {
                                button {
                                    class: "tagchip",
                                    "aria-pressed": "{on}",
                                    "data-home-tag": "{tag}",
                                    onclick: move |_| {
                                        let mut now = chosen.write();
                                        if let Some(at) = now.iter().position(|t| *t == flip) {
                                            now.remove(at);
                                        } else {
                                            now.push(flip.clone());
                                        }
                                    },
                                    "{tag} "
                                    small { "{n}" }
                                }
                            }
                        }
                    }
                }
                p { class: "libcount", "{count} of {sessions.len()} sessions" }
                if sessions.is_empty() {
                    p { class: "empty", "Sessions in {folder} show here." }
                }
                div { class: "list",
                    for (at, card) in shown {
                        SessionRow { at, card: card.clone(), on_press }
                    }
                }
            }
        }
    }
}

/// A record: its cover, its name, how many tracks and where they are.
#[component]
fn RecordTile(record: RecordCard, on_press: EventHandler<Press>) -> Element {
    let at = record.at;
    let hue = look::str_hue(&record.name);
    let stages = record
        .stages
        .iter()
        .rev()
        .map(|(stage, n)| format!("{n} {}", stage.label().to_lowercase()))
        .collect::<Vec<_>>()
        .join(" · ");
    rsx! {
        button { class: "lg", "data-home-record": "{record.name}", onclick: move |_| on_press.call(Press::Setlist(at)),
            span { class: "lgc",
                if let Some(src) = record.art.clone() {
                    Picture { src }
                } else {
                    Cover { title: record.name.clone(), size: 0, hue }
                }
            }
            span { class: "lgt",
                span { class: "t1", "{record.name}" }
                span { class: "lgs",
                    span { "{record.tracks} tracks" }
                    if !stages.is_empty() {
                        span { "{stages}" }
                    }
                }
            }
        }
    }
}

/// A session: its art, its title over who it's by and how long, its stage
/// and tags.
#[component]
fn SessionRow(at: usize, card: SessionCard, on_press: EventHandler<Press>) -> Element {
    let line = artist_and_length(card.artist.as_deref(), card.length);
    let hue = look::str_hue(card.artist.as_deref().unwrap_or(&card.title));
    rsx! {
        div { class: "trow roomy show2", "data-home-session": "{card.title}",
            span { class: "sart",
                if let Some(src) = card.art.clone() {
                    Picture { src }
                } else {
                    Cover { title: card.title.clone(), size: 44, hue }
                }
            }
            button { class: "mid", onclick: move |_| on_press.call(Press::Session(at)),
                span { class: "t1", "{card.title}" }
                span { class: "s1",
                    "{line}"
                    if !card.tags.is_empty() {
                        if !line.is_empty() {
                            " · "
                        }
                        "{card.tags.join(\", \")}"
                    }
                }
            }
            span { class: "rcol",
                if let Some(stage) = card.stage {
                    span { class: "stgtag", style: "--h:{stage_hue(stage)}", "{stage.label()}" }
                }
                if let Some(key) = card.key.clone() {
                    super::set::KeyChip { cur: Some(key) }
                }
            }
        }
    }
}
