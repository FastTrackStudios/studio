//! FastTrackStudio's pages (docs/apps.md, "FastTrackStudio"): the sets
//! coming up, a setlist's running order, its lineup and sending it, the
//! people; playing a song opens the Launcher's Chart over it, with its
//! reference. The pages are `setlist-planner`'s; here they are given the
//! library this page opened and each action goes to its store, then to
//! Drive (`library::save_soon`).

use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::navigation::{Opened, Place, Tab, Where};
use people::PersonKey;
use setlist::{EntryId, SetlistAction, SetlistId, SetlistStore as _};
use setlist_planner::icons::{Icon, IconName};
use setlist_planner::model::{self, OpenIn};
use setlist_planner::view::{Coordinate, Home, LineupPage, SetHeader, SetPage};
use setlist_send::mine;
use setlist_send::mine_view::{MinePage, Pick};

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
    /// What a musician gets of a set (None: everyone's link).
    Mine(SetlistId, Option<PersonKey>),
    /// One of their charts, engraved in their key.
    Sheet(SetlistId, Option<PersonKey>, Pick),
}

/// A person in an address: their key, or `everyone`.
fn for_segment(person: Option<&PersonKey>) -> &str {
    person.map_or("everyone", |person| person.0.as_str())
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
            At::Mine(id, person) => format!("/setlists/{}/for/{}", id.0, for_segment(person.as_ref())),
            At::Sheet(id, person, pick) => format!(
                "/setlists/{}/for/{}/sheet?song={}&chart={}",
                id.0,
                for_segment(person.as_ref()),
                pick.n,
                pick.chart
            ),
        }
    }
}

/// A number from the query (`song=3`).
fn asked(query: &str, name: &str) -> Option<usize> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
}

/// Where the hub opens, from the page's path and the setlist `open` found
/// for it (by id, name or a share link). `link`: opened from a share link
/// for this person (None: everyone's), whose set page is their own.
pub fn first(path: &str, query: &str, setlist: Option<SetlistId>, link: Option<Option<PersonKey>>) -> At {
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
        return At::Play(id, asked(query, "song").unwrap_or(1));
    }
    // A link opens its own person's page, whatever the address names.
    let named = match segments.as_slice() {
        [_, _, _, who, ..] if page.eq_ignore_ascii_case("for") && !who.eq_ignore_ascii_case("everyone") => {
            Some(PersonKey((*who).to_owned()))
        }
        _ => None,
    };
    let person = match link {
        Some(theirs) => Some(theirs),
        None if page.eq_ignore_ascii_case("for") => Some(named),
        None => None,
    };
    match (person, segments.get(4)) {
        (Some(person), Some(sheet)) if sheet.eq_ignore_ascii_case("sheet") => At::Sheet(
            id,
            person,
            Pick {
                n: asked(query, "song").unwrap_or(0),
                chart: asked(query, "chart").unwrap_or(0),
            },
        ),
        (Some(person), _) => At::Mine(id, person),
        (None, _) => At::Set(id, SetPage::from_segment(&page.to_ascii_lowercase())),
    }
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
        players.set_mode(launcher_model::device_mode::DeviceMode {
            mode: launcher_model::device_mode::Mode::Synced,
            ..mode
        });
    }
}

