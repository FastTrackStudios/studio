//! A set: its running order in its sections, each song with its key and
//! tempo, the items between songs, and its notes. Old Studio's
//! `apps/studio/src/pages/set.rs` (`SetView`, `SetList`, `EntryRow`,
//! `KeyChip`; 6985ad98f), its markup and classes kept so its CSS applies;
//! read from the setlist file the store resolved ([`RunningOrder`]) where
//! it read a live Drive document.
//!
//! Where the app can keep a change ([`Editing`]), as old Studio had it:
//! Add songs, the set's details, rows dragged by their grips, a song's
//! key, arrangement and entry editor (the inspector beside the list from
//! [`INSPECTOR_FROM`], a sheet below it). A row's tap opens the song here,
//! so the editor is behind its ⋯.
//!
//! Not here yet, for want of the data or the action in the rewrite: The
//! band and Print, who leads a song, the files' readiness, your part, the
//! band, rehearsals and sharing.

use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::editing::{self, Played, key_name, semitones};
use launcher_model::navigation::Tab;
use launcher_model::{Press, Row, RowKind, RunningOrder, SongLights, SongRig, artist_and_length};
use setlist::{Date, EntryId, SetlistId};

use crate::editing::{Editing, Sheet, use_editing, use_sheets};
use crate::icons::{I, Icon};
use crate::look;
use crate::pages::set_sheets::{EntryEditor, sign};
use crate::pieces::{Bar, Cal, Cover, Hair, Hero, Joined, MON, Page, Picture, Tool};

/// The window's width (points) from which a set's page has its inspector.
pub const INSPECTOR_FROM: f64 = 1100.0;

