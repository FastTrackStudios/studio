//! The sheets that change a set: a new one, its details, adding songs and
//! items, an entry, a song's key and arrangement. Old Studio's
//! `apps/studio/src/set_sheets.rs` and `pages/set.rs`'s `EntryEditor`
//! (6985ad98f), markup and classes kept; what each sent to a live Drive
//! document is a [`SetlistAction`](setlist::SetlistAction) here.
//!
//! Not here, for want of an action: renaming a section or an item and its
//! minutes, and "Pad under" and "Count off" into the next. The band,
//! sharing, printing and rehearsals are old Studio's still.

use dioxus::prelude::*;
use launcher_model::editing::{self, NewSet, Played, key_name, semitones};
use launcher_model::kind_words;
use setlist::{Date, EntryId, EventId, ItemKind, Kind, Piece, SetlistAction, SetlistId, Transition};

use crate::editing::{Charts, Editing, Sheet, Sheets, use_editing, use_sheets};
use crate::icons::{I, Icon};
use crate::look::{self, FIFTHS};
use crate::pages::set::{item_icon, song_hue};

/// A day's field: the browser's own picker, and plain text in a window
/// (Blitz draws no date field).
const DAY: &str = if cfg!(target_arch = "wasm32") { "date" } else { "text" };

const KINDS: [Kind; 5] = [Kind::Service, Kind::Rehearsal, Kind::Show, Kind::Studio, Kind::Template];

/// The sheet up, over the page it was opened from.
#[component]
pub fn SetSheets(today: Option<Date>) -> Element {
    let sheets = use_sheets();
    let Some(editing) = use_editing() else { return VNode::empty() };
    let Sheets(up) = sheets;
    let Some(sheet) = up() else { return VNode::empty() };
    let (label, shown) = match sheet {
        Sheet::New { event, date } => ("New set", rsx! { NewSetSheet { editing, sheets, event, date, today } }),
        Sheet::Details(set) => ("The set", rsx! { SetInfoSheet { editing, sheets, set } }),
        Sheet::AddSongs(set) => ("Add to the set", rsx! { AddSongs { editing, sheets, set } }),
        Sheet::Entry(set, entry, shown) => ("In the set", rsx! { EntryEditor { editing, set, entry, shown } }),
        Sheet::Key(set, entry, shown) => ("Key", rsx! { KeySheet { editing, sheets, set, entry, shown } }),
        Sheet::Arrangement(set, entry) => ("Arrangement", rsx! { ArrSheet { editing, sheets, set, entry } }),
    };
    rsx! {
        div { class: "scrim ln-scrim", "data-set-sheet-out": "", onclick: move |_| sheets.close() }
        div { class: "bsheet ln-sheet ln-setsheet", role: "dialog", aria_label: label, "data-set-sheet": label,
            div { class: "grab" }
            {shown}
        }
    }
}

/// What a field takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Takes {
    #[default]
    Words,
    Day,
    Time,
    Count,
}

impl Takes {
    /// `text` as it's kept; none when it can't be read as what this takes.
    fn tidy(self, text: &str) -> Option<String> {
        if text.trim().is_empty() || self == Takes::Words {
            return Some(text.to_owned());
        }
        match self {
            Takes::Words => None,
            Takes::Day => editing::parse_date(text).map(|day| editing::date_text(Some(day))),
            Takes::Time => editing::parse_time(text).map(|time| editing::time_text(Some(time))),
            Takes::Count => text.trim().parse::<u32>().ok().map(|count| count.to_string()),
        }
    }
}

