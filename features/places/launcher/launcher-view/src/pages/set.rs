//! A set: its running order in its sections, each song with its key and
//! tempo, the items between songs, and its notes. Old Studio's
//! `apps/studio/src/pages/set.rs` (`SetView`, `SetList`, `EntryRow`,
//! `KeyChip`; 6985ad98f), its markup and classes kept so its CSS applies;
//! read from the setlist file the store resolved ([`RunningOrder`]) where
//! it read a live Drive document.
//!
//! Not here yet, for want of the data or the action in the rewrite: the
//! bar's Add songs, The band and Print (the More tab has what a set does
//! here), dragging rows, the inspector and entry editor, a moved key's
//! "+3", who leads a song, its arrangement (every song shows Normal),
//! the files' readiness, your part, the band, rehearsals and sharing.

use dioxus::prelude::*;
use launcher_model::navigation::Tab;
use launcher_model::{Press, Row, RowKind, RunningOrder, SongLights, SongRig, artist_and_length};
use setlist::Date;

use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::{Bar, Cal, Cover, Hero, Joined, MON, Page, Picture, Tool};

/// A setlist's page. `lighting` is Ignition's: each song shows its
/// lighting where Studio shows its key, and there is no Listen. `rigs` is
/// Signal's: each song shows its rig there, and there is no Listen either.
#[component]
pub fn SetView(
    order: Option<RunningOrder>,
    today: Option<Date>,
    phone: bool,
    lighting: bool,
    #[props(default)] rigs: bool,
    on_press: EventHandler<Press>,
) -> Element {
    let back = move |()| on_press.call(Press::Back);
    let Some(order) = order else {
        return rsx! {
            Page {
                Bar { back: EventHandler::new(back), title: "Setlists".to_string() }
                div { class: "body",
                    p { class: "empty", "This setlist doesn't read: its file may have been moved or broken." }
                }
            }
        };
    };
    let info = &order.facts;
    let songs: Vec<&Row> = order.songs();
    let total: f64 = order
        .rows
        .iter()
        .filter_map(|row| match &row.what {
            RowKind::Song { length, .. } | RowKind::Item { length, .. } => *length,
            RowKind::Section => None,
        })
        .sum();
    let missing = (info.size as usize).saturating_sub(songs.len());
    let tools = rsx! {
        Joined {
            Tool {
                label: "More",
                icon: I::More,
                onclick: move |_| on_press.call(Press::Tab(Tab::More)),
            }
        }
    };
    let when = info.date;
    let has_place = !info.place.is_empty() || info.call.is_some();
    let count = songs.len();
    rsx! {
        Page { tint: info.hue,
            Bar { back: EventHandler::new(back), tools }
            div { class: "body setbody",
                Hero {
                    img: info.art.clone(),
                    hue: info.hue,
                    title: order.name.clone(),
                    kicker: info.kind.clone(),
                    facts: rsx! {
                        span { class: "when2",
                            if let Some(d) = when {
                                Cal { top: MON[usize::from(d.month.clamp(1, 12)) - 1].to_string(), big: d.day.to_string() }
                            }
                            if has_place {
                                span { class: "loc",
                                    Icon { name: I::Mappin, size: 14, w: 2.0 }
                                    span {
                                        b { "{info.place}" }
                                        small {
                                            if let Some(call) = &info.call {
                                                span { class: "call", "Call {call}" }
                                            }
                                            if let Some(starts) = &info.starts {
                                                " · Starts {starts}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    sub: rsx! {
                        span { class: "infobtn",
                            match (when, today) {
                                (Some(d), Some(t)) => launcher_model::when_words(d, t),
                                (Some(d), None) => format!("{} {}", MON[usize::from(d.month.clamp(1, 12)) - 1], d.day),
                                (None, _) => "No date".to_string(),
                            }
                        }
                        if missing > 0 {
                            " · "
                            span { class: "todo2", "{count} of {info.size} songs" }
                        }
                        span { class: "hcount",
                            "{count} songs"
                            if total > 0.0 {
                                " · {look::dur(total)}"
                            }
                        }
                        if count > 0 {
                            span { class: "ln-setacts",
                                if !lighting && !rigs {
                                button {
                                    class: "playset",
                                    "data-home-press": "play-the-set",
                                    title: "Play the set through: each song's reference, its chart and lights following",
                                    onclick: move |_| on_press.call(Press::Primary),
                                    Icon { name: I::Play, size: 14, w: 2.4 }
                                    "Listen"
                                }
                                }
                                button {
                                    class: "playset ln-openset",
                                    "data-home-press": "open-the-set",
                                    title: "Open the set in full: every track, as made",
                                    onclick: move |_| on_press.call(Press::OpenSet),
                                    Icon { name: I::Folder, size: 14, w: 2.2 }
                                    "Open"
                                }
                            }
                        }
                    },
                }
                SetList {
                    rows: order.rows.clone(),
                    lights: lighting.then(|| order.lights.clone()),
                    rigs: rigs.then(|| order.rigs.clone()),
                    on_press,
                }
                if missing > 0 {
                    div { class: "trow roomy add",
                        span { class: "sart empty",
                            Icon { name: I::Plus, size: 18, w: 2.0 }
                        }
                        span { class: "mid",
                            span { class: "t1",
                                if missing == 1 { "1 more song to plan" } else { "{missing} more songs to plan" }
                            }
                            span { class: "s1", "From the library" }
                        }
                        span {}
                    }
                }
                if !order.notes.is_empty() {
                    div { class: "dayhead", "Notes" }
                    div { class: "setnotes", "{order.notes}" }
                }
            }
        }
    }
}

/// The running order: each act a card under its name, its count and
/// length (the prototype's show page, `pageProject`'s `ssec` and
/// `scard`); songs before any act in a card of their own. With `lights`
/// (Ignition), each song shows its lighting in place of its key; with
/// `rigs` (Signal), its rig.
#[component]
fn SetList(
    rows: Vec<Row>,
    lights: Option<Vec<(setlist::EntryId, SongLights)>>,
    #[props(default)] rigs: Option<Vec<(setlist::EntryId, SongRig)>>,
    on_press: EventHandler<Press>,
) -> Element {
    let mut acts: Vec<(Option<String>, Vec<Row>)> = Vec::new();
    for row in rows {
        match row.what {
            RowKind::Section => acts.push((Some(row.title.clone()), Vec::new())),
            _ => match acts.last_mut() {
                Some((_, list)) => list.push(row),
                None => acts.push((None, vec![row])),
            },
        }
    }
    rsx! {
        div { "data-home-list": "running-order",
            for (n, (name, list)) in acts.into_iter().enumerate() {
                {
                    let songs = list.iter().filter(|row| matches!(row.what, RowKind::Song { .. })).count();
                    let length: f64 = list
                        .iter()
                        .filter_map(|row| match &row.what {
                            RowKind::Song { length, .. } | RowKind::Item { length, .. } => *length,
                            RowKind::Section => None,
                        })
                        .sum();
                    rsx! {
                        Fragment { key: "{n}",
                        if let Some(name) = name {
                            div { class: "ssec",
                                "{name}"
                                span {
                                    if songs == 1 { "1 song" } else { "{songs} songs" }
                                    if length > 0.0 {
                                        " · {look::dur(length)}"
                                    }
                                }
                            }
                        }
                        div { class: "scard",
                            for row in list {
                                EntryRow {
                                    key: "{row.entry.0}",
                                    row: row.clone(),
                                    lights: lights.as_ref().map(|lights| {
                                        lights.iter().find(|(entry, _)| *entry == row.entry).map(|(_, each)| each.clone()).unwrap_or(SongLights::Dark)
                                    }),
                                    rig: rigs.as_ref().map(|rigs| {
                                        rigs.iter().find(|(entry, _)| *entry == row.entry).map(|(_, each)| each.clone()).unwrap_or(SongRig::NoRig)
                                    }),
                                    on_press,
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

/// The icon of an item that is not a song.
fn item_icon(kind: &str) -> I {
    match kind {
        "Reading" => I::Book,
        "Announcement" => I::Megaphone,
        "Prayer" => I::Heart,
        "Video" => I::Video,
        _ => I::Message,
    }
}

/// A song's art: its own, else a cover generated from its title.
#[component]
pub(crate) fn SongArt(title: String, art: Option<String>) -> Element {
    rsx! {
        span { class: "sart",
            if let Some(src) = art {
                Picture { src }
            } else {
                Cover { title: title.clone(), size: 44, hue: look::str_hue(&title) }
            }
        }
    }
}

/// A row of an act: a song (its art, its title over its tempo and length,
/// its key, or its lighting when `lights` is given, or its rig when `rig`
/// is), or an item.
#[component]
fn EntryRow(row: Row, lights: Option<SongLights>, #[props(default)] rig: Option<SongRig>, on_press: EventHandler<Press>) -> Element {
    let entry = row.entry;
    let open = move |_| on_press.call(Press::Song(entry));
    let body = match &row.what {
        RowKind::Song {
            artist,
            key,
            length,
            folder,
            ..
        } => {
            // The prototype's line: who it's by and how long it runs.
            let line = match (folder, artist_and_length(artist.as_deref(), *length)) {
                (Some(_), line) => line,
                (None, line) if line.is_empty() => "Not on this computer".to_string(),
                (None, line) => format!("{line} · not on this computer"),
            };
            rsx! {
                SongArt { title: row.title.clone(), art: row.art.clone() }
                button { class: "mid", onclick: open,
                    span { class: "t1", "{row.title}" }
                    span { class: "s1", "{line}" }
                    if !row.notes.is_empty() {
                        span { class: "meta3",
                            span { class: "ld",
                                Icon { name: I::Message, size: 12, w: 2.0 }
                                "{row.notes}"
                            }
                        }
                    }
                }
                span { class: "rcol",
                    match (&lights, &rig) {
                        (Some(lights), _) => rsx! { LightsChip { lights: lights.clone() } },
                        (None, Some(rig)) => rsx! { RigChip { rig: rig.clone() } },
                        (None, None) => rsx! { KeyChip { cur: key.clone() } },
                    }
                }
            }
        }
        RowKind::Item { kind, length } => rsx! {
            span { class: "sart empty",
                Icon { name: item_icon(kind), size: 18, w: 2.0 }
            }
            button { class: "mid", onclick: open,
                span { class: "t1", "{row.title}" }
                span { class: "s1",
                    "{kind}"
                    if let Some(l) = length {
                        " · {look::dur(*l)}"
                    }
                }
            }
            span {}
        },
        RowKind::Section => rsx! {},
    };
    rsx! {
        div { class: "trow roomy show2", "data-home-song": "{row.title}", {body} }
        if row.segue {
            div { class: "segue",
                Icon { name: I::ChevDown, size: 12, w: 2.2 }
                "Segue"
            }
        }
    }
}

/// The key: big in its colour.
#[component]
pub fn KeyChip(cur: Option<String>) -> Element {
    let Some(cur) = cur else {
        return rsx! {
            span { class: "key2 nokey", aria_label: "No key set",
                b { "Key" }
            }
        };
    };
    let h = look::hue(cur.trim_end_matches('m')).unwrap_or(0);
    rsx! {
        span { class: "key2", style: "--h:{h}", aria_label: "Key {cur}",
            b { "{cur}" }
        }
    }
}

/// A song's lighting, Ignition's in place of the key: its show by name,
/// a named show whose file is missing, lighting kept in the session, or
/// none.
#[component]
pub fn LightsChip(lights: SongLights) -> Element {
    let label = match &lights {
        SongLights::Show { name } | SongLights::Missing { name } => name.clone(),
        SongLights::InTheSession => "Session".to_string(),
        SongLights::Dark => "None".to_string(),
    };
    rsx! {
        span {
            class: "ln-songlights",
            "data-song-lights": lights.kind(),
            title: lights.words(),
            aria_label: lights.words(),
            Icon { name: I::Bulb, size: 13, w: 2.2 }
            b { "{label}" }
        }
    }
}

/// A song's rig, Signal's in place of the key: its profile by name (its
/// patches in its title), or none.
#[component]
pub fn RigChip(rig: SongRig) -> Element {
    let label = match &rig {
        SongRig::Rig { profile, .. } => profile.clone(),
        SongRig::NoRig => "None".to_string(),
    };
    rsx! {
        span {
            class: "ln-songlights",
            "data-song-rig": rig.kind(),
            title: rig.words(),
            aria_label: rig.words(),
            Icon { name: I::Pads, size: 13, w: 2.2 }
            b { "{label}" }
        }
    }
}
