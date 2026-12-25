//! The detail pages that aren't a setlist's running order: a song's Chart
//! and Lyrics (its head, its sections, the app's page), a session's Album
//! and Review, a setlist's Notes.

use dioxus::prelude::*;
use launcher_model::{LineupRow, Press, RunningOrder, SessionFacts, SongSheet, section_colour, section_short};

use crate::count_words;
use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::{Bar, Hero, Page};

/// A section's hue, by its kind.
pub fn section_hue(name: &str) -> u32 {
    match section_colour(name) {
        0 => 250,
        1 => 200,
        2 => 20,
        3 => 300,
        4 => 150,
        _ => 70,
    }
}

fn back(on_press: EventHandler<Press>) -> EventHandler<()> {
    EventHandler::new(move |()| on_press.call(Press::Back))
}

/// A page that says something: why it's empty, or what isn't here yet.
#[component]
fn Say(icon: I, title: String, text: String, #[props(default)] more: String) -> Element {
    rsx! {
        div { class: "ln-empty", "data-home-say": "",
            Icon { name: icon, size: 28 }
            b { "{title}" }
            p { "{text}" }
            if !more.is_empty() {
                p { class: "dim", "{more}" }
            }
        }
    }
}

/// A song's Chart or Lyrics.
#[component]
pub fn SongView(
    song: Option<SongSheet>,
    page: Element,
    on_press: EventHandler<Press>,
    /// The song's progress bar, the app's own (the arrangement's): drawn
    /// in place of the sections strip when given.
    #[props(default)]
    progress: Option<Element>,
    /// The page is as tall as the room down to the transport: lyrics under
    /// a finger, to read from a stand. (Said by a class: the app's own
    /// renderer has no `:has`.)
    #[props(default)]
    fills: bool,
) -> Element {
    let Some(song) = song else {
        return rsx! {
            Page {
                // Its tab's name: the set's own page is Overview, never "Setlist".
                Bar { back: back(on_press), title: "Chart and Lyrics".to_string() }
                div { class: "body",
                    Say { icon: I::Chart, title: "No songs in this set", text: "A setlist with songs shows each one's chart and lyrics here." }
                }
            }
        };
    };
    let total: usize = song.sections.iter().map(|(_, bars)| (*bars).max(1)).sum();
    rsx! {
        Page {
            Bar { back: back(on_press), title: song.title.clone() }
            div { class: if fills { "body ln-songbody ln-fills" } else { "body ln-songbody" },
                div { class: "ln-page ln-song",
                    if let Some(progress) = progress {
                        div { class: "ln-progress", "data-home-progress": "app", {progress} }
                    } else if total > 0 {
                        div { class: "ln-prog", "data-home-progress": "",
                            for (n , (name , bars)) in song.sections.iter().enumerate() {
                                span {
                                    key: "{n}",
                                    class: if n == 0 { "ln-seg on" } else { "ln-seg" },
                                    style: "flex:{(*bars).max(1)} 1 0px; --h:{section_hue(name)}",
                                    title: "{name} · {bars} bars",
                                    "{section_short(name)}"
                                }
                            }
                        }
                    }
                    div { class: "ln-chart", "data-home-sheet-page": "", {page} }
                }
            }
        }
    }
}

