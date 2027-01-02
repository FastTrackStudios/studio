//! Setlists, grouped by series (the prototype's Setlists tab): the
//! recurring series as round badges, each ringed by how planned its next
//! date is; then the series of set dates, the lone events (a night of
//! several sets) and the setlists in none, as cards. A series' page: a
//! recurring one's dates, coming up and before; else each date's order,
//! slot by slot.
//!
//! An event is one time and place; a series groups events. The model
//! names both `Event` (a series is an event its dates are `of`), the
//! files `.event`; the UI says Series.

use dioxus::prelude::*;
use launcher_model::{Launcher, Press, SetlistCard, ShowCard, ShowNight, SlotCard, current_night, date_of, days_of, weekday, when_words};
use setlist::{Date, EventId};

use crate::chrome::PlaceBar;
use crate::editing::{AskSignIn, Sheet, use_editing, use_sheets, use_sign_in};
use crate::icons::{I, Icon};
use crate::look;
use crate::pages::every::EveryView;
use crate::pieces::{Bar, Cal, Cover, Hair, Joined, MON, Page, Picture, Tool};
use crate::songs_words;

/// How far ahead a recurring show's meetings are listed, days.
const AHEAD: i64 = 21;

/// The weekday of `date`, 0 Sunday.
fn weekday_of(date: Date) -> u8 {
    u8::try_from((days_of(date) + 4).rem_euclid(7)).unwrap_or_default()
}

fn short_day(date: Date) -> String {
    weekday(date).chars().take(3).collect()
}

fn month(date: Date) -> String {
    MON[usize::from(date.month.saturating_sub(1)) % 12].to_string()
}

/// A recurring show's next meeting from `today`: its setlist's place, if
/// it has one, and its date.
fn next_meeting(home: &Launcher, show: &ShowCard, today: Date) -> Option<(Option<usize>, Date)> {
    // In my view, of a series I'm only scheduled in: the next I'm in.
    let mine_only = home.scope.is_none() && home.me.is_some() && show.org.is_some();
    if mine_only {
        return show
            .setlists
            .iter()
            .filter(|&&n| home.setlists[n].with_me)
            .filter_map(|&n| home.setlists[n].date.map(|date| (Some(n), date)))
            .filter(|(_, date)| days_of(*date) >= days_of(today))
            .min_by_key(|(_, date)| days_of(*date));
    }
    let planned = show
        .setlists
        .iter()
        .filter_map(|&n| home.setlists[n].date.map(|date| (Some(n), date)))
        .filter(|(_, date)| days_of(*date) >= days_of(today));
    let days = show.recurs.clone().unwrap_or_default();
    let unplanned = (0..AHEAD)
        .map(|d| date_of(days_of(today) + d))
        .filter(|date| days.contains(&weekday_of(*date)))
        .map(|date| (None, date));
    planned.chain(unplanned).min_by_key(|(n, date)| (days_of(*date), n.is_none()))
}

/// A ring round a badge: how much of a meeting's set is planned.
#[component]
fn Ring(have: usize, want: u32, size: u32) -> Element {
    let want = want.max(1) as f64;
    let filled = (have as f64 / want).min(1.0);
    let r = f64::from(size) / 2.0 - 2.0;
    let round = 2.0 * std::f64::consts::PI * r;
    let colour = if filled >= 1.0 {
        "#22c55e"
    } else if filled > 0.0 {
        "#f0c24b"
    } else {
        "#34343b"
    };
    let half = f64::from(size) / 2.0;
    rsx! {
        svg {
            class: "ringsvg",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 {size} {size}",
            xmlns: "http://www.w3.org/2000/svg",
            circle { cx: "{half}", cy: "{half}", r: "{r}", fill: "none", stroke: "#24242a", stroke_width: "3" }
            circle {
                cx: "{half}",
                cy: "{half}",
                r: "{r}",
                fill: "none",
                stroke: "{colour}",
                stroke_width: "3",
                stroke_linecap: "round",
                stroke_dasharray: "{round * filled} {round}",
                transform: "rotate(-90 {half} {half})",
            }
        }
    }
}

