//! FastTrackStudio's pages (docs/apps.md, "FastTrackStudio"): the sets
//! coming up, a setlist's running order, its lineup and sending it, the
//! people; playing a song opens the Launcher's Chart over it, with its
//! reference. The pages are `setlist-planner`'s; here they are given the
//! library this page opened and each action goes to its store, then to
//! Drive (`library::save_soon`).

use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::navigation::{Opened, Place, Tab, Where};
use setlist::{EntryId, SetlistAction, SetlistId, SetlistStore as _};
use setlist_planner::icons::{Icon, IconName};
use setlist_planner::model::{self, OpenIn};
use setlist_planner::view::{Coordinate, Home, LineupPage, SetHeader, SetPage};

use crate::app::{Ready, Studio};
use crate::browser;

/// The family's domain: where Session, Signal and Ignition are served.
const DOMAIN: &str = "fasttrackstudio.app";

/// Which page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    Home,
    People,
    Set(SetlistId, SetPage),
    /// A song of a set (from 1) on the Launcher's Chart, its reference playing.
    Play(SetlistId, usize),
}

impl At {
    /// Its address, so a reload or a copied link opens it again.
    pub fn path(&self) -> String {
        match self {
            At::Home => "/home".to_owned(),
            At::People => "/people".to_owned(),
            At::Set(id, page) => match page.segment() {
                "" => format!("/setlists/{}", id.0),
                segment => format!("/setlists/{}/{segment}", id.0),
            },
            At::Play(id, song) => format!("/setlists/{}/chart?song={song}", id.0),
        }
    }
}

/// Where the hub opens, from the page's path and the setlist `open` found
/// for it (by id, name or a share link).
pub fn first(path: &str, query: &str, setlist: Option<SetlistId>) -> At {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.first().is_some_and(|s| s.eq_ignore_ascii_case("people")) {
        return At::People;
    }
    let Some(id) = setlist else { return At::Home };
    let page = match segments.as_slice() {
        [s, _, page, ..] if s.eq_ignore_ascii_case("setlists") => *page,
        _ => "",
    };
    if page.eq_ignore_ascii_case("chart") || page.eq_ignore_ascii_case("lyrics") {
        let song = query.split('&').find_map(|pair| pair.strip_prefix("song=")?.parse().ok()).unwrap_or(1);
        return At::Play(id, song);
    }
    At::Set(id, SetPage::from_segment(&page.to_ascii_lowercase()))
}

/// The address bar says where the page is (no reload).
fn show_address(at: &At) {
    #[cfg(target_arch = "wasm32")]
    if let Some(history) = web_sys::window().and_then(|window| window.history().ok()) {
        // Ignored: a browser that refuses (a sandboxed frame) keeps the old address, nothing else.
        let _ = history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&at.path()));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = at;
}

/// The song's reference heard from now on: the engine in Synced (no stems).
fn hear_references(players: &crate::players::Players) {
    let mode = players.mode();
    if mode.mode != launcher_model::device_mode::Mode::Synced {
        players.set_mode(launcher_model::device_mode::DeviceMode { mode: launcher_model::device_mode::Mode::Synced, ..mode });
    }
}