/// What's typed in a field, and keeping it: once, when the field is left
/// (another pressed, Enter, or its sheet closed), if it changed. What
/// can't be read as what it `takes` goes back to what's kept.
fn use_typed(value: &str, takes: Takes, on_done: EventHandler<String>) -> (Signal<String>, Callback<()>) {
    let mut text = use_signal(|| value.to_owned());
    let mut kept = use_signal(|| value.to_owned());
    let value = value.to_owned();
    use_effect(use_reactive!(|value| {
        // Changed elsewhere: shown, unless something else is typed here.
        if *kept.peek() != value {
            if *text.peek() == *kept.peek() {
                text.set(value.clone());
            }
            kept.set(value);
        }
    }));
    let done = use_callback(move |()| {
        let typed = text.peek().clone();
        let now = takes.tidy(&typed).unwrap_or_else(|| kept.peek().clone());
        if now != typed {
            text.set(now.clone());
        }
        if now != *kept.peek() {
            kept.set(now.clone());
            on_done.call(now);
        }
    });
    use_drop(move || done.call(()));
    (text, done)
}

/// Whether `event` is Enter.
fn entered(event: &KeyboardEvent) -> bool {
    event.key().to_string() == "Enter"
}

/// A named field of a sheet.
#[component]
fn Field(
    label: &'static str,
    value: String,
    #[props(default)] placeholder: String,
    #[props(default = "text")] kind: &'static str,
    #[props(default)] takes: Takes,
    on_done: EventHandler<String>,
) -> Element {
    let (mut text, done) = use_typed(&value, takes, on_done);
    rsx! {
        label { class: "fieldrow", onclick: move |event| event.stop_propagation(),
            span { "{label}" }
            input {
                r#type: kind,
                "data-set-field": label,
                value: "{text}",
                placeholder: "{placeholder}",
                oninput: move |event| text.set(event.value()),
                onblur: move |_| done.call(()),
                onkeydown: move |event| {
                    if entered(&event) {
                        done.call(());
                    }
                },
            }
        }
    }
}

/// Notes, as many lines as they are.
#[component]
fn Notes(value: String, on_done: EventHandler<String>) -> Element {
    let (mut text, done) = use_typed(&value, Takes::Words, on_done);
    rsx! {
        div { class: "fsec", "Notes" }
        textarea {
            class: "ednotes",
            onclick: move |event| event.stop_propagation(),
            rows: "3",
            aria_label: "Notes",
            "data-set-field": "Notes",
            value: "{text}",
            oninput: move |event| text.set(event.value()),
            onblur: move |_| done.call(()),
        }
    }
}

/// One of a few, each a button.
#[component]
fn Choice(on: bool, name: String, on_pick: EventHandler<()>, children: Element) -> Element {
    rsx! {
        button {
            class: "fopt",
            aria_pressed: if on { "true" } else { "false" },
            "data-set-choice": "{name}",
            onclick: move |_| on_pick.call(()),
            {children}
        }
    }
}

/// How far a key is from the song's own: "+3", "−2".
pub(crate) fn sign(steps: i32) -> String {
    format!("{}{}", if steps > 0 { "+" } else { "−" }, steps.abs())
}

