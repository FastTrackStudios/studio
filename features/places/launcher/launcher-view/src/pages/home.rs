//! The places that aren't Sessions: Home (today, New project, the set
//! next up, the projects to jump back into, the setlists, the library),
//! Setlists and Signal. Every width: the grids fill the page, as many
//! columns as fit.

use dioxus::prelude::*;
use launcher_model::navigation::Place;
use launcher_model::{Launcher, Press};

use crate::chrome::{NewProject, PlaceBar, place_icon};
use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::{Cover, Page};
use crate::{NEW_PROJECT_KEY, count_words, songs_words};

/// Home.
#[component]
pub fn HomeView(home: Launcher, phone: bool, on_press: EventHandler<Press>) -> Element {
    let today = home
        .today
        .map_or_else(|| format!("Songs in {}", home.songs_folder), launcher_model::day_words);
    let next = home.next_up();
    let setlists: Vec<(usize, _)> = home
        .setlists
        .iter()
        .enumerate()
        .filter(|(n, card)| !card.studio && next.as_ref().is_none_or(|next| next.at != *n))
        .take(6)
        .collect();
    let signal = &home.signal;
    let library = [
        (Place::Sessions, count_words(home.sessions.len(), "session", "sessions"), home.songs_folder.clone()),
        (
            Place::Setlists,
            count_words(home.count(Place::Setlists).unwrap_or_default(), "setlist", "setlists"),
            home.setlists_folder.clone(),
        ),
        (
            Place::Signal,
            format!(
                "{} · {}",
                count_words(signal.rigs.len(), "rig", "rigs"),
                count_words(signal.presets.len(), "preset", "presets")
            ),
            signal.folder.clone(),
        ),
    ];
    let tools = if phone { VNode::empty() } else { rsx! { NewProject { on_press } } };
    rsx! {
        Page {
            PlaceBar { title: "Home", phone, on_press, tools }
            div { class: "body",
                div { class: "ln-page",
                    p { class: "ln-date", "{today}" }
                    if let Some(next) = next {
                        button {
                            class: "ln-next",
                            "data-home-next": "{next.name}",
                            style: "--h:{look::str_hue(&next.name)}",
                            onclick: move |_| on_press.call(Press::Setlist(next.at)),
                            span { class: "ln-next-art", Cover { title: next.name.clone(), hue: look::str_hue(&next.name) } }
                            span { class: "ln-next-txt",
                                span { class: "ln-kick", "Next up · {next.when}" }
                                span { class: "ln-next-title", "{next.name}" }
                                span { class: "ln-next-sub",
                                    if !next.detail.is_empty() {
                                        "{next.detail} · "
                                    }
                                    "{songs_words(next.songs)}"
                                }
                            }
                            span { class: "ln-next-go", Icon { name: I::ChevRight, size: 22, w: 2.2 } }
                        }
                    }
                    if home.is_empty() {
                        div { class: "ln-empty", "data-home-empty": "",
                            Icon { name: I::Folder, size: 28 }
                            b { "Nothing here yet" }
                            p { "New project ({NEW_PROJECT_KEY}) makes an empty song in {home.songs_folder} and opens it." }
                            p { class: "dim", "Setlists show here once there are some in {home.setlists_folder}." }
                            if phone {
                                NewProject { on_press }
                            }
                        }
                    } else {
                        section { class: "ln-sec",
                            div { class: "ln-h", "Jump back in" }
                            if home.recent.is_empty() {
                                p { class: "ln-none", "Projects you open or make show here." }
                            }
                            div { class: "ln-grid ln-recent", "data-home-list": "recent",
                                for (n , recent) in home.recent.iter().enumerate().take(8) {
                                    button {
                                        key: "{recent.path}",
                                        class: "ln-card",
                                        "data-home-recent": "{recent.title}",
                                        title: "{recent.path}",
                                        onclick: move |_| on_press.call(Press::Recent(n)),
                                        Cover { title: recent.title.clone(), size: 48, hue: look::str_hue(&recent.title) }
                                        span { class: "ln-ct",
                                            b { "{recent.title}" }
                                            span { "{recent.path}" }
                                        }
                                    }
                                }
                            }
                        }
                        if !setlists.is_empty() {
                            section { class: "ln-sec",
                                div { class: "ln-hrow",
                                    div { class: "ln-h", "Setlists" }
                                    button { class: "ln-all", onclick: move |_| on_press.call(Press::Place(Place::Setlists)), "See all" }
                                }
                                div { class: "ln-grid ln-sets", "data-home-list": "setlists",
                                    for (n , card) in setlists {
                                        SetlistTile { key: "{card.id.0}", n, name: card.name.clone(), detail: card.detail.clone(), songs: card.songs, on_press }
                                    }
                                }
                            }
                        }
                    }
                    section { class: "ln-sec",
                        div { class: "ln-h", "In your library" }
                        div { class: "ln-grid ln-lib", "data-home-list": "library",
                            for (place , count , folder) in library {
                                button {
                                    key: "{place.name()}",
                                    class: "ln-libc",
                                    "data-home-library": place.name(),
                                    title: "{folder}",
                                    onclick: move |_| on_press.call(Press::Place(place)),
                                    span { class: "ln-libi", Icon { name: place_icon(place), size: 22 } }
                                    span { class: "ln-ct",
                                        b { "{place.name()}" }
                                        span { "{count}" }
                                    }
                                    Icon { name: I::ChevRight, size: 18 }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A setlist as a tile: its cover, name, when and how many songs.
#[component]
fn SetlistTile(n: usize, name: String, detail: String, songs: usize, on_press: EventHandler<Press>) -> Element {
    let hue = look::str_hue(&name);
    rsx! {
        button {
            class: "ln-set",
            "data-home-setlist": "{name}",
            onclick: move |_| on_press.call(Press::Setlist(n)),
            span { class: "ln-set-art", Cover { title: name.clone(), hue } }
            span { class: "ln-ct",
                b { "{name}" }
                span { "{detail}" }
                span { class: "dim", "{songs_words(songs)}" }
            }
        }
    }
}

/// Setlists: every setlist that isn't studio work.
#[component]
pub fn SetlistsView(home: Launcher, phone: bool, on_press: EventHandler<Press>) -> Element {
    let shown: Vec<(usize, _)> = home.setlists.iter().enumerate().filter(|(_, card)| !card.studio).collect();
    let tools = if phone { VNode::empty() } else { rsx! { NewProject { on_press } } };
    rsx! {
        Page {
            PlaceBar { title: "Setlists", phone, on_press, tools }
            div { class: "body",
                div { class: "ln-page",
                    p { class: "ln-date", "{count_words(shown.len(), \"setlist\", \"setlists\")} in {home.setlists_folder}" }
                    if shown.is_empty() {
                        div { class: "ln-empty",
                            Icon { name: I::Setlist, size: 28 }
                            b { "No setlists yet" }
                            p { "Setlists in {home.setlists_folder} show here." }
                        }
                    }
                    div { class: "ln-grid ln-sets", "data-home-list": "all-setlists",
                        for (n , card) in shown {
                            SetlistTile { key: "{card.id.0}", n, name: card.name.clone(), detail: card.detail.clone(), songs: card.songs, on_press }
                        }
                    }
                }
            }
        }
    }
}

/// Signal: the rigs, then the other presets.
#[component]
pub fn SignalView(home: Launcher, phone: bool, on_press: EventHandler<Press>) -> Element {
    let signal = &home.signal;
    rsx! {
        Page {
            PlaceBar { title: "Signal", phone, on_press }
            div { class: "body",
                div { class: "ln-page", "data-home-list": "signal",
                    if !signal.folder.is_empty() {
                        p { class: "ln-date", "Presets in {signal.folder}" }
                    }
                    section { class: "ln-sec",
                        div { class: "ln-h", "Rigs" }
                        if signal.rigs.is_empty() {
                            p { class: "ln-none", "A chain saved as a preset is a rig, and shows here." }
                        }
                        div { class: "ln-grid ln-tiles",
                            for rig in &signal.rigs {
                                div { key: "{rig}", class: "ln-tile", style: "--h:{look::str_hue(rig)}",
                                    span { class: "ln-libi", Icon { name: I::Rig, size: 20 } }
                                    span { class: "ln-ct",
                                        b { "{rig}" }
                                        span { "A whole chain" }
                                    }
                                }
                            }
                        }
                    }
                    section { class: "ln-sec",
                        div { class: "ln-h", "Presets" }
                        if signal.presets.is_empty() {
                            p { class: "ln-none", "Blocks, modules and layers saved as presets show here." }
                        }
                        div { class: "ln-grid ln-tiles",
                            for (name , level) in &signal.presets {
                                div { key: "{name}", class: "ln-tile", style: "--h:{look::str_hue(name)}",
                                    span { class: "ln-libi", Icon { name: I::Sliders, size: 20 } }
                                    span { class: "ln-ct",
                                        b { "{name}" }
                                        span { "{level}" }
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