/// The hub, once the library is open.
#[component]
pub fn Hub(ready: Ready) -> Element {
    let library = ready.library.clone();
    let store = library.store.clone();
    let writes = ready.writes;
    let mut setlists = use_signal({
        let store = store.clone();
        move || store.setlists()
    });
    let songs = use_signal({
        let store = store.clone();
        move || store.library()
    });
    let mut at = use_signal(|| {
        let setlist = match ready.start.top() {
            Some(Opened::Setlist(id)) => Some(id.clone()),
            _ => None,
        };
        let (path, query) = browser::address();
        first(&path, &query, setlist)
    });
    // Opened on a song (a copied link): its reference heard.
    use_hook({
        let players = ready.players.clone();
        move || {
            if matches!(*at.peek(), At::Play(..)) {
                hear_references(&players);
            }
        }
    });
    let mut said = use_signal(|| None::<String>);
    let runtime = dioxus::core::Runtime::current();
    let reread = {
        let (store, runtime) = (store.clone(), runtime.clone());
        move || {
            let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
            let (mut setlists, mut songs) = (setlists, songs);
            setlists.set(store.setlists());
            songs.set(store.library());
        }
    };
    // What another device changes on Drive, read again and shown.
    let _watching = use_hook({
        let (library, reread) = (library.clone(), reread.clone());
        move || Rc::new(crate::library::watch(&library, reread))
    });
    let act = {
        let (library, store) = (library.clone(), store.clone());
        move |action: SetlistAction| {
            match store.execute(action) {
                Ok(()) => {
                    said.set(None);
                    setlists.set(store.setlists());
                    let runtime = runtime.clone();
                    crate::library::save_soon(&library, move |saved| {
                        let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
                        let mut said = said;
                        match saved {
                            Ok(saved) if saved.conflicts.is_empty() => {}
                            Ok(saved) => said.set(Some(format!("{} changed elsewhere first: it's shown as it is now.", saved.conflicts.len()))),
                            Err(why) => said.set(Some(format!("Not saved: {why}"))),
                        }
                    });
                }
                Err(why) => said.set(Some(why.to_string())),
            }
        }
    };
    let go = move |next: At| {
        show_address(&next);
        said.set(None);
        at.set(next);
    };
    let org = library.org.0.clone();
    let here = at();
    let place = match &here {
        At::People => Place::Home,
        At::Home => Place::Home,
        At::Set(..) | At::Play(..) => Place::Setlists,
    };
    let note = ready.note.clone();
    let page = match here.clone() {
        At::Play(id, song) => {
            let start = Where { app: crate::product::get().app, ..Where::at(Place::Setlists) }
                .push(Opened::Setlist(id.clone()))
                .show_tab(Tab::Chart)
                .step_song(isize::try_from(song.saturating_sub(1)).unwrap_or(0), usize::MAX);
            let played = Ready { start, ..ready.clone() };
            let name = setlists().get(&id).map(|s| s.name.clone()).unwrap_or_default();
            return rsx! {
                style { {setlist_planner::STYLE} }
                div { class: "fts fts-playing", "data-fts-play-page": "",
                    div { class: "fts-playbar",
                        button { class: "fts-btn fts-quiet", "data-fts-back": "", onclick: {
                            let mut go = go;
                            move |_| go(At::Set(id.clone(), SetPage::Songs))
                        }, Icon { name: IconName::Back } "{name}" }
                    }
                    div { class: "fts-player", Studio { key: "{id.0}-{song}", ready: played } }
                }
            };
        }
        At::Home => {
            let today = launcher_model::date_of(browser::today_days());
            let (coming, past) = model::cards(&setlists(), today);
            rsx! {
                Home {
                    coming, past, writes,
                    on_open: {
                        let mut go = go;
                        move |id| go(At::Set(id, SetPage::Songs))
                    },
                    on_create: {
                        let mut act = act.clone();
                        let mut go = go;
                        move |(name, date, starts): (String, String, String)| {
                            let action = model::create(&setlists.peek(), &name, model::parse_date(&date), model::parse_time(&starts));
                            let SetlistAction::CreateSetlist { id, .. } = &action else { return };
                            let id = id.clone();
                            act(action);
                            if setlists.peek().get(&id).is_some() {
                                go(At::Set(id, SetPage::Songs));
                            }
                        }
                    },
                }
            }
        }
        At::People => rsx! { People { setlists: setlists(), writes, on_action: act.clone() } },
        At::Set(id, page) => match setlists().get(&id).cloned() {
            None => rsx! {
                section { class: "fts-page",
                    div { class: "fts-empty",
                        p { class: "fts-empty-title", "That setlist isn't here" }
                        p { "It may have been removed, or it's in another organization." }
                    }
                }
            },
            Some(setlist) => {
                let open_links: Vec<(OpenIn, String)> = OpenIn::ALL.into_iter().map(|app| (app, model::open_in(app, DOMAIN, Some(&org), &setlist.id, None))).collect();
                let order = setlist.entries.clone();
                rsx! {
                    section { class: "fts-page",
                        SetHeader {
                            setlist: setlist.clone(),
                            page,
                            open_links,
                            on_page: {
                                let (mut go, id) = (go, id.clone());
                                move |page| go(At::Set(id.clone(), page))
                            },
                            on_back: {
                                let mut go = go;
                                move |()| go(At::Home)
                            },
                        }
                    }
                    match page {
                        SetPage::Songs => rsx! {
                            Coordinate {
                                setlist: setlist.clone(), setlists: setlists(), library: songs(), writes,
                                on_action: act.clone(),
                                on_play: {
                                    let (mut go, id, players) = (go, id.clone(), ready.players.clone());
                                    move |entry: EntryId| {
                                        hear_references(&players);
                                        // Its place among the set's songs, from 1, as Chart counts them.
                                        let song = order.iter().filter(|e| e.song().is_some()).position(|e| e.id == entry).map_or(1, |n| n + 1);
                                        go(At::Play(id.clone(), song));
                                    }
                                },
                            }
                        },
                        SetPage::Lineup => rsx! { LineupPage { setlist: setlist.clone(), setlists: setlists(), writes, on_action: act.clone() } },
                        SetPage::Send => rsx! { crate::hub_send::Send { setlist: setlist.clone(), setlists: setlists(), library: library.clone(), writes } },
                    }
                }
            }
        },
    };
    let org_name = org.clone();
    rsx! {
        style { {setlist_planner::STYLE} }
        div { class: "fts", "data-fts": "",
            nav { class: "fts-rail", "aria-label": "FastTrackStudio",
                div { class: "fts-brand", span { class: "fts-mark", "F" } "FastTrackStudio" }
                div { class: "fts-org", title: "Organization", "{org_name}" }
                button { class: "fts-place", "aria-current": if place == Place::Home && here != At::People { "page" } else { "false" }, "data-fts-place": "home",
                    onclick: {
                        let mut go = go;
                        move |_| go(At::Home)
                    },
                    Icon { name: IconName::Music } "Setlists"
                }
                button { class: "fts-place", "aria-current": if here == At::People { "page" } else { "false" }, "data-fts-place": "people",
                    onclick: {
                        let mut go = go;
                        move |_| go(At::People)
                    },
                    Icon { name: IconName::People } "People"
                }
                div { class: "fts-rail-foot", "FastTrackStudio {env!(\"CARGO_PKG_VERSION\")}" }
            }
            main { class: "fts-main",
                if let Some(note) = note { p { class: "fts-note", "{note}" } }
                if let Some(why) = said() { p { class: "fts-said fts-page", role: "alert", "{why}" } }
                {page}
            }
        }
    }
}