/// A setlist's page. `lighting` is Ignition's: each song shows its
/// lighting where Studio shows its key, and there is no Listen. `rigs` is
/// Signal's: each song shows its rig there, and there is no Listen either.
/// `wide`: room for the inspector beside the running order.
#[component]
pub fn SetView(
    order: Option<RunningOrder>,
    /// With no `order`: it's still being read, not one that doesn't read.
    #[props(default)]
    reading: bool,
    today: Option<Date>,
    phone: bool,
    /// Whether it has Listen and the set's other pages (More): Keyflow has
    /// not, a song of it opens there.
    #[props(default = true)]
    listens: bool,
    #[props(default)] wide: bool,
    lighting: bool,
    #[props(default)] rigs: bool,
    on_press: EventHandler<Press>,
) -> Element {
    let back = move |()| on_press.call(Press::Back);
    let editing = use_editing();
    let sheets = use_sheets();
    // The entry in the inspector.
    let mut picked = use_signal(|| None::<EntryId>);
    let Some(order) = order else {
        return rsx! {
            Page {
                Bar { back: EventHandler::new(back), title: "Setlists".to_string() }
                div { class: "body",
                    p { class: "empty",
                        if reading {
                            "Reading the setlist…"
                        } else {
                            "This setlist doesn't read: its file may have been moved or broken."
                        }
                    }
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
    let id = order.id.clone();
    // The set as it can be changed; none where nothing can be kept.
    let edits = editing.filter(|editing| editing.set(&id).is_some());
    let inspector = edits.filter(|_| wide);
    let (adding, planning, detailing, dated) = (id.clone(), id.clone(), id.clone(), id.clone());
    // A song's key as its row says it: its chart's, when the library has none.
    let keys: std::rc::Rc<Vec<(EntryId, Option<String>)>> = std::rc::Rc::new(
        order
            .rows
            .iter()
            .map(|row| match &row.what {
                RowKind::Song { key, .. } => (row.entry, key.clone()),
                RowKind::Section | RowKind::Item { .. } => (row.entry, None),
            })
            .collect(),
    );
    let key_shown = move |entry: EntryId| keys.iter().find(|(of, _)| *of == entry).and_then(|(_, key)| key.clone());
    let on_edit = EventHandler::new({
        let (id, key_shown) = (id.clone(), key_shown.clone());
        move |entry: EntryId| {
            if inspector.is_some() {
                picked.set(Some(entry));
            } else {
                sheets.open(Sheet::Entry(id.clone(), entry, key_shown(entry)));
            }
        }
    });
    let chosen = picked().filter(|entry| order.rows.iter().any(|row| row.entry == *entry));
    let tools = rsx! {
        Joined {
            if edits.is_some() {
                Tool { label: "Add songs", press: "add-songs", icon: I::Plus, onclick: move |_| sheets.open(Sheet::AddSongs(adding.clone())) }
                Hair {}
                Tool { label: "The set's details", press: "set-details", icon: I::Pencil, onclick: move |_| sheets.open(Sheet::Details(detailing.clone())) }
            }
            // Its other pages, where it has them.
            if listens {
                if edits.is_some() {
                    Hair {}
                }
                Tool {
                    label: "More",
                    icon: I::More,
                    onclick: move |_| on_press.call(Press::Tab(Tab::More)),
                }
            }
        }
    };
    let when = info.date;
    let has_place = !info.place.is_empty() || info.call.is_some();
    let count = songs.len();
    let day = match (when, today) {
        (Some(d), Some(t)) => launcher_model::when_words(d, t),
        (Some(d), None) => format!("{} {}", MON[usize::from(d.month.clamp(1, 12)) - 1], d.day),
        (None, _) => "No date".to_string(),
    };
    let list = rsx! {
        SetList {
            id: id.clone(),
            rows: order.rows.clone(),
            lights: lighting.then(|| order.lights.clone()),
            rigs: rigs.then(|| order.rigs.clone()),
            edits,
            picked: chosen.filter(|_| inspector.is_some()),
            on_edit,
            on_press,
        }
        if edits.is_some() && (missing > 0 || order.rows.is_empty()) {
            button {
                class: "trow roomy add",
                "data-set-press": "add-songs",
                onclick: move |_| sheets.open(Sheet::AddSongs(planning.clone())),
                Planning { missing }
            }
        } else if missing > 0 {
            div { class: "trow roomy add", Planning { missing } }
        }
        if !order.notes.is_empty() {
            div { class: "dayhead", "Notes" }
            div { class: "setnotes", "{order.notes}" }
        }
    };
    rsx! {
        Page { tint: info.hue,
            Bar { back: EventHandler::new(back), tools }
            div { class: if inspector.is_some() { "body setbody wide" } else { "body setbody" },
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
                                                span { class: "call", "Call\u{a0}{call}" }
                                            }
                                            if let Some(starts) = &info.starts {
                                                " · Starts\u{a0}{starts}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    sub: rsx! {
                        if edits.is_some() {
                            button {
                                class: "infobtn",
                                "data-set-press": "day",
                                onclick: move |_| sheets.open(Sheet::Details(dated.clone())),
                                "{day}"
                                Icon { name: I::Pencil, size: 12, w: 2.2 }
                            }
                        } else {
                            span { class: "infobtn", "{day}" }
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
                                if !lighting && !rigs && listens {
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
                if let Some(editing) = inspector {
                    div { class: "setgrid",
                        div { class: "setmain", {list} }
                        aside { class: "inspector", "data-set-inspector": if chosen.is_some() { "picked" } else { "empty" },
                            if let Some(entry) = chosen {
                                EntryEditor { key: "{entry.0}", editing, set: id.clone(), entry, shown: key_shown(entry) }
                            } else {
                                div { class: "insp-empty",
                                    Icon { name: I::Setlist, size: 22 }
                                    b { "Pick a song" }
                                }
                            }
                        }
                    }
                } else {
                    {list}
                }
            }
        }
    }
}

/// The songs still to plan, else that songs can be added.
#[component]
fn Planning(missing: usize) -> Element {
    rsx! {
        span { class: "sart empty",
            Icon { name: I::Plus, size: 18, w: 2.0 }
        }
        span { class: "mid",
            span { class: "t1",
                match missing {
                    0 => "Add songs".to_owned(),
                    1 => "1 more song to plan".to_owned(),
                    more => format!("{more} more songs to plan"),
                }
            }
            span { class: "s1", "From the library" }
        }
        span {}
    }
}

/// A row being dragged by its grip: which, what it would go before (the
/// end: none), and where the rows are.
#[derive(Clone, Copy, PartialEq)]
struct Drag {
    held: Signal<Option<EntryId>>,
    over: Signal<Option<Option<EntryId>>>,
    places: Signal<Vec<(EntryId, f64, f64)>>,
    rows: Signal<BTreeMap<EntryId, Rc<MountedData>>>,
}

fn use_drag() -> Drag {
    Drag {
        held: use_signal(|| None),
        over: use_signal(|| None),
        places: use_signal(Vec::new),
        rows: use_signal(BTreeMap::new),
    }
}

impl Drag {
    /// `entry` taken: the rows measured where they are now, `order` theirs.
    fn take(mut self, entry: EntryId, order: Vec<EntryId>) {
        self.held.set(Some(entry));
        self.over.set(None);
        self.places.set(Vec::new());
        let rows: Vec<_> = {
            let rows = self.rows.peek();
            order
                .into_iter()
                .filter_map(|entry| Some((entry, rows.get(&entry)?.clone())))
                .collect()
        };
        spawn(async move {
            let mut places = Vec::with_capacity(rows.len());
            for (entry, row) in rows {
                if let Ok(rect) = row.get_client_rect().await {
                    places.push((entry, rect.origin.y, rect.size.height));
                }
            }
            self.places.set(places);
        });
    }

    fn moved(mut self, y: f64) {
        if self.held.peek().is_none() || self.places.peek().is_empty() {
            return;
        }
        let over = editing::drop_before(&self.places.peek(), y);
        if *self.over.peek() != Some(over) {
            self.over.set(Some(over));
        }
    }

    /// Let go: what was held and what it goes before, when it was moved.
    fn drop(mut self) -> Option<(EntryId, Option<EntryId>)> {
        let held = self.held.take();
        let over = self.over.take();
        held.zip(over)
    }

    /// `entry`'s class, for a row or a section's head.
    fn class(self, entry: EntryId) -> &'static str {
        let held = (self.held)();
        if held == Some(entry) {
            " held"
        } else if held.is_some() && (self.over)() == Some(Some(entry)) {
            " over"
        } else {
            ""
        }
    }
}

/// The running order: each act a card under its name, its count and
/// length (the prototype's show page, `pageProject`'s `ssec` and
/// `scard`); songs before any act in a card of their own. With `lights`
/// (Ignition), each song shows its lighting in place of its key; with
/// `rigs` (Signal), its rig. With `edits`, each row has its grip, its key
/// and arrangement to press and its ⋯ (`on_edit`).
#[component]
fn SetList(
    id: SetlistId,
    rows: Vec<Row>,
    lights: Option<Vec<(setlist::EntryId, SongLights)>>,
    #[props(default)] rigs: Option<Vec<(setlist::EntryId, SongRig)>>,
    edits: Option<Editing>,
    picked: Option<EntryId>,
    on_edit: EventHandler<EntryId>,
    on_press: EventHandler<Press>,
) -> Element {
    let mut drag = use_drag();
    let running: Vec<EntryId> = rows.iter().map(|row| row.entry).collect();
    let on_grip = EventHandler::new(move |entry: EntryId| drag.take(entry, running.clone()));
    // How the set plays each song, where it can be changed.
    let plays: BTreeMap<EntryId, Played> = edits
        .and_then(|editing| {
            let shelf = editing.shelf.read();
            let set = shelf.setlists.get(&id)?;
            Some(
                set.songs()
                    .map(|entry| (entry.id, editing::played(&shelf.library, entry)))
                    .collect(),
            )
        })
        .unwrap_or_default();
    let mut acts: Vec<(Option<(EntryId, String)>, Vec<Row>)> = Vec::new();
    for row in rows {
        match row.what {
            RowKind::Section => acts.push((Some((row.entry, row.title.clone())), Vec::new())),
            _ => match acts.last_mut() {
                Some((_, list)) => list.push(row),
                None => acts.push((None, vec![row])),
            },
        }
    }
    let held = (drag.held)().is_some();
    let dropped = id.clone();
    rsx! {
        div {
            "data-home-list": "running-order",
            onpointermove: move |event| {
                // Let go where the window didn't hear it.
                if drag.held.peek().is_some() && event.held_buttons().is_empty() {
                    drag.drop();
                } else {
                    drag.moved(event.client_coordinates().y);
                }
            },
            onpointerup: move |_| {
                if let Some((entry, before)) = drag.drop()
                    && let Some(editing) = edits
                    && let Some(set) = editing.set(&dropped)
                {
                    editing.act(editing::move_before(&set, entry, before));
                }
            },
            onpointercancel: move |_| {
                drag.drop();
            },
            if held {
                div { class: "ln-dragging" }
            }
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
                        if let Some((head, name)) = name {
                            div {
                                class: "ssec{drag.class(head)}",
                                "data-set-section": "{head.0}",
                                onmounted: move |event| {
                                    drag.rows.write().insert(head, event.data());
                                },
                                if edits.is_some() {
                                    Grip { entry: head, on_grip }
                                    button { class: "ln-secname", "data-set-edit": "{head.0}", onclick: move |_| on_edit.call(head), "{name}" }
                                } else {
                                    "{name}"
                                }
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
                                    edits: edits.map(|_| Edits {
                                        set: id.clone(),
                                        plays: plays.get(&row.entry).cloned(),
                                        picked: picked == Some(row.entry),
                                        drag,
                                        on_grip,
                                        on_edit,
                                    }),
                                    on_press,
                                }
                            }
                        }
                        }
                    }
                }
            }
            if held {
                div { class: if (drag.over)() == Some(None) { "dropend on" } else { "dropend" }, "data-set-end": "", "Drop here for the end" }
            }
        }
    }
}