/// The hub, once the library is open.
#[component]
pub fn Hub(ready: Ready) -> Element {
    let library = ready.library.clone();
    let store = library.store.clone();
    let writes = ready.writes;
    // Opened from a share link: the musician's pages only.
    let on_link = ready.link_for.is_some();
    let width = browser::use_width();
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
        first(&path, &query, setlist, ready.link_for.clone())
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
    // Where Play was opened from: its way back.
    let mut played_from = use_signal(|| None::<At>);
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
        move |action: SetlistAction| match library.change(action) {
            Ok(()) => {
                said.set(None);
                setlists.set(store.setlists());
                let runtime = runtime.clone();
                crate::library::save_soon(&library, move |saved| {
                    let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
                    let mut said = said;
                    match saved {
                        Ok(saved) if saved.lost > 0 => {
                            said.set(Some(
                                "Changed elsewhere first, and part of what you changed is no longer there.".to_owned(),
                            ));
                        }
                        Ok(saved) if saved.conflicts.is_empty() => {}
                        Ok(saved) => said.set(Some(format!(
                            "{} changed elsewhere first: it's shown as it is now.",
                            saved.conflicts.len()
                        ))),
                        Err(why) => said.set(Some(format!("Not saved: {why}"))),
                    }
                });
            }
            Err(why) => said.set(Some(why.to_string())),
        }
    };
    let go = move |next: At| {
        if matches!(next, At::Play(..)) {
            played_from.set(Some(at.peek().clone()));
        }
        show_address(&next);
        said.set(None);
        at.set(next);
    };
    let org = library.org.0.clone();
    let here = at();
    let note = ready.note.clone();
    let page = match here.clone() {
        At::Play(id, song) => {
            let start = Where {
                app: crate::product::get().app,
                ..Where::at(Place::Setlists)
            }
            .push(Opened::Setlist(id.clone()))
            .show_tab(Tab::Chart)
            .step_song(isize::try_from(song.saturating_sub(1)).unwrap_or(0), usize::MAX);
            let played = Ready { start, ..ready.clone() };
            let name = setlists().get(&id).map(|s| s.name.clone()).unwrap_or_default();
            return rsx! {
                style { {setlist_planner::STYLE} }
                div { class: "fts fts-playing", "data-fts-play-page": "",
                    div { class: "fts-playbar",
                        button { class: "fts-btn fts-quiet", "data-fts-back": "", "aria-label": "Back to the set", onclick: {
                            let mut go = go;
                            let back = match (played_from.peek().clone(), ready.link_for.clone()) {
                                (Some(from), _) => from,
                                (None, Some(person)) => At::Mine(id.clone(), person),
                                (None, None) => At::Set(id.clone(), SetPage::Songs),
                            };
                            move |_| go(back.clone())
                        }, Icon { name: IconName::Back } span { class: "fts-play-name", "{name}" } }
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
        At::Mine(id, person) => match setlists().get(&id).cloned() {
            None => missing(),
            Some(setlist) => {
                let (name, plays) = mine::who(&setlist, &setlists(), person.as_ref());
                let songs = mine::songs(&setlist, &songs(), person.as_ref());
                rsx! {
                    section { class: "fts-page",
                        header { class: "fts-head",
                            div {
                                if !on_link {
                                    button { class: "fts-btn fts-quiet fts-noprint", "data-fts-back": "", onclick: {
                                        let (mut go, id) = (go, id.clone());
                                        move |_| go(At::Set(id.clone(), SetPage::Send))
                                    }, Icon { name: IconName::Back } "Send" }
                                }
                                h1 { "{setlist.name}" }
                                p { class: "fts-sub", {setlist_planner::view::facts(&setlist)} }
                            }
                        }
                    }
                    MinePage {
                        name, plays, songs,
                        on_chart: {
                            let (mut go, id, person) = (go, id.clone(), person.clone());
                            move |pick| go(At::Sheet(id.clone(), person.clone(), pick))
                        },
                        on_play: {
                            let (mut go, id, players) = (go, id.clone(), ready.players.clone());
                            move |n: usize| {
                                hear_references(&players);
                                go(At::Play(id.clone(), n + 1));
                            }
                        },
                    }
                }
            }
        },
        At::Sheet(id, person, pick) => {
            let found = setlists().get(&id).cloned().and_then(|setlist| {
                let song = mine::songs(&setlist, &songs(), person.as_ref()).into_iter().nth(pick.n)?;
                let chart = song.charts.get(pick.chart)?.clone();
                Some((song.title, chart))
            });
            match found {
                None => missing(),
                Some((title, chart)) => rsx! {
                    crate::hub_mine::Sheet {
                        key: "{pick.n}-{pick.chart}",
                        library: library.clone(), setlist: id.clone(), n: pick.n, song: title, chart, width: width(),
                        on_back: {
                            let (mut go, id, person) = (go, id.clone(), person.clone());
                            move |()| go(At::Mine(id.clone(), person.clone()))
                        },
                    }
                },
            }
        }
        At::Set(id, page) => match setlists().get(&id).cloned() {
            None => missing(),
            Some(setlist) => {
                let open_links: Vec<(OpenIn, String)> = OpenIn::ALL
                    .into_iter()
                    .map(|app| (app, model::open_in(app, DOMAIN, Some(&org), &setlist.id, None)))
                    .collect();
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
                        SetPage::Send => rsx! {
                            crate::hub_send::Send {
                                setlist: setlist.clone(), setlists: setlists(), library: library.clone(), writes,
                                shares: writes && ready.sandbox.is_none(),
                                on_preview: {
                                    let (mut go, id) = (go, id.clone());
                                    move |person: Option<PersonKey>| go(At::Mine(id.clone(), person))
                                },
                            }
                        },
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
                if !on_link {
                button { class: "fts-place", "aria-current": if here != At::People { "page" } else { "false" }, "data-fts-place": "home",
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

/// A setlist asked for that isn't in the library.
fn missing() -> Element {
    rsx! {
        section { class: "fts-page",
            div { class: "fts-empty",
                p { class: "fts-empty-title", "That setlist isn't here" }
                p { "It may have been removed, or it's in another organization." }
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
        assert_eq!(first("/home", "", None, None), At::Home);
        assert_eq!(first("/", "", None, None), At::Home);
        assert_eq!(first("/people", "", None, None), At::People);
        assert_eq!(first("/setlists/sunday", "", id(), None), At::Set(id().unwrap(), SetPage::Songs));
        assert_eq!(
            first("/setlists/sunday/lineup", "", id(), None),
            At::Set(id().unwrap(), SetPage::Lineup)
        );
        assert_eq!(
            first("/setlists/sunday/send", "", id(), None),
            At::Set(id().unwrap(), SetPage::Send)
        );
        assert_eq!(first("/setlists/sunday/chart", "song=3", id(), None), At::Play(id().unwrap(), 3));
        let ann = || Some(PersonKey("ann".into()));
        assert_eq!(first("/setlists/sunday/for/ann", "", id(), None), At::Mine(id().unwrap(), ann()));
        assert_eq!(
            first("/setlists/sunday/for/everyone", "", id(), None),
            At::Mine(id().unwrap(), None)
        );
        assert_eq!(
            first("/setlists/sunday/for/ann/sheet", "song=2&chart=1", id(), None),
            At::Sheet(id().unwrap(), ann(), Pick { n: 2, chart: 1 })
        );
        // A link opens its own person's page, whatever the address says.
        assert_eq!(first("/s/org/token", "", id(), Some(ann())), At::Mine(id().unwrap(), ann()));
        assert_eq!(first("/setlists/sunday/send", "", id(), Some(None)), At::Mine(id().unwrap(), None));
        // A setlist that isn't found opens Home.
        assert_eq!(first("/setlists/gone", "", None, None), At::Home);
    }

    #[test]
    fn each_page_has_an_address_that_opens_it_again() {
        for at in [
            At::Home,
            At::People,
            At::Set(id().unwrap(), SetPage::Lineup),
            At::Set(id().unwrap(), SetPage::Songs),
            At::Play(id().unwrap(), 2),
            At::Mine(id().unwrap(), Some(PersonKey("ann".into()))),
            At::Mine(id().unwrap(), None),
            At::Sheet(id().unwrap(), None, Pick { n: 3, chart: 1 }),
        ] {
            let path = at.path();
            let (path, query) = path.split_once('?').unwrap_or((&path, ""));
            let setlist = matches!(at, At::Set(..) | At::Play(..) | At::Mine(..) | At::Sheet(..)).then(|| id().unwrap());
            assert_eq!(first(path, query, setlist, None), at);
        }
    }
}
