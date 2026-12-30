//! The places that aren't Sessions: Home (the prototype's: the set next
//! up, the others coming, then a shelf of covers to open), Ignition's
//! Shows and Signal's Rig. No titles, dates or headings: the sidebar or the foot says
//! where this is, and the covers say what they are.

use dioxus::prelude::*;
use launcher_model::{Launcher, Press, SetlistCard, days_of, when_words};

use crate::chrome::{NewProject, OpenRealtime, PlaceBar};
use crate::editing::{AskSignIn, use_sign_in};
use crate::icons::{I, Icon};
use crate::look;
use crate::pages::shows::Art;
use crate::pieces::{Cal, Cover, MON, Page, Picture};
use crate::songs_words;

/// How many sets after the next one Home lists.
const COMING: usize = 3;

/// What else an app lists on Home, over the shelf: its host's own.
#[derive(Clone, Copy)]
pub struct AlsoOnHome(pub Callback<(), Element>);

/// Home.
#[component]
pub fn HomeView(home: Launcher, phone: bool, lights: bool, on_press: EventHandler<Press>) -> Element {
    let next = home.next_up();
    // The dated sets still to come, after the next, soonest first.
    let mut coming: Vec<(usize, &SetlistCard, setlist::Date)> = home
        .today
        .map(|today| {
            home.setlists
                .iter()
                .enumerate()
                .filter(|(n, card)| !card.studio && home.setlist_here(card) && next.as_ref().is_none_or(|next| next.at != *n))
                .filter_map(|(n, card)| card.date.map(|date| (n, card, date)))
                .filter(|(_, _, date)| days_of(*date) >= days_of(today))
                .collect()
        })
        .unwrap_or_default();
    coming.sort_by_key(|(_, _, date)| days_of(*date));
    coming.truncate(COMING);
    let listed = |n: usize| next.as_ref().is_some_and(|next| next.at == n) || coming.iter().any(|(at, _, _)| *at == n);
    let shelf_sets: Vec<(usize, &SetlistCard)> = home.loose().filter(|(n, _)| !listed(*n)).collect();
    let signed_out = use_sign_in();
    let also = try_use_context::<AlsoOnHome>();
    let library = try_use_context::<crate::PhoneHome>();
    let unified = library.is_none() && try_use_context::<crate::OtherSessions>().is_some();
    let nothing = !unified
        && next.is_none()
        && home.recent.is_empty()
        && home.setlists.is_empty()
        && home.shows.is_empty()
        && home.records.is_empty();
    let tools = Some(rsx! {
        // Realtime is the lights': only an app with them offers it.
        if lights {
            OpenRealtime { on_press }
        }
        if !phone && !unified {
            NewProject { on_press }
        }
    });
    rsx! {
        Page {
            if library.is_none() { PlaceBar { phone, on_press, tools } }
            super::sessions::PlaceBody { scroll: library.map(|state|state.home_scroll),
                div { class: "ln-home",
                    if let Some(next) = next {
                        button {
                            class: "nextup hn",
                            "data-home-next": "{next.name}",
                            style: "--h:{look::str_hue(&next.name)}",
                            onclick: move |_| on_press.call(Press::Setlist(next.at)),
                            span { class: "nutop",
                                span { class: "nuart", Art { name: next.name.clone(), art: home.setlist_art(&home.setlists[next.at]) } }
                                span { class: "mid",
                                    span { class: "nuk", "{next.when}" }
                                    span { class: "nut", "{next.name}" }
                                    span { class: "nus",
                                        if !next.detail.is_empty() {
                                            "{next.detail} · "
                                        }
                                        "{songs_words(next.songs)}"
                                    }
                                }
                            }
                        }
                    }
                    if !coming.is_empty() {
                        div { class: "agenda", "data-home-list": "coming",
                            for (n , card , date) in coming.iter().copied() {
                                button {
                                    key: "{card.id.0}",
                                    class: "ag",
                                    "data-home-setlist": "{card.name}",
                                    onclick: move |_| on_press.call(Press::Setlist(n)),
                                    Cal { top: MON[usize::from(date.month.saturating_sub(1)) % 12].to_string(), big: date.day.to_string() }
                                    span { class: "mid",
                                        span { class: "t1", "{card.name}" }
                                        span { class: "s1",
                                            if let Some(today) = home.today {
                                                "{when_words(date, today)} · "
                                            }
                                            "{songs_words(card.songs)}"
                                        }
                                    }
                                    span { class: "chev", Icon { name: I::ChevRight, size: 16 } }
                                }
                            }
                        }
                    }
                    if unified {
                        super::sessions::SessionsView {
                            embedded: true,
                            records: vec![],
                            sessions: home.sessions.clone(),
                            here: home.sessions.iter().map(|card| home.session_here(card)).collect::<Vec<_>>(),
                            folder: home.songs_folder.clone(),
                            today: home.today,
                            phone,
                            on_press,
                        }
                    }
                    if let Some(AlsoOnHome(also)) = also {
                        {also.call(())}
                    }
                    if nothing {
                        if let Some(sign_in) = signed_out {
                            AskSignIn { sign_in }
                        } else {
                            div { class: "ln-empty", "data-home-empty": "",
                                p { "Nothing here yet." }
                                NewProject { on_press }
                            }
                        }
                    }
                    div { class: "ln-shelf", "data-home-list": "shelf",
                        for (n , recent) in home.recent.iter().enumerate().take(8) {
                            button {
                                key: "r{recent.path}",
                                class: "shelfi",
                                "data-home-recent": "{recent.title}",
                                title: "{recent.path}",
                                onclick: move |_| on_press.call(Press::Recent(n)),
                                span { class: "sc", Cover { title: recent.title.clone(), hue: look::str_hue(&recent.title) } }
                                span { class: "t1", "{recent.title}" }
                                span { class: "s1", "Project" }
                            }
                        }
                        for (n , show) in home.shows.iter().enumerate().filter(|(_, show)| home.show_here(show)) {
                            button {
                                key: "w{show.id.0}",
                                class: "shelfi",
                                "data-home-show": "{show.name}",
                                onclick: move |_| on_press.call(Press::Show(n)),
                                span { class: "sc",
                                    if let Some(src) = show.art.clone() {
                                        Picture { src }
                                    } else {
                                        Cover { title: show.name.clone(), hue: look::str_hue(&show.name) }
                                    }
                                }
                                span { class: "t1", "{show.name}" }
                                span { class: "s1", "{show.setlists.len()} sets" }
                            }
                        }
                        for (n , card) in shelf_sets {
                            button {
                                key: "s{card.id.0}",
                                class: "shelfi",
                                "data-home-setlist": "{card.name}",
                                onclick: move |_| on_press.call(Press::Setlist(n)),
                                span { class: "sc", Art { name: card.name.clone(), art: card.art.clone() } }
                                span { class: "t1", "{card.name}" }
                                span { class: "s1", "{songs_words(card.songs)}" }
                            }
                        }
                        for record in home.records.iter() {
                            {
                                let at = record.at;
                                rsx! {
                                    button {
                                        key: "a{record.name}",
                                        class: "shelfi",
                                        "data-home-record": "{record.name}",
                                        onclick: move |_| on_press.call(Press::Setlist(at)),
                                        span { class: "sc",
                                            if let Some(src) = record.art.clone() {
                                                Picture { src }
                                            } else {
                                                Cover { title: record.name.clone(), hue: look::str_hue(&record.name) }
                                            }
                                        }
                                        span { class: "t1", "{record.name}" }
                                        span { class: "s1", "{record.tracks} tracks" }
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

/// Ignition's Shows: Realtime for busking, then each setlist, which opens
/// on its Overview, every song with its light show.
#[component]
pub fn LightShowsView(home: Launcher, phone: bool, on_press: EventHandler<Press>) -> Element {
    let sets: Vec<(usize, &SetlistCard)> = home
        .setlists
        .iter()
        .enumerate()
        .filter(|(_, card)| !card.studio && home.setlist_here(card))
        .collect();
    let signed_out = use_sign_in();
    let tools = Some(rsx! {
        OpenRealtime { on_press }
    });
    rsx! {
        Page {
            PlaceBar { phone, on_press, tools }
            div { class: "body",
                if sets.is_empty() {
                    if let Some(sign_in) = signed_out {
                        AskSignIn { sign_in }
                    } else {
                        div { class: "ln-empty",
                            p { "No setlists with light shows yet." }
                        }
                    }
                }
                div { class: "agenda", "data-home-list": "light-shows",
                    for (n , card) in sets {
                        button {
                            key: "{card.id.0}",
                            class: "ag",
                            "data-home-setlist": "{card.name}",
                            onclick: move |_| on_press.call(Press::Setlist(n)),
                            span { class: "sc", Art { name: card.name.clone(), art: card.art.clone() } }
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

/// Signal's Rig: the rigs, then the other presets.
#[component]
pub fn SignalView(home: Launcher, phone: bool, on_press: EventHandler<Press>) -> Element {
    let signal = &home.signal;
    rsx! {
        Page {
            PlaceBar { phone, on_press }
            div { class: "body",
                if signal.rigs.is_empty() && signal.presets.is_empty() {
                    div { class: "ln-empty",
                        p { "No rigs or presets yet." }
                    }
                }
                div { class: "ln-grid ln-tiles", "data-home-list": "signal",
                    for rig in &signal.rigs {
                        div { key: "{rig}", class: "ln-tile", style: "--h:{look::str_hue(rig)}",
                            span { class: "ln-libi", Icon { name: I::Rig, size: 20 } }
                            span { class: "ln-ct", b { "{rig}" } }
                        }
                    }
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
