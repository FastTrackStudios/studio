//! Sessions: every session in the library, found by a search, narrowed to
//! live or studio work or to one set, sorted by when it was saved, its
//! title or its artist. Studio records (an album, an EP) are a shelf above,
//! each with its tracks' stages. A desktop's list is a table (title,
//! artist, sets, key, length, saved); a phone's is two lines a session.

use dioxus::prelude::*;
use launcher_model::navigation::Place;
use launcher_model::{Press, RecordCard, SessionCard, length_words, stage_hue, when_words};
use setlist::Date;

use crate::editing::{AskSignIn, use_sign_in};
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

/// Kept above the song page so Back restores the filters and the selected row.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Browse {
    adding: Signal<bool>,
    devices: Signal<bool>,
    filtering: Signal<bool>,
    kind: Signal<Kind>,
    order: Signal<Order>,
    set: Signal<Option<String>>,
    search: Signal<String>,
    selected: Signal<String>,
    path: Signal<Vec<String>>,
    recent: Signal<bool>,
    scroll: Signal<f64>,
}

impl Browse {
    pub(crate) fn new() -> Self {
        Self {
            adding: Signal::new(false),
            devices: Signal::new(false),
            filtering: Signal::new(false),
            kind: Signal::new(Kind::All),
            order: Signal::new(Order::Recent),
            set: Signal::new(None),
            search: Signal::new(String::new()),
            selected: Signal::new(String::new()),
            path: Signal::new(Vec::new()),
            recent: Signal::new(false),
            scroll: Signal::new(0.),
        }
    }
}