/// A session's Album: what its file says, its sections, its tracks.
#[component]
pub fn AlbumView(facts: Option<SessionFacts>, on_press: EventHandler<Press>) -> Element {
    let Some(facts) = facts else {
        return rsx! {
            Page {
                Bar { back: back(on_press), title: "Sessions".to_string() }
                div { class: "body",
                    Say { icon: I::Disc, title: "This session isn't there", text: "Its folder may have been moved." }
                }
            }
        };
    };
    let hue = look::str_hue(&facts.title);
    let tracks = count_words(facts.tracks.len(), "track", "tracks");
    let hero_facts = rsx! {
        if let Some(key) = &facts.key {
            span { class: "ln-kt", "{key}" }
        }
        if let Some(tempo) = &facts.tempo {
            span { class: "ln-kt", "{tempo}" }
        }
    };
    let sub = rsx! { "{tracks}" if facts.lyrics { " · lyrics" } };
    rsx! {
        Page { tint: hue,
            Bar { back: back(on_press), title: "Sessions".to_string() }
            div { class: "body",
                div { class: "ln-page ln-album",
                    Hero { hue, title: facts.title.clone(), kicker: "Session".to_string(), facts: hero_facts, sub }
                    if let Some(why) = &facts.unread {
                        div { class: "ln-warn",
                            b { "Its session didn't read" }
                            span { "{why}" }
                            span { class: "dim", "{facts.path}" }
                        }
                    }
                    if !facts.sections.is_empty() {
                        section { class: "ln-sec",
                            div { class: "ln-h", "Sections" }
                            div { class: "ln-chips",
                                for (n , name) in facts.sections.iter().enumerate() {
                                    span { key: "{n}", class: "ln-chip", style: "--h:{section_hue(name)}", "{name}" }
                                }
                            }
                        }
                    }
                    section { class: "ln-sec",
                        div { class: "ln-h", "Tracks" }
                        if facts.tracks.is_empty() && facts.unread.is_none() {
                            p { class: "ln-none", "An empty session: no tracks yet." }
                        }
                        div { class: "ln-tracks", "data-home-list": "tracks",
                            for (n , name) in facts.tracks.iter().enumerate() {
                                div { key: "{n}", class: "ln-track",
                                    span { class: "ln-tn", "{n + 1}" }
                                    span { class: "ln-tt", "{name}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A session's Review: nothing to review until versions are shared.
#[component]
pub fn ReviewView(title: String, on_press: EventHandler<Press>) -> Element {
    rsx! {
        Page {
            Bar { back: back(on_press), title: "{title} · Review" }
            div { class: "body",
                Say {
                    icon: I::Message,
                    title: "Nothing to review yet",
                    text: "The versions of this session people share, and their comments, show here.",
                    more: "Sharing versions for review isn't in this build yet.",
                }
            }
        }
    }
}

/// A setlist's notes, where and when.
#[component]
pub fn NotesView(order: Option<RunningOrder>, on_press: EventHandler<Press>) -> Element {
    let (name, venue, notes) = order.map(|order| (order.name, order.venue, order.notes)).unwrap_or_default();
    rsx! {
        Page {
            Bar { back: back(on_press), title: "{name} · Notes" }
            div { class: "body",
                div { class: "ln-page",
                    div { class: "ln-notes",
                        div { class: "ln-where",
                            Icon { name: I::Mappin, size: 18 }
                            span { if venue.is_empty() { "No venue or times set." } else { "{venue}" } }
                        }
                        p { if notes.is_empty() { "No notes for this set." } else { "{notes}" } }
                    }
                }
            }
        }
    }
}

/// A setlist's Teams: who's on, position by position, the set's band
/// and vocals, then its night's crew. "+ add people" is in the bar (the
/// app's to do), as every page's actions are.
#[component]
pub fn TeamsView(order: Option<RunningOrder>, on_press: EventHandler<Press>) -> Element {
    let (name, teams) = order.map(|order| (order.name, order.teams)).unwrap_or_default();
    let groups: Vec<(&'static str, Vec<LineupRow>)> = ["Band", "Crew"]
        .into_iter()
        .map(|group| (group, teams.iter().filter(|row| row.group == group).cloned().collect::<Vec<_>>()))
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    rsx! {
        Page {
            Bar {
                back: back(on_press),
                title: if name.is_empty() { "Teams".to_owned() } else { format!("{name} · Teams") },
                tools: rsx! {
                    button { class: "tool", aria_label: "Add people", title: "Add people", "data-home-press": "add-people",
                        onclick: move |_| on_press.call(Press::AddPeople),
                        Icon { name: I::Plus, size: 20 }
                    }
                },
            }
            div { class: "body", "data-home-teams": "",
                if groups.is_empty() {
                    Say { icon: I::Users, title: "No one on this set yet", text: "Its band and vocals, and its night's crew, show here once its lineup has them. Add people with + in the bar." }
                }
                div { class: "ln-page",
                    for (group , rows) in groups {
                        div { key: "{group}", class: "ln-team",
                            div { class: "ln-teamhead", "{group}" }
                            for (n , row) in rows.into_iter().enumerate() {
                                div { key: "{n}", class: "ln-teamrow", "data-home-team": "{row.position}",
                                    span { class: "ln-teampos", "{row.position}" }
                                    span { class: "ln-teamwho",
                                        if row.people.is_empty() {
                                            span { class: "ln-teamopen", "Open" }
                                        }
                                        for (k , person) in row.people.iter().enumerate() {
                                            span { key: "{k}", class: "ln-person",
                                                span { class: "ln-scopemark", style: "--h:{look::str_hue(person)}", "{person.chars().next().unwrap_or('?')}" }
                                                span { "{person}" }
                                            }
                                        }
                                    }
                                    if row.songs > 0 || !row.monitor.is_empty() {
                                        span { class: "ln-teamnote",
                                            {[(row.songs > 0).then(|| count_words(row.songs, "song", "songs")), Some(row.monitor.clone()).filter(|m| !m.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ")}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