/// The org's people: who can be put in a lineup, and adding one.
#[component]
fn People(setlists: setlist::Setlists, writes: bool, on_action: EventHandler<SetlistAction>) -> Element {
    let mut name = use_signal(String::new);
    let mut seat = use_signal(|| String::from("vocals"));
    let seats = people::seats();
    let roster: Vec<(String, String)> = setlists
        .people()
        .map(|person| {
            let can: Vec<String> = person.seats.iter().filter_map(people::seat).map(|seat| seat.name).collect();
            (person.name.clone(), can.join(", "))
        })
        .collect();
    rsx! {
        section { class: "fts-page", "data-fts-people": "",
            header { class: "fts-head",
                div {
                    h1 { "People" }
                    p { class: "fts-sub", "Everyone who can be put on a set, and what they play." }
                }
            }
            if writes {
                form { class: "fts-new",
                    onsubmit: {
                        let setlists = setlists.clone();
                        move |event: FormEvent| {
                            event.prevent_default();
                            let made = model::add_person(&setlists, &name.peek(), &[seat.peek().as_str()]);
                            if let Some(action) = made {
                                on_action.call(action);
                                name.set(String::new());
                            }
                        }
                    },
                    label { class: "fts-field fts-grow", span { "Name" } input { r#type: "text", required: true, placeholder: "Name", value: "{name}", oninput: move |e| name.set(e.value()) } }
                    label { class: "fts-field", span { "Plays" }
                        select { onchange: move |e| seat.set(e.value()),
                            for s in seats.iter() { option { value: "{s.id.0}", selected: s.id.0 == seat(), "{s.name}" } }
                        }
                    }
                    div { class: "fts-new-go", button { class: "fts-btn fts-primary", r#type: "submit", Icon { name: IconName::Plus } "Add" } }
                }
            }
            if roster.is_empty() {
                div { class: "fts-empty",
                    p { class: "fts-empty-title", "No one yet" }
                    p { "Add the band and the tech crew once; every set's lineup picks from here." }
                }
            }
            ul { class: "fts-lineup",
                for (who, plays) in roster {
                    li { class: "fts-pos", span { class: "fts-pos-who", "{who}" } span { class: "fts-pos-seat", "{plays}" } }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> Option<SetlistId> {
        Some(SetlistId("sunday".into()))
    }

    #[test]
    fn the_hub_opens_where_its_address_says() {
        assert_eq!(first("/home", "", None), At::Home);
        assert_eq!(first("/", "", None), At::Home);
        assert_eq!(first("/people", "", None), At::People);
        assert_eq!(first("/setlists/sunday", "", id()), At::Set(id().unwrap(), SetPage::Songs));
        assert_eq!(first("/setlists/sunday/lineup", "", id()), At::Set(id().unwrap(), SetPage::Lineup));
        assert_eq!(first("/setlists/sunday/send", "", id()), At::Set(id().unwrap(), SetPage::Send));
        assert_eq!(first("/setlists/sunday/chart", "song=3", id()), At::Play(id().unwrap(), 3));
        // A setlist that isn't found opens Home.
        assert_eq!(first("/setlists/gone", "", None), At::Home);
    }

    #[test]
    fn each_page_has_an_address_that_opens_it_again() {
        for at in [At::Home, At::People, At::Set(id().unwrap(), SetPage::Lineup), At::Set(id().unwrap(), SetPage::Songs), At::Play(id().unwrap(), 2)] {
            let path = at.path();
            let (path, query) = path.split_once('?').unwrap_or((&path, ""));
            let setlist = matches!(at, At::Set(..) | At::Play(..)).then(|| id().unwrap());
            assert_eq!(first(path, query, setlist), at);
        }
    }
}