/// What a row held by its grip is dragged with.
#[component]
fn Grip(entry: EntryId, on_grip: EventHandler<EntryId>) -> Element {
    rsx! {
        span {
            class: "grip",
            aria_label: "Drag to move",
            "data-set-grip": "{entry.0}",
            onpointerdown: move |event| {
                event.prevent_default();
                on_grip.call(entry);
            },
            Icon { name: I::Grip, size: 14, w: 2.0 }
        }
    }
}

/// What a row can be changed with.
#[derive(Clone, PartialEq)]
struct Edits {
    set: SetlistId,
    /// How the set plays it, a song.
    plays: Option<Played>,
    /// It's the one in the inspector.
    picked: bool,
    drag: Drag,
    on_grip: EventHandler<EntryId>,
    on_edit: EventHandler<EntryId>,
}

/// The icon of an item that is not a song.
pub(crate) fn item_icon(kind: &str) -> I {
    match kind {
        "Section" => I::Hash,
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
fn EntryRow(
    row: Row,
    lights: Option<SongLights>,
    #[props(default)] rig: Option<SongRig>,
    edits: Option<Edits>,
    on_press: EventHandler<Press>,
) -> Element {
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
                        (None, None) => match &edits {
                            Some(edits) => rsx! { Plays { entry, set: edits.set.clone(), played: edits.plays.clone().unwrap_or_default(), cur: key.clone() } },
                            None => rsx! { KeyChip { cur: key.clone() } },
                        },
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
    let class = match &edits {
        Some(edits) => format!(
            "trow roomy show2 ln-edits{}{}",
            edits.drag.class(entry),
            if edits.picked { " picked" } else { "" }
        ),
        None => "trow roomy show2".to_owned(),
    };
    rsx! {
        div {
            class: "{class}",
            "data-home-song": "{row.title}",
            onmounted: {
                let drag = edits.as_ref().map(|edits| edits.drag);
                move |event: MountedEvent| {
                    if let Some(mut drag) = drag {
                        drag.rows.write().insert(entry, event.data());
                    }
                }
            },
            if let Some(edits) = &edits {
                Grip { entry, on_grip: edits.on_grip }
            }
            {body}
            if let Some(on_edit) = edits.as_ref().map(|edits| edits.on_edit) {
                button {
                    class: "dots3",
                    aria_label: "Change it in the set",
                    "data-set-edit": "{entry.0}",
                    onclick: move |_| on_edit.call(entry),
                    Icon { name: I::More, size: 18 }
                }
            }
        }
        if row.segue {
            div { class: "segue",
                Icon { name: I::ChevDown, size: 12, w: 2.2 }
                "Segue"
            }
        }
    }
}

/// A song's key and arrangement in the set, each pressed to change it.
#[component]
fn Plays(entry: EntryId, set: SetlistId, played: Played, cur: Option<String>) -> Element {
    let sheets = use_sheets();
    let moved = played.key.zip(played.own_key).map_or(0, |(key, own)| semitones(own, key));
    let (keyed, arranged, shown) = (set.clone(), set, cur.clone());
    rsx! {
        button {
            class: "ln-chip",
            "data-set-press": "key-{entry.0}",
            onclick: move |_| sheets.open(Sheet::Key(keyed.clone(), entry, shown.clone())),
            KeyChip { cur: played.key.map(key_name).or(cur), moved }
        }
        if !played.arrangements.is_empty() || played.arrangement.is_some() {
            button {
                class: if played.arrangement.is_none() { "arrsm none" } else { "arrsm" },
                aria_label: "Arrangement",
                "data-set-press": "arrangement-{entry.0}",
                onclick: move |_| sheets.open(Sheet::Arrangement(arranged.clone(), entry)),
                Icon { name: I::Branch, size: 11, w: 2.4 }
                if let Some(name) = &played.arrangement {
                    "{name}"
                }
            }
        }
    }
}

/// A key's hue by its name, minor or major.
pub(crate) fn song_hue(key: &str) -> u32 {
    look::hue(key.trim_end_matches('m')).unwrap_or(0)
}

/// The key: big in its colour; `moved`, how far from the song's own.
#[component]
pub fn KeyChip(cur: Option<String>, #[props(default)] moved: i32) -> Element {
    let Some(cur) = cur else {
        return rsx! {
            span { class: "key2 nokey", aria_label: "No key set",
                b { "Key" }
            }
        };
    };
    rsx! {
        span { class: if moved == 0 { "key2" } else { "key2 moved" }, style: "--h:{song_hue(&cur)}", "data-key-moved": moved, aria_label: "Key {cur}",
            b { "{cur}" }
            if moved != 0 {
                small { "{sign(moved)}" }
            }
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
