//! The planning pages on screen: Home's sets, a setlist's running order
//! (Coordinate), its lineup, and the people. Each press goes out as a
//! [`SetlistAction`] through `on_action`; what the page shows comes back in
//! its props once the store has applied it.

use dioxus::prelude::*;
use setlist::{EntryId, Setlist, SetlistAction, SetlistId, Setlists};
use song::Library;

use crate::icons::{Icon, IconName};
use crate::model::{self, Card, OpenIn, Row, RowKind};

/// Home: the sets coming up and those before, and a new one.
#[component]
pub fn Home(
    coming: Vec<Card>,
    past: Vec<Card>,
    /// Whether a new set can be saved (signed in).
    writes: bool,
    on_open: EventHandler<SetlistId>,
    /// A new set: its name, date and start, as typed.
    on_create: EventHandler<(String, String, String)>,
) -> Element {
    let mut making = use_signal(|| false);
    let mut name = use_signal(String::new);
    let mut date = use_signal(String::new);
    let mut starts = use_signal(String::new);
    rsx! {
        section { class: "fts-page", "data-fts-home": "",
            header { class: "fts-head",
                div {
                    h1 { "Coming up" }
                    p { class: "fts-sub", "Plan the set, then send it to the band." }
                }
                if writes {
                    button { class: "fts-btn fts-primary", "data-fts-new-set": "", onclick: move |_| making.set(!making()),
                        Icon { name: IconName::Plus }
                        "New setlist"
                    }
                }
            }
            if making() {
                form { class: "fts-new", "data-fts-new-form": "",
                    onsubmit: move |event| {
                        event.prevent_default();
                        if !name.peek().trim().is_empty() {
                            on_create.call((name(), date(), starts()));
                            making.set(false);
                            name.set(String::new());
                        }
                    },
                    label { class: "fts-field fts-grow",
                        span { "Name" }
                        input { r#type: "text", placeholder: "Sunday morning", required: true, value: "{name}", oninput: move |e| name.set(e.value()), autofocus: true }
                    }
                    label { class: "fts-field",
                        span { "Date" }
                        input { r#type: "date", value: "{date}", oninput: move |e| date.set(e.value()) }
                    }
                    label { class: "fts-field",
                        span { "Starts" }
                        input { r#type: "time", value: "{starts}", oninput: move |e| starts.set(e.value()) }
                    }
                    div { class: "fts-new-go",
                        button { class: "fts-btn fts-primary", r#type: "submit", "Create" }
                        button { class: "fts-btn fts-quiet", r#type: "button", onclick: move |_| making.set(false), "Cancel" }
                    }
                }
            }
            if coming.is_empty() {
                div { class: "fts-empty",
                    p { class: "fts-empty-title", "Nothing planned yet" }
                    p { "A setlist holds the songs in order, the keys, who plays what and the notes. Make one, then send each musician their charts with one link." }
                }
            }
            ol { class: "fts-sets",
                for card in coming {
                    SetCard { key: "{card.id.0}", card: card.clone(), on_open }
                }
            }
            if !past.is_empty() {
                details { class: "fts-past",
                    summary { "Earlier · {past.len()}" }
                    ol { class: "fts-sets",
                        for card in past {
                            SetCard { key: "{card.id.0}", card: card.clone(), on_open }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SetCard(card: Card, on_open: EventHandler<SetlistId>) -> Element {
    let id = card.id.clone();
    let (day, month) = card.date.map_or((String::from("–"), String::new()), |date| {
        (date.day.to_string(), month_name(date.month).to_owned())
    });
    let when = card.starts.map(|t| format!("{:02}:{:02}", t.hour, t.minute)).unwrap_or_default();
    let songs = plural(card.songs, "song", "songs");
    let people = plural(card.people, "player", "players");
    rsx! {
        li {
            button { class: "fts-set", "data-fts-set": "{card.id.0}", onclick: move |_| on_open.call(id.clone()),
                span { class: "fts-date", span { class: "fts-day", "{day}" } span { class: "fts-month", "{month}" } }
                span { class: "fts-set-main",
                    span { class: "fts-set-name", "{card.name}" }
                    span { class: "fts-set-meta",
                        if !when.is_empty() { span { "{when}" } }
                        if !card.venue.is_empty() { span { "{card.venue}" } }
                        span { "{songs}" }
                        span { "{people}" }
                    }
                }
                if card.sent {
                    span { class: "fts-tag fts-ok", Icon { name: IconName::Check } "Sent" }
                }
                Icon { name: IconName::Chevron }
            }
        }
    }
}

/// Which page of a set shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetPage {
    #[default]
    Songs,
    Lineup,
    Send,
}

impl SetPage {
    pub const ALL: [SetPage; 3] = [SetPage::Songs, SetPage::Lineup, SetPage::Send];

    pub fn name(self) -> &'static str {
        match self {
            SetPage::Songs => "Songs",
            SetPage::Lineup => "Lineup",
            SetPage::Send => "Send",
        }
    }

    /// Its last path segment (`/setlists/<id>/lineup`).
    pub fn segment(self) -> &'static str {
        match self {
            SetPage::Songs => "",
            SetPage::Lineup => "lineup",
            SetPage::Send => "send",
        }
    }

    pub fn from_segment(segment: &str) -> SetPage {
        match segment {
            "lineup" | "teams" => SetPage::Lineup,
            "send" | "share" => SetPage::Send,
            _ => SetPage::Songs,
        }
    }
}

/// A set's date, start and venue, as its header says them ("14 June
/// 2026 · 19:30 · The Hall").
pub fn facts(setlist: &Setlist) -> String {
    let details = &setlist.details;
    let mut facts = Vec::new();
    if let Some(date) = details.date {
        facts.push(format!("{} {} {}", date.day, month_name(date.month), date.year));
    }
    if let Some(t) = details.starts {
        facts.push(format!("{:02}:{:02}", t.hour, t.minute));
    }
    if !details.venue.is_empty() {
        facts.push(details.venue.clone());
    }
    facts.join(" · ")
}

/// A set's header: its name and facts, its pages, and the other apps it
/// opens in.
#[component]
pub fn SetHeader(
    setlist: Setlist,
    page: SetPage,
    open_links: Vec<(OpenIn, String)>,
    on_page: EventHandler<SetPage>,
    on_back: EventHandler<()>,
) -> Element {
    let facts = facts(&setlist);
    rsx! {
        header { class: "fts-sethead",
            button { class: "fts-back", "aria-label": "All setlists", onclick: move |_| on_back.call(()), Icon { name: IconName::Back } }
            div { class: "fts-sethead-main",
                h1 { "{setlist.name}" }
                if !facts.is_empty() { p { class: "fts-sub", "{facts}" } }
            }
            details { class: "fts-openin", "data-fts-open-in": "",
                summary { class: "fts-btn", "Open in…" }
                div { class: "fts-menu", role: "menu",
                    for (app, href) in open_links {
                        a { role: "menuitem", href: "{href}", target: "_blank", rel: "noopener", "data-fts-open": "{app.name()}",
                            span { class: "fts-menu-name", "{app.name()}" }
                            span { class: "fts-menu-does", "{app.does()}" }
                        }
                    }
                }
            }
        }
        nav { class: "fts-tabs", "aria-label": "This setlist",
            for p in SetPage::ALL {
                button {
                    class: "fts-tab",
                    "aria-current": if p == page { "page" } else { "false" },
                    "data-fts-tab": "{p.name()}",
                    onclick: move |_| on_page.call(p),
                    "{p.name()}"
                }
            }
        }
    }
}

/// The running order: songs, keys, tempo, notes, segues; adding, moving,
/// removing; playing one.
#[component]
pub fn Coordinate(
    setlist: Setlist,
    setlists: Setlists,
    library: Library,
    writes: bool,
    on_action: EventHandler<SetlistAction>,
    on_play: EventHandler<EntryId>,
) -> Element {
    let rows = model::rows(&setlist, &library, &setlists);
    let mut adding = use_signal(|| false);
    let mut query = use_signal(String::new);
    let said = use_signal(|| None::<String>);
    let found: Vec<(song::SongId, String, String, String)> = if adding() {
        model::search(&library, &query())
            .into_iter()
            .take(30)
            .map(|placed| {
                (
                    placed.song.id.clone(),
                    placed.song.title.clone(),
                    placed.song.artist.clone().unwrap_or_default(),
                    placed.song.key.map(model::key_name).unwrap_or_default(),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let total = rows.iter().filter(|row| row.what == RowKind::Song).count();
    rsx! {
        section { class: "fts-page", "data-fts-coordinate": "",
            if let Some(why) = said() {
                p { class: "fts-said", role: "alert", "{why}" }
            }
            if rows.is_empty() {
                div { class: "fts-empty",
                    p { class: "fts-empty-title", "No songs yet" }
                    p { "Add songs from the library, set each one's key, and mark where one rolls into the next." }
                }
            }
            ol { class: "fts-order",
                for row in rows {
                    OrderRow { key: "{row.entry.0}", row: row.clone(), setlist: setlist.clone(), writes, on_action, on_play, said }
                }
            }
            if writes {
                if adding() {
                    div { class: "fts-picker", "data-fts-picker": "",
                        div { class: "fts-picker-head",
                            Icon { name: IconName::Search }
                            input { r#type: "search", placeholder: "Find a song by title or artist", value: "{query}", autofocus: true, oninput: move |e| query.set(e.value()), "aria-label": "Find a song" }
                            button { class: "fts-btn fts-quiet", onclick: move |_| adding.set(false), "Done" }
                        }
                        if found.is_empty() {
                            p { class: "fts-picker-none", "No song in the library matches." }
                        }
                        ul { class: "fts-picker-list",
                            for (id, title, artist, key) in found {
                                li {
                                    button {
                                        class: "fts-pick",
                                        "data-fts-pick": "{id.0}",
                                        onclick: {
                                            let (setlist, library) = (setlist.clone(), library.clone());
                                            move |_| {
                                                if let Some(placed) = library.get(&id) {
                                                    on_action.call(model::add_song(&setlist, placed));
                                                }
                                            }
                                        },
                                        span { class: "fts-pick-title", "{title}" }
                                        span { class: "fts-pick-artist", "{artist}" }
                                        span { class: "fts-key", "{key}" }
                                        Icon { name: IconName::Plus }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    button { class: "fts-btn fts-add", "data-fts-add-song": "", onclick: move |_| adding.set(true),
                        Icon { name: IconName::Plus }
                        "Add a song"
                    }
                }
            }
            p { class: "fts-foot", "{plural(total, \"song\", \"songs\")}" }
        }
    }
}

#[component]
fn OrderRow(
    row: Row,
    setlist: Setlist,
    writes: bool,
    on_action: EventHandler<SetlistAction>,
    on_play: EventHandler<EntryId>,
    said: Signal<Option<String>>,
) -> Element {
    let entry = row.entry;
    let mut key_text = use_signal(|| row.key.clone());
    let mut notes_text = use_signal(|| row.notes.clone());
    // What the store says wins over what was typed once that changes, and not
    // when something else of the row does.
    let (key, notes) = (row.key.clone(), row.notes.clone());
    use_effect(use_reactive!(|key| key_text.set(key)));
    use_effect(use_reactive!(|notes| notes_text.set(notes)));
    let mut said = said;
    if row.what != RowKind::Song {
        return rsx! {
            li { class: if row.what == RowKind::Section { "fts-row fts-section" } else { "fts-row fts-item" },
                span { class: "fts-row-title", "{row.title}" }
                if writes {
                    RowTools { entry, setlist: setlist.clone(), on_action }
                }
            }
        };
    }
    let number = row.number.unwrap_or(0);
    let tempo = row.tempo.map(|t| format!("{} bpm", t.round())).unwrap_or_default();
    rsx! {
        li { class: "fts-row", "data-fts-row": "{entry.0}",
            span { class: "fts-num", "{number}" }
            div { class: "fts-row-main",
                div { class: "fts-row-top",
                    span { class: "fts-row-title", "{row.title}" }
                    if !row.here { span { class: "fts-tag fts-warn", "Not in the library" } }
                }
                div { class: "fts-row-meta",
                    if !row.detail.is_empty() { span { "{row.detail}" } }
                    if !tempo.is_empty() { span { "{tempo}" } }
                    if let Some(arrangement) = &row.arrangement { span { "{arrangement}" } }
                    if let Some(from) = &row.from_key { span { "from {from}" } }
                }
                if !row.players.is_empty() {
                    div { class: "fts-row-players",
                        for player in row.players.iter() { span { "{player}" } }
                    }
                }
                if writes {
                    input {
                        class: "fts-notes",
                        r#type: "text",
                        placeholder: "Notes for the band",
                        "aria-label": "Notes on {row.title}",
                        value: "{notes_text}",
                        oninput: move |e| notes_text.set(e.value()),
                        onchange: {
                            let setlist = setlist.clone();
                            move |e: FormEvent| {
                                if let Some(action) = model::set_notes(&setlist, entry, &e.value()) {
                                    on_action.call(action);
                                }
                            }
                        },
                    }
                } else if !row.notes.is_empty() {
                    p { class: "fts-row-notes", "{row.notes}" }
                }
            }
            div { class: "fts-row-side",
                if writes {
                    input {
                        class: "fts-key fts-key-in",
                        r#type: "text",
                        size: 4,
                        "aria-label": "Key of {row.title}",
                        placeholder: "Key",
                        value: "{key_text}",
                        oninput: move |e| key_text.set(e.value()),
                        onchange: {
                            let setlist = setlist.clone();
                            move |e: FormEvent| match model::set_key(&setlist, entry, &e.value()) {
                                Ok(Some(action)) => {
                                    said.set(None);
                                    on_action.call(action);
                                }
                                Ok(None) => said.set(None),
                                Err(why) => said.set(Some(why.to_string())),
                            }
                        },
                    }
                } else {
                    span { class: "fts-key", "{row.key}" }
                }
                button { class: "fts-icon-btn fts-play", "aria-label": "Play {row.title}", "data-fts-play": "{entry.0}", onclick: move |_| on_play.call(entry), Icon { name: IconName::Play } }
                if writes {
                    button {
                        class: if row.segue { "fts-icon-btn fts-segue on" } else { "fts-icon-btn fts-segue" },
                        "aria-pressed": "{row.segue}",
                        title: if row.segue { "Rolls into the next song" } else { "Stops after this song" },
                        "aria-label": "Segue into the next song",
                        onclick: {
                            let setlist = setlist.clone();
                            move |_| {
                                if let Some(action) = model::toggle_segue(&setlist, entry) {
                                    on_action.call(action);
                                }
                            }
                        },
                        Icon { name: IconName::Segue }
                    }
                    RowTools { entry, setlist: setlist.clone(), on_action }
                }
            }
        }
    }
}

#[component]
fn RowTools(entry: EntryId, setlist: Setlist, on_action: EventHandler<SetlistAction>) -> Element {
    let up = model::move_by(&setlist, entry, -1);
    let down = model::move_by(&setlist, entry, 1);
    let remove = SetlistAction::RemoveEntry {
        setlist: setlist.id.clone(),
        entry,
    };
    rsx! {
        span { class: "fts-tools",
            button { class: "fts-icon-btn", "aria-label": "Move up", disabled: up.is_none(), onclick: move |_| { if let Some(action) = up.clone() { on_action.call(action) } }, Icon { name: IconName::Up } }
            button { class: "fts-icon-btn", "aria-label": "Move down", disabled: down.is_none(), onclick: move |_| { if let Some(action) = down.clone() { on_action.call(action) } }, Icon { name: IconName::Down } }
            button { class: "fts-icon-btn fts-danger", "aria-label": "Remove from the set", onclick: move |_| on_action.call(remove.clone()), Icon { name: IconName::Remove } }
        }
    }
}

/// Who plays what: each position, its holder, adding and removing.
#[component]
pub fn LineupPage(setlist: Setlist, setlists: Setlists, writes: bool, on_action: EventHandler<SetlistAction>) -> Element {
    let lineup = setlist.details.lineup.clone();
    let people: Vec<(String, String)> = setlists.people().map(|p| (p.key.0.clone(), p.name.clone())).collect();
    let seats = people::seats();
    let mut seat = use_signal(|| String::from("vocals"));
    let mut person = use_signal(String::new);
    let mut new_name = use_signal(String::new);
    let name_of = |key: &str| {
        people
            .iter()
            .find(|(k, _)| k == key)
            .map_or_else(|| key.to_owned(), |(_, name)| name.clone())
    };
    rsx! {
        section { class: "fts-page", "data-fts-lineup": "",
            if lineup.positions.is_empty() {
                div { class: "fts-empty",
                    p { class: "fts-empty-title", "Nobody's on this set yet" }
                    p { "Give each seat its player. Each one is sent their own part and charts." }
                }
            }
            ul { class: "fts-lineup",
                for (at, position) in lineup.positions.iter().enumerate() {
                    li { class: "fts-pos", key: "{at}",
                        span { class: "fts-pos-seat", "{position.name()}" }
                        span { class: "fts-pos-who",
                            {position.holders.iter().map(|h| name_of(&h.person.0)).collect::<Vec<_>>().join(" → ")}
                        }
                        if !position.songs.is_empty() {
                            span { class: "fts-tag", "{plural(position.songs.len(), \"song\", \"songs\")} only" }
                        }
                        if writes {
                            button {
                                class: "fts-icon-btn fts-danger",
                                "aria-label": "Remove {position.name()}",
                                onclick: {
                                    let setlist = setlist.clone();
                                    move |_| {
                                        let next = model::remove_position(&setlist.details.lineup, at);
                                        if let Some(action) = model::set_lineup(&setlist, next) {
                                            on_action.call(action);
                                        }
                                    }
                                },
                                Icon { name: IconName::Remove }
                            }
                        }
                    }
                }
            }
            if writes {
                form { class: "fts-new", "data-fts-add-position": "",
                    onsubmit: {
                        let setlist = setlist.clone();
                        let setlists = setlists.clone();
                        move |event: FormEvent| {
                            event.prevent_default();
                            // A new name is a new person in the roster first.
                            let typed = new_name.peek().trim().to_owned();
                            let key = if person.peek().is_empty() && !typed.is_empty() {
                                let Some(action) = model::add_person(&setlists, &typed, &[seat.peek().as_str()]) else { return };
                                let SetlistAction::PutPerson { person: ref made } = action else { return };
                                let key = made.key.0.clone();
                                on_action.call(action);
                                key
                            } else {
                                person.peek().clone()
                            };
                            if key.is_empty() {
                                return;
                            }
                            let next = model::add_position(&setlist.details.lineup, &seat.peek(), &key);
                            if let Some(action) = model::set_lineup(&setlist, next) {
                                on_action.call(action);
                            }
                            new_name.set(String::new());
                        }
                    },
                    label { class: "fts-field",
                        span { "Seat" }
                        select { value: "{seat}", onchange: move |e| seat.set(e.value()),
                            for s in seats.iter() {
                                option { value: "{s.id.0}", selected: s.id.0 == seat(), "{s.name}" }
                            }
                        }
                    }
                    label { class: "fts-field fts-grow",
                        span { "Player" }
                        select { value: "{person}", onchange: move |e| person.set(e.value()),
                            option { value: "", "Someone new…" }
                            for (key, name) in people.iter() {
                                option { value: "{key}", selected: *key == person(), "{name}" }
                            }
                        }
                    }
                    if person().is_empty() {
                        label { class: "fts-field fts-grow",
                            span { "Their name" }
                            input { r#type: "text", placeholder: "Name", value: "{new_name}", oninput: move |e| new_name.set(e.value()) }
                        }
                    }
                    div { class: "fts-new-go",
                        button { class: "fts-btn fts-primary", r#type: "submit", Icon { name: IconName::Plus } "Add to lineup" }
                    }
                }
            }
        }
    }
}

/// `n` of a thing, in words.
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A month's short name.
pub fn month_name(month: u8) -> &'static str {
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    NAMES.get(usize::from(month.saturating_sub(1))).copied().unwrap_or("")
}