/// The twelve keys round the circle; the song's own marked, each saying
/// how far it is from it. `shown`: its key as its chart says it.
#[component]
fn KeyPick(played: Played, shown: Option<String>, small: bool, on_pick: EventHandler<&'static str>) -> Element {
    let own = played.own_key;
    let minor = editing::is_minor(&played, shown.as_deref());
    rsx! {
        div { class: if small { "keypick small" } else { "keypick" },
            for k in FIFTHS {
                {
                    let root = song_key::Key::parse_root(k).map_or(0, |(root, _)| root);
                    let mut class = String::from("kp");
                    if played.key.is_some_and(|key| key.root == root) {
                        class.push_str(" on");
                    }
                    let steps = own.map(|own| semitones(own, song_key::Key { root, ..own }));
                    if steps == Some(0) {
                        class.push_str(" orig");
                    }
                    rsx! {
                        button {
                            key: "{k}",
                            class: "{class}",
                            style: "--h:{look::hue(k).unwrap_or(0)}",
                            "data-set-key": k,
                            onclick: move |_| on_pick.call(k),
                            b {
                                "{k}"
                                if minor { "m" }
                            }
                            if let Some(steps) = steps && !small {
                                small {
                                    if steps == 0 { "Its own" } else { "{sign(steps)}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The entry as its set plays it, and its title; none once it's taken out.
fn entry_of(editing: Editing, set: &SetlistId, entry: EntryId) -> Option<(setlist::Setlist, setlist::Entry, Played)> {
    let shelf = editing.shelf.read();
    let set = shelf.setlists.get(set)?.clone();
    let entry = set.entry(entry)?.clone();
    let played = editing::played(&shelf.library, &entry);
    Some((set, entry, played))
}

/// A song's key in a set.
#[component]
fn KeySheet(editing: Editing, sheets: Sheets, set: SetlistId, entry: EntryId, shown: Option<String>) -> Element {
    let Some((set, now, played)) = entry_of(editing, &set, entry) else {
        return VNode::empty();
    };
    let title = now.piece.title();
    let name = played.key.map(key_name).unwrap_or_default();
    let moved = matches!(&now.piece, Piece::Song { key: Some(_), .. });
    let said = shown.clone();
    let pick = move |root: Option<&'static str>| {
        editing.change(|shelf| editing::in_key(&set, &shelf.library, entry, root, said.as_deref()));
        sheets.close();
    };
    let back = pick.clone();
    rsx! {
        div { class: "bhead",
            b { if name.is_empty() { "{title}" } else { "{name} · {title}" } }
            if let Some(own) = played.own_key {
                span { class: "bsub", "The song's own: {key_name(own)}" }
            }
        }
        KeyPick { played, shown, small: false, on_pick: move |root| pick(Some(root)) }
        if moved {
            button {
                class: "secondary wide",
                style: "margin-top:14px",
                "data-set-press": "own-key",
                onclick: move |_| back(None),
                "Back to the song's own key"
            }
        }
    }
}

/// `entry` played as arrangement `name`; none: as recorded.
fn arranged(set: &SetlistId, entry: EntryId, name: Option<String>) -> SetlistAction {
    SetlistAction::SetEntryArrangement {
        setlist: set.clone(),
        entry,
        arrangement: name,
    }
}

/// As recorded, then the song's arrangements: what each is called, and what
/// it is in the set.
fn arrangements(played: &Played) -> Vec<(String, Option<String>)> {
    std::iter::once((look::AS_RECORDED.to_owned(), None))
        .chain(played.arrangements.iter().map(|name| (name.clone(), Some(name.clone()))))
        .collect()
}

/// A song's arrangement in a set: as recorded, or one the song has.
#[component]
fn ArrSheet(editing: Editing, sheets: Sheets, set: SetlistId, entry: EntryId) -> Element {
    let Some((_, now, played)) = entry_of(editing, &set, entry) else {
        return VNode::empty();
    };
    rsx! {
        div { class: "bhead",
            b { "{now.piece.title()}" }
            span { class: "bsub", "Arrangement" }
        }
        for (label , name) in arrangements(&played) {
            {
                let on = name == played.arrangement;
                let set = set.clone();
                rsx! {
                    button {
                        key: "{label}",
                        class: "mi big",
                        "data-set-choice": "{label}",
                        onclick: move |_| {
                            editing.act(arranged(&set, entry, name.clone()));
                            sheets.close();
                        },
                        span { class: "ic", Icon { name: I::Branch, size: 18 } }
                        span { class: "mid", span { class: "t1", "{label}" } }
                        if on {
                            span { class: "ck", Icon { name: I::Check, size: 17, w: 2.2 } }
                        }
                    }
                }
            }
        }
    }
}

/// Add songs from the library, a section, or an item that is not a song.
#[component]
fn AddSongs(editing: Editing, sheets: Sheets, set: SetlistId) -> Element {
    let mut query = use_signal(String::new);
    let mut item = use_signal(|| None::<ItemKind>);
    let mut name = use_signal(String::new);
    let shelf = editing.shelf.read();
    let Some(now) = shelf.setlists.get(&set).cloned() else {
        return VNode::empty();
    };
    let found: Vec<song::Placed> = editing::search(&shelf.library, &query.read(), 8, 30).into_iter().cloned().collect();
    let charts = use_hook(try_consume_context::<Charts>);
    // Being made a song: not asked for twice.
    let mut asked = use_signal(Vec::<String>::new);
    let mut loose = charts.map(|charts| charts.found(&shelf.library, &query.read())).unwrap_or_default();
    loose.retain(|chart| !asked.read().contains(&chart.key));
    let into = now.clone();
    let mut add_else = move || {
        editing.act(editing::add_else(&into, *item.peek(), &name.peek()));
        name.set(String::new());
    };
    let mut entered_else = add_else.clone();
    rsx! {
        div { class: "bhead",
            b { "Add to {now.name}" }
            button { "data-set-press": "done", onclick: move |_| sheets.close(), "Done" }
        }
        label { class: "search lib", onclick: move |event| event.stop_propagation(),
            Icon { name: I::Search, size: 16 }
            input {
                r#type: "search",
                placeholder: "Search the library",
                aria_label: "Search the library",
                "data-set-field": "search",
                value: "{query}",
                oninput: move |event| query.set(event.value()),
            }
        }
        if found.is_empty() && loose.is_empty() {
            div { class: "s1",
                if query.read().trim().is_empty() { "No songs in the library yet." } else { "Nothing called “{query}”." }
            }
        }
        for placed in found {
            {
                let song = placed.song;
                let added = editing::times_in(&now, &song.id) > 0;
                let key = song.key.map(key_name);
                let artist = song.artist.clone().unwrap_or_default();
                let (into, adding) = (now.clone(), song.clone());
                rsx! {
                    button {
                        key: "{song.id}",
                        class: "mi big addsong",
                        "data-set-add": "{song.id}",
                        "data-in-set": if added { "yes" } else { "" },
                        onclick: move |_| editing.act(editing::add_song(&into, &adding)),
                        span { class: "ic",
                            Icon { name: if added { I::Check } else { I::Plus }, size: 18, w: if added { 2.4 } else { 1.8 } }
                        }
                        span { class: "mid",
                            span { class: "t1", "{song.title}" }
                            span { class: "s1",
                                "{artist}"
                                if added && !artist.is_empty() { " · " }
                                if added { "in the set" }
                            }
                        }
                        if let Some(key) = key {
                            span { class: "kc", style: "--h:{song_hue(&key)}", "{key}" }
                        }
                    }
                }
            }
        }
        if let Some(charts) = charts.filter(|_| !loose.is_empty()) {
            div { class: "fsec", "Charts" }
            for chart in loose {
                button {
                    key: "{chart.key}",
                    class: "mi big addsong",
                    "data-set-add-chart": "{chart.title}",
                    onclick: {
                        let (set, chart) = (set.clone(), chart.clone());
                        move |_| {
                            asked.write().push(chart.key.clone());
                            charts.add.call((set.clone(), chart.clone()));
                        }
                    },
                    span { class: "ic", Icon { name: I::Plus, size: 18 } }
                    span { class: "mid", span { class: "t1", "{chart.title}" } }
                }
            }
        }
        div { class: "fsec", "Something else" }
        div { class: "seg wrap",
            for kind in editing::ELSE {
                Choice {
                    key: "{editing::else_words(kind)}",
                    on: item() == kind,
                    name: editing::else_words(kind),
                    on_pick: move |()| item.set(kind),
                    Icon { name: item_icon(editing::else_words(kind)), size: 15 }
                    "{editing::else_words(kind)}"
                }
            }
        }
        div { class: "addrow",
            input {
                class: "edtitle",
                onclick: move |event| event.stop_propagation(),
                placeholder: "{editing::else_words(item())}: a name (optional)",
                aria_label: "Name",
                "data-set-field": "else",
                value: "{name}",
                oninput: move |event| name.set(event.value()),
                onkeydown: move |event| {
                    if entered(&event) {
                        entered_else();
                    }
                },
            }
            button { class: "primary", "data-set-press": "add-else", onclick: move |_| add_else(), "Add" }
        }
    }
}

/// A set's details: what it is, when and where, its notes; a copy of it,
/// and saving it as a template.
#[component]
fn SetInfoSheet(editing: Editing, sheets: Sheets, set: SetlistId) -> Element {
    let Some(now) = editing.set(&set) else { return VNode::empty() };
    let details = now.details.clone();
    // Each field changes the details as they are when it's left.
    let id = set.clone();
    let put = use_callback(move |change: Put| {
        if let Some(now) = editing.set(&id) {
            editing.act(editing::details(&now, |details| change.apply(details)));
        }
    });
    let (copied, kept, named) = (now.clone(), now.clone(), now.clone());
    rsx! {
        div { class: "bhead",
            b { "The set" }
            button { "data-set-press": "done", onclick: move |_| sheets.close(), "Done" }
        }
        div { class: "settings",
            Field { label: "Title", value: now.name.clone(), on_done: move |name: String| editing.act(editing::rename(&named, &name)) }
            div { class: "seg wrap", style: "margin:8px 0",
                for kind in KINDS {
                    Choice { key: "{kind_words(kind)}", on: details.kind == kind, name: kind_words(kind), on_pick: move |()| put.call(Put::Kind(kind)), "{kind_words(kind)}" }
                }
            }
            if details.kind != Kind::Template {
                Field { label: "Date", kind: DAY, takes: Takes::Day, placeholder: "2026-12-24", value: editing::date_text(details.date), on_done: move |text| put.call(Put::Date(text)) }
            }
            Field { label: "Starts", placeholder: "10:30", takes: Takes::Time, value: editing::time_text(details.starts), on_done: move |text| put.call(Put::Starts(text)) }
            Field { label: "Band call", placeholder: "9:00", takes: Takes::Time, value: editing::time_text(details.call), on_done: move |text| put.call(Put::Call(text)) }
            Field { label: "Where", value: details.venue.clone(), on_done: move |text| put.call(Put::Where(text)) }
            Field { label: "Songs it wants", kind: "number", takes: Takes::Count, value: details.size.to_string(), on_done: move |text| put.call(Put::Size(text)) }
        }
        Notes { value: details.notes.clone(), on_done: move |text| put.call(Put::Notes(text)) }
        button {
            class: "secondary wide",
            style: "margin-top:12px",
            "data-set-press": "duplicate",
            onclick: move |_| {
                sheets.close();
                editing.make(|shelf| Some(editing::duplicate(&shelf.setlists, &copied)));
            },
            Icon { name: I::Plus, size: 16 }
            "Duplicate"
        }
        if details.kind != Kind::Template {
            button {
                class: "secondary wide",
                style: "margin-top:8px",
                "data-set-press": "template",
                onclick: move |_| {
                    sheets.close();
                    editing.make(|shelf| editing::template(&shelf.setlists, &kept));
                },
                Icon { name: I::Layers, size: 16 }
                "Save as a template"
            }
        }
    }
}

/// A field of a set's details, as typed. A day or time that doesn't read
/// changes nothing; an empty one is none.
#[derive(Debug, Clone, PartialEq)]
enum Put {
    Kind(Kind),
    Date(String),
    Starts(String),
    Call(String),
    Where(String),
    Size(String),
    Notes(String),
}

impl Put {
    fn apply(self, details: &mut setlist::Details) {
        fn read<T>(into: &mut Option<T>, text: &str, parse: impl Fn(&str) -> Option<T>) {
            let given = parse(text);
            if given.is_some() || text.trim().is_empty() {
                *into = given;
            }
        }
        match self {
            Put::Kind(kind) => details.kind = kind,
            Put::Date(text) => read(&mut details.date, &text, editing::parse_date),
            Put::Starts(text) => read(&mut details.starts, &text, editing::parse_time),
            Put::Call(text) => read(&mut details.call, &text, editing::parse_time),
            Put::Where(text) => details.venue = text.trim().to_owned(),
            Put::Size(text) => details.size = text.trim().parse().unwrap_or(details.size),
            Put::Notes(text) => details.notes = text,
        }
    }
}

/// A new set: what it is, for which recurring event's meeting or what
/// date, and what it starts from (nothing, last time's, a template).
#[component]
fn NewSetSheet(editing: Editing, sheets: Sheets, event: Option<EventId>, date: Option<Date>, today: Option<Date>) -> Element {
    let shelf = editing.shelf.read();
    let given = date;
    let asked = event.clone();
    let mut for_event = use_signal(|| event.clone());
    let mut kind = use_signal(|| Kind::Service);
    let mut title = use_signal(String::new);
    let mut day = use_signal(|| editing::date_text(given.or(today)));
    let mut from = use_signal(|| None::<SetlistId>);
    let recurring = editing::recurring(&shelf.setlists);
    let meets = for_event().and_then(|id| shelf.setlists.event(&id)).cloned();
    // A meeting's day: the one asked for, else its next without a set.
    let meeting = meets.as_ref().and_then(|event| {
        given
            .filter(|_| asked.as_ref() == Some(&event.id))
            .or_else(|| event.date)
            .or_else(|| editing::next_unplanned(&shelf.setlists, event, today?))
    });
    let last = meets
        .as_ref()
        .zip(meeting)
        .and_then(|(event, date)| editing::last_time(&shelf.setlists, &event.id, date));
    let templates: Vec<&setlist::Setlist> = shelf.setlists.setlists().filter(|set| set.details.kind == Kind::Template).collect();
    let new = NewSet {
        name: title(),
        kind: if meets.is_some() { Kind::Service } else { kind() },
        date: if meets.is_some() {
            meeting
        } else {
            editing::parse_date(&day.read())
        },
        event: meets.as_ref().map(|event| event.id.clone()),
        from: from(),
    };
    let ready = editing::make(&shelf.setlists, &new).is_some();
    // What it can start as a copy of: its icon, its name, a line.
    let starts: Vec<(I, SetlistId, String, String)> = last
        .into_iter()
        .map(|set| (I::Loop, set.id.clone(), format!("Last time's: {}", set.name), first_songs(set)))
        .chain(
            templates
                .into_iter()
                .map(|set| (I::Layers, set.id.clone(), set.name.clone(), crate::songs_words(set.songs().count()))),
        )
        .collect();
    rsx! {
        div { class: "bhead", b { "New set" } }
        if !recurring.is_empty() || meets.is_some() {
            div { class: "fsec", "For" }
            div { class: "seg wrap",
                Choice { on: meets.is_none(), name: "One date", on_pick: move |()| {
                    // Last time's was the event's: a template can still be started from.
                    if for_event.peek().is_some() {
                        from.set(None);
                    }
                    for_event.set(None);
                }, "One date" }
                for event in recurring {
                    {
                        let id = event.id.clone();
                        rsx! {
                            Choice {
                                key: "{event.id.0}",
                                on: for_event.read().as_ref() == Some(&event.id),
                                name: event.name.clone(),
                                on_pick: move |()| {
                                    for_event.set(Some(id.clone()));
                                    from.set(None);
                                },
                                "{event.name}"
                            }
                        }
                    }
                }
            }
        }
        if let Some(event) = &meets {
            div { class: "s1 newfor",
                "{event.name}"
                if let Some(date) = meeting { ", {launcher_model::day_words(date)}" }
                if !event.venue.is_empty() { " · {event.venue.shown()}" }
            }
        } else {
            div { class: "seg wrap", style: "margin-top:10px",
                for each in KINDS {
                    Choice { key: "{kind_words(each)}", on: kind() == each, name: kind_words(each), on_pick: move |()| kind.set(each), "{kind_words(each)}" }
                }
            }
            div { class: "settings",
                label { class: "fieldrow", onclick: move |event| event.stop_propagation(),
                    span { "Title" }
                    input {
                        value: "{title}",
                        "data-set-field": "Title",
                        placeholder: "Christmas Eve, a joint service, a recital",
                        oninput: move |event| title.set(event.value()),
                    }
                }
                if kind() != Kind::Template {
                    label { class: "fieldrow", onclick: move |event| event.stop_propagation(),
                        span { "Date" }
                        input {
                            r#type: DAY,
                            "data-set-field": "Date",
                            placeholder: "2026-12-24",
                            value: "{day}",
                            oninput: move |event| day.set(event.value()),
                        }
                    }
                }
            }
        }
        if !starts.is_empty() {
            div { class: "fsec", "Start from" }
            StartFrom { on: from.read().is_none(), icon: I::Plus, title: "Nothing", line: "", on_pick: move |()| from.set(None) }
            for (icon , id , title , line) in starts {
                StartFrom {
                    key: "{id.0}",
                    on: from.read().as_ref() == Some(&id),
                    icon,
                    title,
                    line,
                    on_pick: move |()| from.set(Some(id.clone())),
                }
            }
        }
        button {
            class: "primary wide",
            style: "margin-top:12px",
            "data-set-press": "make",
            disabled: !ready,
            onclick: move |_| {
                if ready {
                    sheets.close();
                    editing.make(|shelf| editing::make(&shelf.setlists, &new));
                }
            },
            "Make the set"
        }
    }
}

/// The day of `set` and its first songs.
fn first_songs(set: &setlist::Setlist) -> String {
    let songs: Vec<String> = set.songs().take(3).map(|entry| entry.piece.title()).collect();
    match set.details.date {
        Some(date) => format!("{} · {}", launcher_model::day_words(date), songs.join(", ")),
        None => songs.join(", "),
    }
}

#[component]
fn StartFrom(on: bool, icon: I, title: String, line: String, on_pick: EventHandler<()>) -> Element {
    rsx! {
        button { class: "mi big", "data-set-choice": "{title}", onclick: move |_| on_pick.call(()),
            span { class: "ic", Icon { name: icon, size: 18 } }
            span { class: "mid",
                span { class: "t1", "{title}" }
                if !line.is_empty() {
                    span { class: "s1", "{line}" }
                }
            }
            if on {
                span { class: "ck", Icon { name: I::Check, size: 17, w: 2.2 } }
            }
        }
    }
}

/// Everything about an entry: the inspector on a desktop, a sheet on a phone.
#[component]
pub fn EntryEditor(editing: Editing, set: SetlistId, entry: EntryId, shown: Option<String>) -> Element {
    let Some((now, e, played)) = entry_of(editing, &set, entry) else {
        return rsx! {
            div { class: "insp-empty", "It was taken out of the set." }
        };
    };
    let song = match &e.piece {
        Piece::Song {
            artist, key, song, title, ..
        } => {
            let own = editing
                .shelf
                .read()
                .library
                .get_or_titled(song, title)
                .and_then(|placed| placed.song.artist.clone());
            Some((artist.clone().or(own).unwrap_or_default(), key.is_some()))
        }
        Piece::Section { .. } | Piece::Item { .. } => None,
    };
    let kind = match &e.piece {
        Piece::Item { item, .. } => launcher_model::item_words(*item),
        Piece::Section { .. } | Piece::Song { .. } => "Section",
    };
    let section = matches!(e.piece, Piece::Section { .. });
    let at = now.entries.iter().position(|each| each.id == entry).unwrap_or_default();
    let last = at + 1 == now.entries.len();
    let (keyed, unkeyed, up, down) = (now.clone(), now.clone(), now.clone(), now.clone());
    let (paced, noted, next, out) = (set.clone(), set.clone(), set.clone(), set.clone());
    rsx! {
        div { class: "editor", "data-set-editor": "{entry.0}",
            div { class: "edhead",
                if let Some((artist, _)) = &song {
                    div { class: "mid",
                        b { "{e.piece.title()}" }
                        span { class: "s1", "{artist}" }
                    }
                } else {
                    span { class: "edkind",
                        Icon { name: item_icon(kind), size: 16 }
                        "{kind}"
                    }
                    div { class: "mid", b { "{e.piece.title()}" } }
                }
            }
            if let Some((_, own_key)) = song {
                div { class: "fsec",
                    "Key"
                    if let Some(own) = played.own_key {
                        small { " · the song's own {key_name(own)}" }
                    }
                }
                KeyPick {
                    played: played.clone(),
                    shown: shown.clone(),
                    small: true,
                    on_pick: move |root| editing.change(|shelf| editing::in_key(&keyed, &shelf.library, entry, Some(root), shown.as_deref())),
                }
                if own_key {
                    button {
                        class: "linkbtn",
                        "data-set-press": "own-key",
                        onclick: move |_| editing.change(|shelf| editing::in_key(&unkeyed, &shelf.library, entry, None, None)),
                        "Back to the song's own key"
                    }
                }
                if !played.arrangements.is_empty() || played.arrangement.is_some() {
                    div { class: "fsec", "Arrangement" }
                    div { class: "seg wrap",
                        for (label , name) in arrangements(&played) {
                            {
                                let (on, set) = (name == played.arrangement, set.clone());
                                rsx! {
                                    Choice { key: "{label}", on, name: label.clone(), on_pick: move |()| editing.act(arranged(&set, entry, name.clone())), "{label}" }
                                }
                            }
                        }
                    }
                }
                div { class: "edrow",
                    Tempo {
                        value: played.tempo,
                        on_done: move |tempo| editing.act(SetlistAction::SetEntryTempo { setlist: paced.clone(), entry, tempo }),
                    }
                }
            }
            if !section {
                Notes {
                    value: e.notes.clone(),
                    on_done: move |text| editing.act(SetlistAction::SetEntryNotes { setlist: noted.clone(), entry, notes: text }),
                }
                div { class: "fsec", "Into the next" }
                div { class: "seg wrap",
                    for (label , transition) in [("Stop", Transition::Stop), ("Segue", Transition::Segue)] {
                        {
                            let set = next.clone();
                            rsx! {
                                Choice {
                                    key: "{label}",
                                    on: e.transition == transition,
                                    name: label,
                                    on_pick: move |()| editing.act(SetlistAction::SetEntryTransition { setlist: set.clone(), entry, transition }),
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
            div { class: "edmove",
                button {
                    class: "secondary",
                    aria_label: "Move up",
                    "data-set-press": "up",
                    disabled: at == 0,
                    onclick: move |_| editing.act(editing::move_by(&up, entry, -1)),
                    Icon { name: I::ArrowUp, size: 16 }
                    "Up"
                }
                button {
                    class: "secondary",
                    aria_label: "Move down",
                    "data-set-press": "down",
                    disabled: last,
                    onclick: move |_| editing.act(editing::move_by(&down, entry, 1)),
                    span { style: "display:inline-flex;transform:rotate(180deg)",
                        Icon { name: I::ArrowUp, size: 16 }
                    }
                    "Down"
                }
                TakeOut { editing, set: out, entry }
            }
        }
    }
}

/// Out of the set, and its sheet with it.
#[component]
fn TakeOut(editing: Editing, set: SetlistId, entry: EntryId) -> Element {
    let sheets = use_sheets();
    rsx! {
        button {
            class: "secondary danger",
            "data-set-press": "take-out",
            onclick: move |_| {
                sheets.close();
                editing.act(SetlistAction::RemoveEntry { setlist: set.clone(), entry });
            },
            Icon { name: I::Trash, size: 16 }
            "Take out"
        }
    }
}

/// The tempo the set plays a song at; empty, the song's own.
#[component]
fn Tempo(value: Option<f64>, on_done: EventHandler<Option<f64>>) -> Element {
    let shown = value.map(|bpm| bpm.to_string()).unwrap_or_default();
    let (mut text, done) = use_typed(
        &shown,
        Takes::Words,
        EventHandler::new(move |text: String| {
            let bpm = text.trim().parse::<f64>().ok().filter(|bpm| (30.0..=300.0).contains(bpm));
            if bpm.is_some() || text.trim().is_empty() {
                on_done.call(bpm);
            }
        }),
    );
    rsx! {
        label { onclick: move |event| event.stop_propagation(),
            span { "Tempo" }
            input {
                r#type: "number",
                min: "30",
                max: "300",
                "data-set-field": "Tempo",
                value: "{text}",
                oninput: move |event| text.set(event.value()),
                onblur: move |_| done.call(()),
                onkeydown: move |event| {
                    if entered(&event) {
                        done.call(());
                    }
                },
            }
        }
    }
}
