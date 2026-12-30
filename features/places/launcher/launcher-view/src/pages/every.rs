//! Every setlist, by month, newest first, with a search: old Studio's
//! `Every` (`apps/studio/src/pages/setlists.rs`, 6985ad98f). Those with no
//! day come last, templates after them.

use dioxus::prelude::*;
use launcher_model::{Launcher, Press, SetlistCard};

use crate::editing::use_editing;
use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::{Bar, Cal, MON, Page};
use crate::songs_words;

/// The setlists `query` finds, in groups: each its name, and the places in
/// `home` of its cards.
pub(crate) fn groups(home: &Launcher, found: impl Fn(&SetlistCard) -> bool) -> Vec<(String, Vec<usize>)> {
    let mut cards: Vec<(usize, &SetlistCard)> = home
        .setlists
        .iter()
        .enumerate()
        .filter(|(_, card)| !card.studio && home.setlist_here(card) && found(card))
        .collect();
    let day = |card: &SetlistCard| card.date.map(|date| (date.year, date.month, date.day));
    cards.sort_by(|(_, a), (_, b)| day(b).cmp(&day(a)));
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (n, card) in cards {
        let name = match card.date {
            Some(date) => format!("{} {}", MON[usize::from(date.month.clamp(1, 12)) - 1], date.year),
            None => "No date".to_owned(),
        };
        match groups.last_mut() {
            Some((last, places)) if *last == name => places.push(n),
            _ => groups.push((name, vec![n])),
        }
    }
    groups
}

/// Every setlist.
#[component]
pub fn EveryView(home: Launcher, on_press: EventHandler<Press>, on_back: EventHandler<()>) -> Element {
    let local = use_signal(String::new);
    let library = try_use_context::<crate::PhoneHome>();
    let mut query = library.map_or(local, |state| state.set_query);
    let editing = use_editing();
    let asked = query.read().trim().to_lowercase();
    let groups = groups(&home, |card| {
        // By its songs too, where they're known.
        asked.is_empty()
            || card.name.to_lowercase().contains(&asked)
            || editing.is_some_and(|editing| {
                editing
                    .set(&card.id)
                    .is_some_and(|set| launcher_model::editing::finds(&set, &asked))
            })
    });
    rsx! {
        Page {
            if library.is_none() { Bar { back: on_back, title: "Every setlist".to_string() } }
            div { class: "body",
                div { class: "ln-page", "data-home-list": "every-setlist",
                    if library.is_none() {label { class: "search lib", onclick: move |event| event.stop_propagation(),
                        Icon { name: I::Search, size: 16 }
                        input {
                            r#type: "search",
                            placeholder: "Search {home.setlists.len()} setlists",
                            aria_label: "Search setlists",
                            "data-set-field": "search",
                            value: "{query}",
                            oninput: move |event| query.set(event.value()),
                        }
                    }
                    }
                    if groups.is_empty() && !asked.is_empty() {
                        div { class: "s1", "Nothing called “{query}”." }
                    }
                    for (name , places) in groups {
                        Fragment { key: "{name}",
                            div { class: "dayhead", "{name}" }
                            div { class: "agenda",
                                for n in places {
                                    {
                                        let card = &home.setlists[n];
                                        rsx! {
                                            button { key: "{card.id.0}", class: "ag", "data-home-setlist": "{card.name}", onclick: move |_| on_press.call(Press::Setlist(n)),
                                                if let Some(date) = card.date {
                                                    Cal { top: MON[usize::from(date.month.clamp(1, 12)) - 1].to_string(), big: date.day.to_string() }
                                                } else {
                                                    span { class: "ln-setmark", style: "--h:{look::str_hue(&card.name)}", Icon { name: I::Setlist, size: 18 } }
                                                }
                                                span { class: "mid",
                                                    span { class: "t1", "{card.name}" }
                                                    span { class: "s1", "{songs_words(card.songs)}" }
                                                }
                                                span { class: "chev", Icon { name: I::ChevRight, size: 16 } }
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
}