/// The Sessions place. `today` dates the saves; `phone` lays it out for a phone.
#[component]
pub fn SessionsView(
    #[props(default)] embedded: bool,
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
    let others = try_use_context::<crate::OtherSessions>();
    let list = others.map(|other| (other.list)()).unwrap_or_default();
    let signed_out = use_sign_in();
    let Browse {
        mut adding,
        mut devices,
        mut filtering,
        mut kind,
        mut order,
        mut set,
        mut search,
        mut path,
        mut recent,
        mut scroll,
        ..
    } = use_hook(|| try_consume_context::<Browse>().unwrap_or_else(Browse::new));

    let compact = phone && embedded && try_consume_context::<PhoneHome>().is_some();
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
                || c.folders.join("/").to_lowercase().contains(&words)
                || c.title.to_lowercase().contains(&words)
                || c.artist.as_deref().is_some_and(|a| a.to_lowercase().contains(&words))
                || c.sets.iter().any(|s| s.to_lowercase().contains(&words))
                || c.tags.iter().any(|t| t.contains(&words))
        })
        .collect();
    let browsing = words.is_empty() && !recent() && kind() == Kind::All && set.read().is_none();
    let folders = if browsing {
        launcher_model::folders_under(shown.iter().map(|(_, card)| *card), &path.read())
    } else {
        Default::default()
    };
    if browsing {
        shown.retain(|(_, card)| card.folders == *path.read());
    }
    let trail = path.read().join(" / ");
    let by_title = |c: &SessionCard| c.title.to_lowercase();
    match order() {
        Order::Recent => shown.sort_by(|a, b| b.1.saved.cmp(&a.1.saved).then_with(|| by_title(a.1).cmp(&by_title(b.1)))),
        Order::Title => shown.sort_by_key(|(_, c)| by_title(c)),
        Order::Artist => shown.sort_by_key(|(_, c)| (c.artist.as_deref().unwrap_or("\u{10FFFF}").to_lowercase(), by_title(c))),
    }
    if recent() {
        shown.sort_by_key(|(_, card)| std::cmp::Reverse(card.saved));
        shown.truncate(10);
    } else if browsing && !trail.is_empty() {
        shown.sort_by_key(|(_, card)| (card.album_position.unwrap_or(usize::MAX), by_title(card)));
    }
    let narrowed = kind() != Kind::All || set.read().is_some() || !words.is_empty();
    let show_records =
        !compact && trail.is_empty() && !records.is_empty() && kind() != Kind::Live && set.read().is_none() && words.is_empty();
    let layout = if phone { "ss ss-phone" } else { "ss" };

    let first = shown
        .iter()
        .find(|(_, card)| card.device.as_ref().is_none_or(|device| device.online))
        .map(|(at, card)| (*at, (*card).clone()));
    let duration: f64 = shown.iter().filter_map(|(_, card)| card.length).sum();
    let can_play = first.is_some();
    let play = move |_| {
        if let Some((index, card)) = &first {
            match (&card.device, others) {
                (Some(device), Some(other)) if device.online => other.open.call(device.clone()),
                (None, _) => on_press.call(Press::Session(*index)),
                _ => {}
            }
        }
    };
    let local_only = list.places.is_empty();
    let create_here = others.is_none_or(|other| other.create_here);
    let new_session = move |_| {
        if local_only && !create_here {
            devices.set(true);
        } else if local_only {
            on_press.call(Press::NewProject);
        } else {
            adding.toggle();
        }
    };
    let places = others.map(|other| (other.list)().places).unwrap_or_default();
    let tools = rsx! {
        if others.is_some() { button { class: "ss-choice", aria_label: "Settings, Devices", onclick: move |_| devices.toggle(), "Devices" } }
    };
    let contents = rsx! {
                if devices() && let Some(other) = others {
                    div { class: "ss-device-settings",
                        button { class: "ss-choice", onclick: move |_| devices.set(false), "Done" }
                        {(other.settings).call(())}
                    }
                } else {
                div { class: "{layout}",
                    if !compact && phone {
                        div { class: "ss-hero",
                            div { class: "ss-sleeve" }
                            h1 { "Sessions" }
                            span { "{shown.len()} sessions" if duration > 0.0 { " · {length_words(duration)}" } }
                        }
                        div { class: "ss-pair",
                            button { class: "ss-play", disabled: !can_play, onclick: play, Icon { name: I::Play, size: 18 } "Play" }
                            button { onclick: new_session, Icon { name: I::Plus, size: 18 } "Add" }
                        }
                    }
                    if adding() && let Some(other) = others {
                        Destination { create_here, places, new: other.new, on_press, adding }
                    }
                    if let Some(problem) = list.problem {
                        div { class: "ss-location", role: "status", "{problem}" }
                    }
                    if !phone {
                        crate::folders::AddSessions {
                            current: path.read().first().cloned().unwrap_or_default(),
                            added: move |folder| {
                                kind.set(Kind::All);
                                search.set(String::new());
                                set.set(None);
                                recent.set(false);
                                path.set(vec![folder]);
                                scroll.set(0.);
                            }
                        }
                    }
                    if !phone || filtering() {
                    div { class: "ss-tools",
                        if !phone && others.is_some() { button { class: "ln-new", onclick: new_session, "New session" } }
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
                    }
                    if show_records {
                        div { class: "ss-head", span { "Records" } span { class: "ss-n", "{records.len()}" } }
                        div { class: "ss-shelf",
                            for record in records.iter().cloned() {
                                RecordTile { record, on_press }
                            }
                        }
                    }
                    if !compact {
                    div { class: "ss-head",
                        if !trail.is_empty() {
                            button { class:"ss-choice", onclick:move |_| {path.write().pop();}, "‹ {trail}" }
                        }
                        if phone {
                            button { class: "ss-find", aria_label: "Search and sort", onclick: move |_| filtering.toggle(), Icon { name: I::Search, size: 18 } }
                        }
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
                    }
                    for (name, row) in folders.iter() {
                        {let name = name.clone();
                        let art = records.iter().find(|record| record.name.eq_ignore_ascii_case(&name)).and_then(|record|record.art.clone()).or_else(||row.art.clone());
                        rsx! {
                            button { class:"library-folder", key:"{name}", "data-library-folder":"{name}",
                                onclick:move |_| {path.write().push(name.clone());scroll.set(0.);},
                                if let Some(src) = art {span {class:"library-art", Picture {src} }} else {Icon{name:I::Folder,size:24}}
                                b {"{name}"} if !row.local {Icon{name:I::Link,size:16}}
                                span {"{row.count}"} Icon{name:I::ChevRight,size:18}
                            }
                        }}
                    }
                    if let Some(sign_in) = signed_out.filter(|_| sessions.is_empty()) {
                        AskSignIn { sign_in, brings: "Sign in to see your sessions and setlists." }
                    } else if sessions.is_empty() {
                        p { class: "ss-empty", "Sessions in {folder} show here." }
                    } else if shown.is_empty() && folders.is_empty() {
                        p { class: "ss-empty", "No session matches." }
                    } else {
                        div { class: "ss-list", "data-devices": "{sessions.iter().any(|card| card.device.is_some() || !card.copies.is_empty())}",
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
                            for (number, (at, card)) in shown.into_iter().enumerate() {
                                SessionRow { key: "{card.path}", number: number + 1, at, card: card.clone(), today, phone, on_press, browsing_path: path }
                            }
                        }
                    }
                    if compact && words.is_empty() && trail.is_empty() && !recent() {
                        div { class:"library-options",
                            button { "data-library-recent":"", onclick:move |_| recent.set(true), Icon { name:I::Clock,size:17 } "Recent" }
                            if others.is_some() {button {onclick:move |_| devices.set(true), Icon { name:I::Link,size:17 } "Devices" }}
                        }
                    }
                }
                }
    };
    if compact {
        return contents;
    }
    if embedded {
        return rsx! { div { class: "ss-embedded", {tools} {contents} } };
    }
    rsx! {
        Page {
            crate::chrome::PlaceBar { phone, on_press, tools }
            div { class: "body", {contents} }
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
fn SessionRow(
    mut browsing_path: Signal<Vec<String>>,
    number: usize,
    at: usize,
    card: SessionCard,
    today: Option<Date>,
    phone: bool,
    on_press: EventHandler<Press>,
) -> Element {
    let hue = look::str_hue(card.artist.as_deref().unwrap_or(&card.title));
    let length = card.length.map(length_words).unwrap_or_default();
    let saved = match (card.saved > 0, today) {
        (true, Some(today)) => when_words(launcher_model::date_of(card.saved.div_euclid(86_400_000)), today),
        _ => String::new(),
    };
    let others = try_use_context::<crate::OtherSessions>();
    let mut details = use_signal(|| false);
    let mut removal_error = use_signal(String::new);
    let membership = try_use_context::<crate::folders::Editor>()
        .filter(|_| !phone && card.device.is_none())
        .and_then(|editor| editor.list.read().members.get(&card.path).cloned().map(|entry| (editor, entry)));
    let away = card.device.as_ref();
    let offline = away.is_some_and(|device| !device.online);
    let opening = away.is_some_and(|device| device.opening);
    let status = away.map(|device| {
        format!(
            "{} · {}",
            device.name,
            if offline {
                "Offline"
            } else if device.open {
                "Open"
            } else {
                "Available"
            }
        )
    });
    let target = card.device.clone();
    let selected = try_use_context::<Browse>().map(|browse| browse.selected);
    let restore = try_consume_context::<PhoneHome>().is_none() && selected.is_some_and(|selected| *selected.peek() == card.path);
    let path = card.path.clone();
    let resume = try_use_context::<crate::ReturnToSong>();
    let library = try_use_context::<PhoneHome>();
    // Even when this device's copy wins the row, the remote session still
    // has its own Return, Pause and Leave actions.
    let here = others.is_some_and(|other| {
        let list = other.list.read();
        let Some((key, project)) = &list.current else { return false };
        let same = |device: &launcher_model::OnDevice| key == &device.key && *project == device.project;
        away.is_some_and(same)
            || card.song_id.as_ref().is_some_and(|id| {
                list.rows
                    .iter()
                    .any(|row| row.song_id.as_ref() == Some(id) && row.device.as_ref().is_some_and(same))
            })
    });
    let found = try_consume_context::<Browse>().is_some_and(|browse| !browse.search.read().trim().is_empty() || (browse.recent)());
    let artist = if found && !card.folders.is_empty() {
        card.folders.join(" / ")
    } else {
        card.artist.clone().unwrap_or_default()
    };
    let sets = card.sets.join(", ");
    let under = [artist.as_str(), length.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    rsx! {
        div { class: "ss-entry", "data-offline": "{offline}",
        button { class: "ss-row", "data-home-session": "{card.title}", disabled: opening,
            onmounted: move |event| async move {
                if restore {
                    let _ = event.data().scroll_to(ScrollBehavior::Instant).await;
                }
            },
            onclick: move |_| {
                if !offline && let Some(mut selected) = selected {
                    selected.set(path.clone());
                }
                match (&target, others) {
                    (Some(_), _) if offline => details.set(true),
                    (Some(_), _) if here => { if let Some(mut library)=library {library.visible.set(false);} else if let Some(back) = resume { back.0.call(()); } },
                    (Some(device), Some(other)) => other.open.call(device.clone()),
                    (None, _) => on_press.call(Press::Session(at)),
                    _ => {}
                }
            },
            if phone { span { class: "ss-number", "{number}" } }
            span { class: "ss-art",
                if let Some(src) = card.art.clone() {
                    Picture { src }
                } else {
                    Cover { title: card.title.clone(), size: 44, hue }
                }
            }
            if phone {
                span { class: "ss-mid",
                    span { class: "ss-t1", "{card.title}" if opening { " · Opening…" } }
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
                    span { class: "ss-t1", "{card.title}" if opening { " · Opening…" } }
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
        if membership.is_some() || !card.copies.is_empty() || phone || card.device.is_some() {
            button { class: "ss-more", "data-folder-options": "{membership.is_some()}", aria_label: "Options for {card.title}", onclick: move |_| details.toggle(), Icon { name: I::More, size: 20 } }
        }
        if let Some(status) = status {
            button { class: "ss-device", aria_label: "{status}", title: "{status}", aria_expanded: "{details}",
                onclick: move |_| details.toggle(),
                oncontextmenu: move |event| { event.prevent_default(); details.set(true); },
                svg { width: 17, height: 17, view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: 1.7,
                    rect { x: 2, y: 4, width: 20, height: 13, rx: 2 }
                    path { d: "M12 17v4M7 21h10" }
                }
            }
            if details() { div { class: "ss-location", role: "status", "{status}" } }
        }
        if details() && card.device.is_none() {
            div { class: "ss-location", "On this device" }
            if let Some((editor,(folder,original))) = membership {
                button { class: "ss-choice", "data-folder-remove": "true", title: "Keep the session and all its files", onclick: move |_| {
                    match editor.edit.call(crate::folders::Change::Remove(folder.clone(),original.clone())) {
                        Ok(()) => {
                            details.set(false);
                            if browsing_path.peek().first() == Some(&folder) && !editor.list.peek().members.values().any(|(name,_)|name == &folder) {
                                browsing_path.set(vec![]);
                            }
                        },
                        Err(why) => removal_error.set(why),
                    }
                }, "Remove from folder" }
                if !removal_error().is_empty() { div { role: "alert", "{removal_error}" } }
            }
        }
        if let Some(other) = others {
            if details() {
                if let Some(device) = card.device.clone().filter(|d| d.online) {
                    button { class: "ss-choice", onclick: move |_| other.copy.call(device.clone()), "Open a copy" }
                }
                for copy in card.copies {
                    {let label = copy.name.clone(); rsx! {
                    button { class: "ss-choice", disabled: !copy.online, onclick: move |_| other.open.call(copy.clone()), "Open on {label}" } } }
                }
            }
            if here {
                div { class: "ss-actions",
                    if library.is_none() && let Some(back) = resume {
                        button { onclick: move |_| back.0.call(()), "Return to song" }
                    }
                    button { onclick: move |_| other.pause.call(()), "Pause" }
                    button { onclick: move |_| other.leave.call(()), "Leave" }
                }
            }
        }
        }
    }
}

#[component]
fn Destination(
    create_here: bool,
    places: Vec<(String, String)>,
    new: Callback<(String, String, f64)>,
    on_press: EventHandler<Press>,
    mut adding: Signal<bool>,
) -> Element {
    let mut key = use_signal(|| {
        if create_here {
            String::new()
        } else {
            places.first().map(|p| p.0.clone()).unwrap_or_default()
        }
    });
    let mut name = use_signal(String::new);
    let mut tempo = use_signal(|| "120".to_owned());
    let bpm = tempo().replace(',', ".").parse::<f64>().ok().filter(|v| (20.0..=400.0).contains(v));
    let disabled = if key().is_empty() {
        !create_here
    } else {
        bpm.is_none() || !places.iter().any(|p| p.0 == key())
    };
    rsx! {
        div { class: "ss-destination",
            if create_here || places.len() > 1 {
            label { "New session on"
                select { value: "{key}", onchange: move |event| key.set(event.value()),
                    if create_here { option { value: "", "This device" } }
                    for (id, label) in &places { option { value: "{id}", "{label}" } }
                }
            }
            } else if let Some((_, computer)) = places.first() { span { "New session on {computer}" } }
            if !key().is_empty() {
                input { aria_label: "Name", placeholder: "Untitled", maxlength: 80, value: "{name}", oninput: move |event| name.set(event.value()) }
                input { aria_label: "Tempo", inputmode: "decimal", value: "{tempo}", oninput: move |event| tempo.set(event.value()) }
            }
            button { disabled, onclick: move |_| {
                if key().is_empty() {
                    on_press.call(Press::NewProject);
                } else if let Some(bpm) = bpm {
                    new.call((key(), name(), bpm));
                }
                adding.set(false);
            }, "Create" }
            button { onclick: move |_| adding.set(false), "Cancel" }
        }
    }
}

/// The launcher keeps this navigation while the same playing song is on screen.
#[derive(Clone, Copy, PartialEq)]
pub struct PhoneHome {
    pub visible: Signal<bool>,
    pub(crate) place: Signal<Place>,
    pub(crate) finding: Signal<bool>,
    pub(crate) set_query: Signal<String>,
    pub(crate) home_scroll: Signal<f64>,
    pub(crate) sets_scroll: Signal<f64>,
    browse: Browse,
}

impl PhoneHome {
    pub(crate) fn new(browse: Browse) -> Self {
        Self {
            visible: Signal::new(false),
            place: Signal::new(Place::Sessions),
            finding: Signal::new(false),
            set_query: Signal::new(String::new()),
            home_scroll: Signal::new(0.),
            sets_scroll: Signal::new(0.),
            browse,
        }
    }

    pub(crate) fn select(mut self, place: Place) {
        if *self.finding.peek() && *self.place.peek() != Place::Home {
            self.back();
        }
        self.place.set(place);
    }

    fn back(mut self) {
        if *self.finding.peek() {
            self.finding.set(false);
            self.browse.search.set(String::new());
            self.set_query.set(String::new());
        } else if *self.browse.recent.peek() {
            self.browse.recent.set(false);
        } else {
            self.browse.path.write().pop();
        }
    }
}

/// Keep a place’s offset when another place replaces it.
#[component]
pub(super) fn PlaceBody(scroll: Option<Signal<f64>>, children: Element) -> Element {
    rsx! {
        div { class:"body",
            onscroll: move |event| if let Some(mut offset) = scroll { offset.set(event.scroll_top()); },
            onmounted: move |event| async move {
                if let Some(offset) = scroll {
                    let y = *offset.peek();
                    if y > 0. { let _ = event.data().scroll(dioxus::html::geometry::PixelsVector2D::new(0.,y),ScrollBehavior::Instant).await; }
                }
            },
            {children}
        }
    }
}

/// The same controls above either list. Search takes the place of the title.
#[component]
pub fn LibraryTools() -> Element {
    use crate::editing::{Sheet, use_editing, use_sheets};
    let mut state = use_context::<PhoneHome>();
    let launcher = use_context::<crate::InLauncher>();
    let other = try_use_context::<crate::OtherSessions>();
    let sheets = use_sheets();
    let edits = use_editing().is_some();
    let sets = (state.place)() == Place::Setlists;
    let searching = (state.finding)();
    let mut query = if sets { state.set_query } else { state.browse.search };
    let recent = (state.browse.recent)();
    let path = state.browse.path.read().join(" / ");
    let inside = (state.place)() == Place::Sessions && (recent || !path.is_empty());
    let new = move |_| {
        if sets {
            sheets.open(Sheet::New { event: None, date: None });
        } else if other.is_some_and(|other| !other.list.peek().places.is_empty()) {
            state.browse.adding.toggle();
        } else if other.is_some_and(|other| !other.create_here) {
            state.browse.devices.set(true);
        } else {
            launcher.press.call(Press::NewProject);
        }
    };
    rsx! {
        nav { class:"st-page-tools library-tools",
            if inside || searching {
                button { class:"library-icon",aria_label:"Back", "data-library-back":"",onclick:move |_| state.back(),
                    Icon{name:I::ChevLeft,size:22}
                }
            }
            if searching {
                input {r#type:"search", placeholder:if sets {"Search setlists"} else {"Search all sessions"},
                    "data-library-search":"", value:"{query}", autofocus:true,
                    onmounted:move |event|async move {let _=event.data().set_focus(true).await;},
                    oninput:move |event| {query.set(event.value());if !sets {state.browse.recent.set(false);}},
                    onkeydown:move |event| if event.key().to_string()=="Escape" {state.back();}
                }
            } else {
                if inside {
                    span {class:"library-path", if recent {"Recent"} else {"{path}"}}
                }
                button { class:"library-icon find", aria_label:"Search", "data-library-find":"",onclick:move |_| {
                    if *state.place.peek() == Place::Home { launcher.press.call(Press::Place(Place::Sessions)); }
                    state.finding.set(true);
                },
                    Icon{name:I::Search,size:19}
                }
                if !sets || edits {
                    button {class:"library-icon",aria_label:if sets {"New setlist"} else {"New session"}, "data-library-add":"",onclick:new,
                        Icon{name:I::Plus,size:21}
                    }
                }
            }
        }
    }
}

#[component]
pub fn LibraryBody() -> Element {
    let state = use_context::<PhoneHome>();
    let launcher = use_context::<crate::InLauncher>();
    let mut home = (launcher.home)();
    home.scope = launcher.at.read().org.clone();
    if let Some(other) = try_use_context::<crate::OtherSessions>()
        && home.scope.is_none()
    {
        home.sessions = launcher_model::together(home.sessions, &other.list.read().rows);
    }
    let mut scroll = state.browse.scroll;
    let on_press = launcher.press;
    rsx! {
        div { class:"st-scroll library-list", style:if (state.place)() != Place::Sessions {"visibility:hidden;position:absolute;inset:0;pointer-events:none;"},
            "data-library":"sessions",
            onscroll:move |event| scroll.set(event.scroll_top()),
            onmounted:move |event| async move {
                let y = *scroll.peek();
                if y > 0. { let _=event.data().scroll(dioxus::html::geometry::PixelsVector2D::new(0.,y),ScrollBehavior::Instant).await; }
            },
            SessionsView { embedded:true, records:home.records.clone(), sessions:home.sessions.clone(),
                here:home.sessions.iter().map(|card|home.session_here(card)).collect::<Vec<_>>(),
                folder:home.songs_folder.clone(),today:home.today,phone:true,on_press }
        }
        if (state.place)() == Place::Home {
            div { class:"library-sets", "data-library":"home",
                super::home::HomeView {home,phone:true,lights:false,on_press}
            }
        } else if (state.place)() == Place::Setlists {
            div { class:"library-sets", "data-library":"setlists",
                super::shows::SetlistsView {home,phone:true,on_press}
            }
        }
    }
}