/// How planned a meeting is: a tick, a ring and "3/5", or Not planned.
#[component]
fn Planned(have: usize, want: u32) -> Element {
    if want > 0 && have >= want as usize {
        rsx! { span { class: "st ok", title: "Ready", Icon { name: I::Check, size: 13, w: 2.6 } } }
    } else if have == 0 {
        rsx! { span { class: "st none", "Not planned" } }
    } else if want == 0 {
        rsx! { span { class: "st none", "{songs_words(have)}" } }
    } else {
        rsx! {
            span { class: "ring",
                Ring { have, want, size: 24 }
                b { "{have}/{want}" }
            }
        }
    }
}

/// A series' or setlist's art, else a cover from its name.
#[component]
pub(crate) fn Art(name: String, art: Option<String>) -> Element {
    match art {
        Some(src) => rsx! { Picture { src } },
        None => rsx! { Cover { title: name.clone(), hue: look::str_hue(&name) } },
    }
}

/// Setlists.
#[component]
pub fn SetlistsView(home: Launcher, phone: bool, on_press: EventHandler<Press>) -> Element {
    let here: Vec<(usize, &ShowCard)> = home.shows.iter().enumerate().filter(|(_, show)| home.show_here(show)).collect();
    let recurring: Vec<(usize, &ShowCard)> = here.iter().copied().filter(|(_, show)| show.recurs.is_some()).collect();
    let once: Vec<(usize, &ShowCard)> = here.iter().copied().filter(|(_, show)| show.recurs.is_none()).collect();
    let loose: Vec<(usize, &SetlistCard)> = home.loose().collect();
    let today = home.today;
    let sheets = use_sheets();
    let edits = use_editing().is_some();
    let signed_out = use_sign_in();
    let any = !home.shows.is_empty() || !loose.is_empty();
    let mut every = use_signal(|| false);
    let library = try_use_context::<crate::PhoneHome>();
    if every() || library.is_some_and(|state| (state.finding)()) {
        return rsx! { EveryView { home, on_press, on_back: move |()| every.set(false) } };
    }
    let tools = rsx! {
        Joined {
            Tool { label: "Every setlist", press: "every-set", icon: I::Search, onclick: move |_| every.set(true) }
            if edits {
                Hair {}
                Tool { label: "New setlist", press: "new-set", icon: I::Plus, onclick: move |_| sheets.open(Sheet::New { event: None, date: None }) }
            }
        }
    };
    rsx! {
        Page {
            if library.is_none() { PlaceBar { phone, on_press, tools } }
            super::sessions::PlaceBody { scroll: library.map(|state|state.sets_scroll),
                div { class: "ln-page", "data-home-list": "all-setlists",
                    if !any {
                        if let Some(sign_in) = signed_out {
                            AskSignIn { sign_in }
                        } else {
                            div { class: "ln-empty",
                                p { if home.setlists_folder.is_empty() { "No setlists yet." } else { "No setlists in {home.setlists_folder}." } }
                            }
                        }
                    }
                    if !recurring.is_empty() {
                        section { class: "ln-sec",
                            div { class: "ln-h", "Recurring" }
                            div { class: "evgrid ln-evgrid",
                                for (n , show) in recurring {
                                    {
                                        let next = today.and_then(|today| next_meeting(&home, show, today));
                                        let have = next.and_then(|(at, _)| at).map_or(0, |at| home.setlists[at].songs);
                                        let when = match (next, today) {
                                            (Some((_, date)), Some(today)) if days_of(date) == days_of(today) => "Today".to_string(),
                                            (Some((_, date)), Some(today)) if days_of(date) - days_of(today) < 7 => short_day(date),
                                            (Some((_, date)), _) => format!("{} {}", month(date), date.day),
                                            (None, _) => String::new(),
                                        };
                                        let tone = if have == 0 { "none" } else if have >= show.size as usize { "ok" } else { "" };
                                        rsx! {
                                            button {
                                                key: "{show.id.0}",
                                                class: "ev",
                                                "data-home-show": "{show.name}",
                                                onclick: move |_| on_press.call(Press::Show(n)),
                                                span { class: "evlogo",
                                                    Ring { have, want: show.size, size: 84 }
                                                    span { class: "evart", Art { name: show.name.clone(), art: show.art.clone() } }
                                                }
                                                span { class: "t1", "{show.name}" }
                                                span { class: "s1",
                                                    "{when}"
                                                    if next.is_some() && show.size > 0 {
                                                        " · "
                                                        b { class: "{tone}", "{have}/{show.size}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !once.is_empty() || !loose.is_empty() {
                        section { class: "ln-sec",
                            div { class: "ln-h", "Events" }
                            div { class: "showlist ln-showlist",
                                for (n , show) in once {
                                    {
                                        // A series of dates says its current one: today's, the next, else the last.
                                        let night = current_night(&show.nights, today).map(|at| &show.nights[at]);
                                        let sets: Vec<usize> = night.map(|night| night.setlists().collect()).unwrap_or_else(|| show.setlists.clone());
                                        let songs: usize = sets.iter().map(|&at| home.setlists[at].songs).sum();
                                        let sets = sets.len();
                                        let open = night.map_or(0, ShowNight::open);
                                        let term = night.map(|night| night.term.clone()).unwrap_or_default();
                                        let next = night.and_then(|night| night.date);
                                        rsx! {
                                            button {
                                                key: "{show.id.0}",
                                                class: "showc",
                                                "data-home-show": "{show.name}",
                                                onclick: move |_| on_press.call(Press::Show(n)),
                                                span { class: "showart", Art { name: show.name.clone(), art: show.art.clone() } }
                                                span { class: "mid",
                                                    span { class: "t1", "{show.name}" }
                                                    span { class: "s1",
                                                        if !term.is_empty() {
                                                            "{term} · "
                                                        }
                                                        "{sets} sets · {songs_words(songs)}"
                                                        if open > 0 {
                                                            " · {open} open"
                                                        }
                                                    }
                                                }
                                                if let Some(date) = next {
                                                    Cal { top: month(date), big: date.day.to_string() }
                                                }
                                            }
                                        }
                                    }
                                }
                                for (n , card) in loose {
                                    button {
                                        key: "{card.id.0}",
                                        class: "showc",
                                        "data-home-setlist": "{card.name}",
                                        onclick: move |_| on_press.call(Press::Setlist(n)),
                                        span { class: "showart", Art { name: card.name.clone(), art: card.art.clone() } }
                                        span { class: "mid",
                                            span { class: "t1", "{card.name}" }
                                            span { class: "s1", "{card.detail} · {songs_words(card.songs)}" }
                                        }
                                        if let Some(date) = card.date {
                                            Cal { top: month(date), big: date.day.to_string() }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(sign_in) = signed_out.filter(|_| any) {
                        AskSignIn { sign_in, slim: true }
                    }
                }
            }
        }
    }
}

/// The days a recurring show meets, in words: "Every Sunday and Wednesday".
fn days_words(days: &[u8]) -> String {
    const NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let names: Vec<&str> = days.iter().map(|&day| NAMES[usize::from(day) % 7]).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => format!("Every {one}"),
        [rest @ .., last] => format!("Every {} and {last}", rest.join(", ")),
    }
}

/// A meeting's row: its day, its name and songs, how planned.
#[component]
fn Meeting(
    date: Option<Date>,
    at: Option<usize>,
    home: Launcher,
    want: u32,
    today: Option<Date>,
    /// The recurring event it's a meeting of: a day with no set is planned
    /// by pressing it, where a set can be made.
    #[props(default)]
    of: Option<EventId>,
    on_press: EventHandler<Press>,
) -> Element {
    let sheets = use_sheets();
    let editing = use_editing();
    let plans = of.filter(|_| at.is_none() && editing.is_some());
    let card = at.map(|at| home.setlists[at].clone());
    let have = card.as_ref().map_or(0, |card| card.songs);
    let title = match (date, today) {
        (Some(date), _) => format!("{} {} {}", short_day(date), month(date), date.day),
        (None, _) => card.as_ref().map(|card| card.name.clone()).unwrap_or_default(),
    };
    let sub = match (date, today) {
        // Today, Tomorrow, a weekday this week; a later date says no more than the title.
        (Some(date), Some(today)) => Some(when_words(date, today)).filter(|words| *words != title).unwrap_or_default(),
        _ => String::new(),
    };
    let sub = if sub.is_empty() && card.is_none() {
        "No setlist yet".to_owned()
    } else {
        sub
    };
    rsx! {
        button {
            class: if at.is_some() { "ag" } else { "ag ln-unplanned" },
            "data-home-setlist": card.as_ref().map(|card| card.name.clone()).unwrap_or_default(),
            "data-set-plan": plans.as_ref().and(date).map(|date| launcher_model::editing::date_text(Some(date))).unwrap_or_default(),
            onclick: move |_| {
                if let Some(at) = at {
                    on_press.call(Press::Setlist(at));
                } else if plans.is_some() {
                    sheets.open(Sheet::New { event: plans.clone(), date });
                }
            },
            if let Some(date) = date {
                Cal { top: short_day(date), big: date.day.to_string() }
            }
            span { class: "mid",
                span { class: "t1", "{title}" }
                span { class: "s1",
                    "{sub}"
                    if let Some(card) = &card {
                        if !card.detail.is_empty() && sub.is_empty() {
                            "{card.detail}"
                        }
                    }
                }
            }
            Planned { have, want }
        }
    }
}

/// A show's page.
#[component]
pub fn ShowView(home: Launcher, id: EventId, on_press: EventHandler<Press>) -> Element {
    // The date picked, else the current one.
    let mut picked = use_signal(|| None::<EventId>);
    let back = EventHandler::new(move |()| on_press.call(Press::Back));
    let Some(show) = home.shows.iter().find(|show| show.id == id).cloned() else {
        return rsx! {
            Page {
                Bar { back, title: "Setlists".to_string() }
                div { class: "body", div { class: "ln-empty", p { "This show isn't there any more." } } }
            }
        };
    };
    let hue = look::str_hue(&show.name);
    let today = home.today;
    let shown: Option<ShowNight> = picked()
        .and_then(|id| show.nights.iter().find(|night| night.id == id))
        .or_else(|| current_night(&show.nights, today).map(|at| &show.nights[at]))
        .cloned();
    let sub = match &show.recurs {
        Some(days) => days_words(days),
        // Several dates: how many, first to last; one: when and where.
        None => match show.nights.as_slice() {
            [first, .., last] => {
                let span = match (first.date, last.date) {
                    (Some(a), Some(b)) => format!(" · {} {} – {} {}", month(a), a.day, month(b), b.day),
                    _ => String::new(),
                };
                let mut terms: Vec<&str> = show
                    .nights
                    .iter()
                    .map(|night| night.term.as_str())
                    .filter(|term| !term.is_empty())
                    .collect();
                terms.dedup();
                let terms = if terms.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", terms.join(", "))
                };
                format!("Series of {} dates{span}{terms}", show.nights.len())
            }
            [night] => night_words(night),
            [] => String::new(),
        },
    };
    let count = match &show.recurs {
        Some(_) if show.size > 0 => format!("{} a set · {} so far", songs_words(show.size as usize), show.setlists.len()),
        Some(_) => format!("{} sets", show.setlists.len()),
        None => format!("{} sets", show.setlists.len()),
    };
    // A recurring show's meetings: those coming (planned or not), then before.
    let (coming, before) = match (&show.recurs, today) {
        (Some(days), Some(today)) => {
            let mut coming: Vec<(Option<Date>, Option<usize>)> = show
                .setlists
                .iter()
                .filter(|&&n| home.setlists[n].date.is_some_and(|date| days_of(date) >= days_of(today)))
                .map(|&n| (home.setlists[n].date, Some(n)))
                .collect();
            for d in 0..AHEAD {
                let date = date_of(days_of(today) + d);
                if days.contains(&weekday_of(date)) && !coming.iter().any(|(at, _)| *at == Some(date)) {
                    coming.push((Some(date), None));
                }
            }
            coming.sort_by_key(|(date, _)| date.map(days_of));
            let mut before: Vec<(Option<Date>, Option<usize>)> = show
                .setlists
                .iter()
                .filter(|&&n| home.setlists[n].date.is_none_or(|date| days_of(date) < days_of(today)))
                .map(|&n| (home.setlists[n].date, Some(n)))
                .collect();
            before.reverse();
            (coming, before)
        }
        (Some(_), None) => (
            Vec::new(),
            show.setlists.iter().map(|&n| (home.setlists[n].date, Some(n))).collect(),
        ),
        (None, _) => (Vec::new(), Vec::new()),
    };
    rsx! {
        Page { tint: hue,
            Bar { back }
            div { class: "body",
                div { class: "ln-page ln-show",
                    div { class: "ln-showhead",
                        span { class: "ln-showart", Art { name: show.name.clone(), art: show.art.clone() } }
                        span { class: "ln-ct",
                            span { class: "ln-showname", "{show.name}" }
                            span { "{sub}" }
                            span { class: "dim", "{count}" }
                        }
                    }
                    if show.recurs.is_some() {
                        if !coming.is_empty() {
                            section { class: "ln-sec",
                                div { class: "ln-h", "Coming up" }
                                div { class: "agenda",
                                    for (date , at) in coming {
                                        Meeting { key: "{date:?}{at:?}", date, at, home: home.clone(), want: show.size, today, of: show.id.clone(), on_press }
                                    }
                                }
                            }
                        }
                        if !before.is_empty() {
                            section { class: "ln-sec",
                                div { class: "ln-h", "Before" }
                                div { class: "agenda",
                                    for (date , at) in before {
                                        Meeting { key: "{date:?}{at:?}", date, at, home: home.clone(), want: show.size, today: None, on_press }
                                    }
                                }
                            }
                        }
                    } else if let Some(night) = shown.clone() {
                        if show.nights.len() > 1 {
                            DatePicker { nights: show.nights.clone(), shown: night.id.clone(), today, on_pick: move |id| picked.set(Some(id)) }
                        }
                        Night { night, home: home.clone(), dated: show.nights.len() > 1, today, on_press }
                    }
                }
            }
        }
    }
}

/// A series' dates by term, the one shown marked; a past one dimmed.
#[component]
fn DatePicker(nights: Vec<ShowNight>, shown: EventId, today: Option<Date>, on_pick: EventHandler<EventId>) -> Element {
    let mut terms: Vec<(String, Vec<ShowNight>)> = Vec::new();
    for night in nights {
        match terms.last_mut() {
            Some((term, dates)) if *term == night.term => dates.push(night),
            _ => terms.push((night.term.clone(), vec![night])),
        }
    }
    rsx! {
        div { class: "ln-dates",
            for (term , dates) in terms {
                div { key: "{term}", class: "ln-term",
                    if !term.is_empty() {
                        span { class: "ln-termname", "{term}" }
                    }
                    for night in dates {
                        {
                            let past = matches!((night.date, today), (Some(date), Some(today)) if days_of(date) < days_of(today));
                            let on = night.id == shown;
                            let label = night.date.map_or_else(|| night.id.0.clone(), |date| format!("{} {}", month(date), date.day));
                            let id = night.id.clone();
                            rsx! {
                                button {
                                    key: "{night.id.0}",
                                    class: if past { "ln-date ln-was" } else { "ln-date" },
                                    "aria-current": if on { "true" } else { "false" },
                                    "data-home-date": "{label}",
                                    onclick: move |_| on_pick.call(id.clone()),
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// When and where a date is: "Tue Dec 8 · 18:30 · The Barn".
fn night_words(night: &ShowNight) -> String {
    [
        night.date.map(|date| format!("{} {} {}", short_day(date), month(date), date.day)),
        night.starts.clone(),
        Some(night.venue.clone()).filter(|venue| !venue.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// One date of a series: `dated`, headed by its day (a series of one
/// says it in the page's head); then its order, slot by slot.
#[component]
fn Night(night: ShowNight, home: Launcher, dated: bool, today: Option<Date>, on_press: EventHandler<Press>) -> Element {
    let past = matches!((night.date, today), (Some(date), Some(today)) if days_of(date) < days_of(today));
    let when = match (night.date, today) {
        (Some(date), Some(today)) => Some(when_words(date, today)).filter(|words| !words.contains(&date.day.to_string())),
        _ => None,
    };
    let sub = [
        when,
        night.starts.clone(),
        Some(night.venue.clone()).filter(|venue| !venue.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let empty = night.slots.is_empty() && night.unplaced.is_empty();
    rsx! {
        div { class: if past { "ln-night ln-past" } else { "ln-night" },
            if dated {
                div { class: "ln-nighthead",
                    if let Some(date) = night.date {
                        Cal { top: short_day(date), big: date.day.to_string() }
                    }
                    span { class: "mid",
                        span { class: "t1",
                            if let Some(date) = night.date {
                                "{short_day(date)} {month(date)} {date.day}"
                            }
                        }
                        span { class: "s1", "{sub}" }
                    }
                }
            }
            if empty {
                div { class: "agenda",
                    div { class: "ag ln-unplanned",
                        span { class: "ln-setmark", Icon { name: I::Plus, size: 18 } }
                        span { class: "mid",
                            span { class: "t1", "Nothing planned yet" }
                            span { class: "s1", "No setlists for this date" }
                        }
                    }
                }
            }
            for (k , slot) in night.slots.iter().enumerate() {
                            section { key: "{k}", class: "ln-sec",
                                if !slot.when.is_empty() {
                                    div { class: "ln-h", "{slot.when}" }
                                }
                                div { class: "agenda",
                                    for (j , item) in slot.items.iter().enumerate() {
                                        match item {
                                            SlotCard::Set(at) => {
                                                let at = *at;
                                                let card = home.setlists[at].clone();
                                                rsx! {
                                                    button { key: "{j}", class: "ag", "data-home-setlist": "{card.name}", onclick: move |_| on_press.call(Press::Setlist(at)),
                                                        span { class: "ln-setmark", style: "--h:{look::str_hue(&card.name)}", Icon { name: I::Setlist, size: 18 } }
                                                        span { class: "mid",
                                                            span { class: "t1", "{card.name}" }
                                                            span { class: "s1", "{songs_words(card.songs)}" }
                                                        }
                                                        span { class: "chev", Icon { name: I::ChevRight, size: 16 } }
                                                    }
                                                }
                                            }
                                            SlotCard::Open(name) => rsx! {
                                                div { key: "{j}", class: "ag ln-unplanned",
                                                    span { class: "ln-setmark", Icon { name: I::Plus, size: 18 } }
                                                    span { class: "mid",
                                                        span { class: "t1", "{name}" }
                                                        span { class: "s1", "No setlist yet" }
                                                    }
                                                }
                                            },
                                            SlotCard::Item(title) => rsx! {
                                                div { key: "{j}", class: "ln-slotitem", "{title}" }
                                            },
                                        }
                                    }
                                }
                            }
                        }
            if !night.unplaced.is_empty() {
                div { class: "agenda",
                    for &at in night.unplaced.iter() {
                        Meeting { key: "{at}", date: home.setlists[at].date, at: Some(at), home: home.clone(), want: 0, today, on_press }
                    }
                }
            }
        }
    }
}
