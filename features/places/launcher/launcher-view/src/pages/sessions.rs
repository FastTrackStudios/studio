//! Sessions: every session in the library, found by a search, narrowed to
//! live or studio work or to one set, sorted by when it was saved, its
//! title or its artist. Studio records (an album, an EP) are a shelf above,
//! each with its tracks' stages. A desktop's list is a table (title,
//! artist, sets, key, length, saved); a phone's is two lines a session.

use dioxus::prelude::*;
use launcher_model::{Press, RecordCard, SessionCard, length_words, stage_hue, when_words};
use setlist::Date;

use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::{Cover, Page, Picture};

/// Which sessions show: every one, those a set plays, or studio work.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    All,
    Live,
    Studio,
}

/// The list's order.
#[derive(Clone, Copy, PartialEq)]
enum Order {
    Recent,
    Title,
    Artist,
}

/// The Sessions place. `today` dates the saves; `phone` lays it out for a phone.
#[component]
pub fn SessionsView(
    records: Vec<RecordCard>,
    sessions: Vec<SessionCard>,
    /// Which of `sessions` are listed here (an organization's view lists
    /// those its sets play); empty: all.
    #[props(default)]
    here: Vec<bool>,
    folder: String,
    today: Option<Date>,
    phone: bool,
    on_press: EventHandler<Press>,
) -> Element {
    let mut kind = use_signal(|| Kind::All);
    let mut order = use_signal(|| Order::Recent);
    let mut set = use_signal(|| None::<String>);
    let mut search = use_signal(String::new);

    let tagged = |card: &SessionCard, tag: &str| card.tags.iter().any(|t| t == tag);
    let listed: Vec<(usize, &SessionCard)> = sessions
        .iter()
        .enumerate()
        .filter(|(n, _)| here.get(*n).copied().unwrap_or(true))
        .collect();
    let counts = (
        listed.len(),
        listed.iter().filter(|(_, c)| tagged(c, "live")).count(),
        listed.iter().filter(|(_, c)| tagged(c, "studio")).count(),
    );
    // The sets, by how many of the sessions each plays.
    let mut sets: Vec<(String, usize)> = Vec::new();
    for (_, card) in &listed {
        for name in &card.sets {
            match sets.iter_mut().find(|(n, _)| n == name) {
                Some((_, count)) => *count += 1,
                None => sets.push((name.clone(), 1)),
            }
        }
    }
    sets.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let words = search().trim().to_lowercase();
    let mut shown: Vec<(usize, &SessionCard)> = listed
        .iter()
        .copied()
        .filter(|(_, c)| match kind() {
            Kind::All => true,
            Kind::Live => tagged(c, "live"),
            Kind::Studio => tagged(c, "studio"),
        })
        .filter(|(_, c)| set.read().as_ref().is_none_or(|name| c.sets.contains(name)))
        .filter(|(_, c)| {
            words.is_empty()
                || c.title.to_lowercase().contains(&words)
                || c.artist.as_deref().is_some_and(|a| a.to_lowercase().contains(&words))
                || c.sets.iter().any(|s| s.to_lowercase().contains(&words))
                || c.tags.iter().any(|t| t.contains(&words))
        })
        .collect();
    let by_title = |c: &SessionCard| c.title.to_lowercase();
    match order() {
        Order::Recent => shown.sort_by(|a, b| b.1.saved.cmp(&a.1.saved).then_with(|| by_title(a.1).cmp(&by_title(b.1)))),
        Order::Title => shown.sort_by_key(|(_, c)| by_title(c)),
        Order::Artist => shown.sort_by_key(|(_, c)| (c.artist.as_deref().unwrap_or("\u{10FFFF}").to_lowercase(), by_title(c))),
    }
    let narrowed = kind() != Kind::All || set.read().is_some() || !words.is_empty();
    let show_records = !records.is_empty() && kind() != Kind::Live && set.read().is_none() && words.is_empty();
    let layout = if phone { "ss ss-phone" } else { "ss" };

    rsx! {
        Page {
            crate::chrome::PlaceBar { phone, on_press }
            div { class: "body",
                div { class: "{layout}",
                    div { class: "ss-tools",
                        label { class: "ss-search", onclick: move |event| event.stop_propagation(),
                            Icon { name: I::Search, size: 17, w: 2.0 }
                            input {
                                placeholder: "Search titles, artists, sets",
                                value: "{search}",
                                oninput: move |e: FormEvent| search.set(e.value()),
                            }
                        }
                        div { class: "ss-seg", role: "group", aria_label: "Order",
                            for (label , this) in [("Recent", Order::Recent), ("Title", Order::Title), ("Artist", Order::Artist)] {
                                button {
                                    class: "ss-segb",
                                    "aria-pressed": "{order() == this}",
                                    onclick: move |_| order.set(this),
                                    "{label}"
                                }
                            }
                        }
                    }
                    div { class: "ss-filters",
                        div { class: "ss-seg", role: "group", aria_label: "Kind",
                            for (label , this , n) in [("All", Kind::All, counts.0), ("Live", Kind::Live, counts.1), ("Studio", Kind::Studio, counts.2)] {
                                button {
                                    class: "ss-segb",
                                    "aria-pressed": "{kind() == this}",
                                    "data-sessions-kind": "{label}",
                                    onclick: move |_| kind.set(this),
                                    "{label}"
                                    span { class: "ss-n", "{n}" }
                                }
                            }
                        }
                        if !sets.is_empty() {
                            div { class: "ss-sets",
                                for (name , n) in sets {
                                    {
                                        let on = set.read().as_deref() == Some(name.as_str());
                                        let hue = look::str_hue(&name);
                                        let pick = name.clone();
                                        rsx! {
                                            button {
                                                class: "ss-set",
                                                "aria-pressed": "{on}",
                                                "data-sessions-set": "{name}",
                                                onclick: move |_| {
                                                    let now = set.peek().clone();
                                                    set.set(if now.as_deref() == Some(pick.as_str()) { None } else { Some(pick.clone()) });
                                                },
                                                span { class: "ss-dot", style: "--h:{hue}" }
                                                span { class: "ss-setname", "{name}" }
                                                span { class: "ss-n", "{n}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if show_records {
                        div { class: "ss-head", span { "Records" } span { class: "ss-n", "{records.len()}" } }
                        div { class: "ss-shelf",
                            for record in records {
                                RecordTile { record, on_press }
                            }
                        }
                    }
                    div { class: "ss-head",
                        span { if narrowed { "Found" } else { "All sessions" } }
                        span { class: "ss-n",
                            if narrowed { "{shown.len()} of {sessions.len()}" } else { "{sessions.len()}" }
                        }
                        if narrowed {
                            button {
                                class: "ss-clear",
                                onclick: move |_| {
                                    kind.set(Kind::All);
                                    set.set(None);
                                    search.set(String::new());
                                },
                                "Clear"
                            }
                        }
                    }
                    if sessions.is_empty() {
                        p { class: "ss-empty", "Sessions in {folder} show here." }
                    } else if shown.is_empty() {
                        p { class: "ss-empty", "No session matches." }
                    } else {
                        div { class: "ss-list",
                            if !phone {
                                div { class: "ss-row ss-cols",
                                    span {}
                                    span { "Title" }
                                    span { "Artist" }
                                    span { "Sets" }
                                    span { "Key" }
                                    span { class: "ss-r", "Length" }
                                    span { class: "ss-r", "Saved" }
                                }
                            }
                            for (at , card) in shown {
                                SessionRow { key: "{card.path}", at, card: card.clone(), today, phone, on_press }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A record on the shelf: its cover, its name, its tracks and their stages.
#[component]
fn RecordTile(record: RecordCard, on_press: EventHandler<Press>) -> Element {
    let at = record.at;
    let hue = look::str_hue(&record.name);
    let staged: usize = record.stages.iter().map(|(_, n)| n).sum();
    rsx! {
        button { class: "ss-rec", "data-home-record": "{record.name}", onclick: move |_| on_press.call(Press::Setlist(at)),
            span { class: "ss-cover",
                if let Some(src) = record.art.clone() {
                    Picture { src }
                } else {
                    Cover { title: record.name.clone(), size: 0, hue }
                }
            }
            span { class: "ss-t1", "{record.name}" }
            span { class: "ss-t2", "{record.tracks} tracks" }
            span { class: "ss-stages",
                for (stage , n) in record.stages.iter() {
                    i { style: "flex:{n} 1 0;--h:{stage_hue(*stage)}", title: "{n} {stage.label()}" }
                }
                if staged < record.tracks {
                    i { class: "none", style: "flex:{record.tracks - staged} 1 0" }
                }
            }
        }
    }
}

/// A session: its art and title, who it's by, the sets that play it, its
/// key, length and last save; on a phone, the title over the rest.
#[component]
fn SessionRow(at: usize, card: SessionCard, today: Option<Date>, phone: bool, on_press: EventHandler<Press>) -> Element {
    let hue = look::str_hue(card.artist.as_deref().unwrap_or(&card.title));
    let length = card.length.map(length_words).unwrap_or_default();
    let saved = match (card.saved > 0, today) {
        (true, Some(today)) => when_words(launcher_model::date_of(card.saved.div_euclid(86_400_000)), today),
        _ => String::new(),
    };
    let artist = card.artist.clone().unwrap_or_default();
    let sets = card.sets.join(", ");
    let under = [artist.as_str(), length.as_str(), sets.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    rsx! {
        button { class: "ss-row", "data-home-session": "{card.title}", onclick: move |_| on_press.call(Press::Session(at)),
            span { class: "ss-art",
                if let Some(src) = card.art.clone() {
                    Picture { src }
                } else {
                    Cover { title: card.title.clone(), size: 44, hue }
                }
            }
            if phone {
                span { class: "ss-mid",
                    span { class: "ss-t1", "{card.title}" }
                    span { class: "ss-t2", "{under}" }
                }
                span { class: "ss-end",
                    if let Some(stage) = card.stage {
                        span { class: "stgtag", style: "--h:{stage_hue(stage)}", "{stage.label()}" }
                    }
                    if card.key.is_some() {
                        super::set::KeyChip { cur: card.key.clone() }
                    }
                }
            } else {
                span { class: "ss-mid",
                    span { class: "ss-t1", "{card.title}" }
                    if let Some(stage) = card.stage {
                        span { class: "stgtag", style: "--h:{stage_hue(stage)}", "{stage.label()}" }
                    }
                }
                span { class: "ss-t2", "{artist}" }
                span { class: "ss-t2", "{sets}" }
                span {
                    if card.key.is_some() {
                        super::set::KeyChip { cur: card.key.clone() }
                    }
                }
                span { class: "ss-t2 ss-r", "{length}" }
                span { class: "ss-t2 ss-r", "{saved}" }
            }
        }
    }
}
