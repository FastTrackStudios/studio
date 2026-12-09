//! What frames every page of the Launcher: a place's bar, the sidebar (a
//! phone's drawer), the foot (a detail page's tabs and its round button,
//! a phone's places), the More sheet; and the rail down a project's
//! window back to the Launcher.

use dioxus::prelude::*;
use launcher_model::navigation::{MORE, More, Opened, PLACES, Place, Tab, Where};
use launcher_model::{Launcher, Press};

use crate::icons::{I, Icon};
use crate::look;
use crate::pieces::Bar;
use crate::{NEW_PROJECT_KEY, RAIL_WIDTH};

/// A place's icon.
pub fn place_icon(place: Place) -> I {
    match place {
        Place::Home => I::Home,
        Place::Sessions => I::Disc,
        Place::Setlists => I::Setlist,
        Place::Signal => I::Rig,
    }
}

/// A tab's icon.
pub fn tab_icon(tab: Tab) -> I {
    match tab {
        Tab::Setlist => I::Setlist,
        Tab::Chart => I::Chart,
        Tab::Lyrics => I::Type,
        Tab::Lights => I::Bulb,
        Tab::More => I::More,
        Tab::Album => I::Disc,
        Tab::Review => I::Message,
    }
}

/// A More item's icon.
pub fn more_icon(more: More) -> I {
    match more {
        More::Arrangement => I::Layers,
        More::Mixer => I::Sliders,
        More::LightingVisualizer => I::Bulb,
        More::LightingCues => I::Cues,
        More::Notes => I::Pencil,
    }
}

/// A place's bar: no title (the sidebar or the foot already says where
/// this is); on a phone the drawer's button, and the place's `tools`. A
/// desktop with no tools has no bar.
#[component]
pub fn PlaceBar(phone: bool, on_press: EventHandler<Press>, #[props(default)] tools: Option<Element>) -> Element {
    match (phone, tools) {
        (true, tools) => rsx! {
            Bar { menu: EventHandler::new(move |()| on_press.call(Press::Drawer(true))), tools: tools.unwrap_or(VNode::empty()) }
        },
        (false, Some(tools)) => rsx! {
            Bar { tools }
        },
        (false, None) => VNode::empty(),
    }
}

/// New project, as a button that says its key.
#[component]
pub fn NewProject(on_press: EventHandler<Press>) -> Element {
    rsx! {
        button {
            class: "ln-new",
            "data-home-press": "new-project",
            title: "An empty project, no tracks, in your songs' folder ({NEW_PROJECT_KEY} anywhere)",
            onclick: move |_| on_press.call(Press::NewProject),
            Icon { name: I::Plus, size: 18, w: 2.2 }
            span { "New project" }
            kbd { "{NEW_PROJECT_KEY}" }
        }
    }
}

/// The places with their counts, the setlists under them, and the project
/// open: down the left on a desktop, in the drawer on a phone.
#[component]
pub fn Sidebar(home: Launcher, at: Where, on_press: EventHandler<Press>) -> Element {
    // What the sidebar lights: the show open, or the setlist open (its
    // show, when it's in one).
    let (showing, show_on) = match at.stack.first() {
        Some(Opened::Setlist(id) | Opened::Notes(id)) => {
            let show = home.setlists.iter().find(|card| &card.id == id).and_then(|card| card.show.clone());
            (Some(id.clone()), show)
        }
        Some(Opened::Show(id)) => (None, Some(id.clone())),
        Some(Opened::Session(_)) | None => (None, None),
    };
    let loose: Vec<(usize, launcher_model::SetlistCard)> = home.loose().map(|(n, card)| (n, card.clone())).collect();
    let at_place = at.stack.is_empty();
    let me = home.me.clone().unwrap_or_else(|| "Me".to_owned());
    rsx! {
        div { class: "ln-brand",
            span { class: "mark", "S" }
            span { class: "nm",
                b { "Studio" }
                span { "Launcher" }
            }
        }
        div { class: "scroll",
            if !home.orgs.is_empty() {
                div { class: "ln-scopes",
                    button {
                        class: "ln-scope",
                        "data-home-scope": "me",
                        "aria-current": "{at.org.is_none()}",
                        onclick: move |_| on_press.call(Press::Org(None)),
                        span { class: "ln-scopemark ln-me", "{me.chars().next().unwrap_or('M')}" }
                        span { "{me}" }
                    }
                    for org in home.orgs.iter() {
                        {
                            let id = org.id.clone();
                            rsx! {
                                button {
                                    key: "{org.id.0}",
                                    class: "ln-scope",
                                    "data-home-scope": "{org.name}",
                                    "aria-current": "{at.org.as_ref() == Some(&org.id)}",
                                    onclick: move |_| on_press.call(Press::Org(Some(id.clone()))),
                                    span { class: "ln-scopemark", style: "--h:{look::str_hue(&org.name)}", "{org.name.chars().next().unwrap_or('?')}" }
                                    span { "{org.name}" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "sidetabs",
                for place in PLACES {
                    {
                        let count = home.count(place).map(|n| n.to_string()).unwrap_or_default();
                        let on = at.place == place;
                        rsx! {
                            button {
                                key: "{place.name()}",
                                class: "sidetab",
                                "data-home-place": place.name(),
                                "aria-current": if on && at_place { "page" } else if on { "true" } else { "false" },
                                onclick: move |_| on_press.call(Press::Place(place)),
                                Icon { name: place_icon(place), size: 19 }
                                span { "{place.name()}" }
                                span { class: "n", "{count}" }
                            }
                        }
                    }
                }
            }
            if home.shows.iter().any(|show| home.show_here(show)) || !loose.is_empty() {
                div { class: "sidehead", "Setlists" }
            }
            for (n , show) in home.shows.iter().enumerate().filter(|(_, show)| home.show_here(show)) {
                button {
                    key: "{show.id.0}",
                    class: "siderow",
                    "data-home-side-show": "{show.name}",
                    "aria-current": "{show_on.as_ref() == Some(&show.id)}",
                    onclick: move |_| on_press.call(Press::Show(n)),
                    span { class: "sw", style: "--h:{look::str_hue(&show.name)}" }
                    span { class: "lbl", "{show.name}" }
                    span { class: "nt", "{show.setlists.len()}" }
                }
            }
            for (n , card) in loose.iter().cloned() {
                button {
                    key: "{card.id.0}",
                    class: "siderow",
                    "data-home-side-setlist": "{card.name}",
                    "aria-current": "{showing.as_ref() == Some(&card.id)}",
                    onclick: move |_| on_press.call(Press::Setlist(n)),
                    span { class: "sw", style: "--h:{look::str_hue(&card.name)}" }
                    span { class: "lbl", "{card.name}" }
                    span { class: "nt", "{card.songs}" }
                }
            }
            if let Some(project) = &home.project {
                div { class: "sidehead", "Open" }
                button {
                    class: "siderow",
                    "data-home-press": "project",
                    title: "Back into {project}",
                    onclick: move |_| on_press.call(Press::Project),
                    span { class: "ic", Icon { name: I::Open, size: 18 } }
                    span { class: "lbl", "{project}" }
                }
            }
        }
    }
}

/// The foot: a detail page's tabs and its round primary button; on a
/// phone at a place, the places and New project; on Chart and Lyrics, the
/// transport over them. Nothing at a desktop's place.
#[component]
pub fn Foot(at: Where, phone: bool, #[props(default)] playing: bool, #[props(default)] guide: bool, on_press: EventHandler<Press>) -> Element {
    let transport = matches!(at.tab(), Some(Tab::Chart | Tab::Lyrics));
    let (tabs, primary): (Vec<(String, I, bool, Press, &'static str)>, Option<(&str, I, &str, Press)>) = match at.top() {
        Some(top) if !top.tabs().is_empty() => {
            let showing = at.tab();
            let tabs = top
                .tabs()
                .iter()
                .map(|&tab| {
                    let on = showing == Some(tab) || (tab == Tab::More && at.sheet);
                    (tab.name().to_owned(), tab_icon(tab), on, Press::Tab(tab), "tab")
                })
                .collect();
            // Over Chart and Lyrics the transport plays: the round button is the guide's.
            let primary = if transport {
                Some(("Guide: click, count-ins and cues with the reference", I::Metronome, "guide", Press::Guide))
            } else {
                top.primary().map(|label| (label, I::Play, "primary", Press::Primary))
            };
            (tabs, primary)
        }
        Some(_) => (Vec::new(), None),
        None if phone => {
            let tabs = PLACES
                .iter()
                .map(|&place| (place.name().to_owned(), place_icon(place), at.place == place, Press::Place(place), "place"))
                .collect();
            (tabs, Some(("New project", I::Plus, "new-project-round", Press::NewProject)))
        }
        None => (Vec::new(), None),
    };
    if tabs.is_empty() && primary.is_none() && !transport {
        return rsx! {};
    }
    rsx! {
        div { class: "ln-foot", "data-home-foot": "",
            if transport {
                // The song before, the section before, play, the section
                // after, the song after.
                div { class: "ln-transport", "data-home-transport": "",
                    button { class: "ln-tr", "data-home-press": "previous", title: "The song before", onclick: move |_| on_press.call(Press::Step(-1)),
                        Icon { name: I::SkipBack, size: 20 }
                    }
                    button { class: "ln-tr", "data-home-press": "section-back", title: "The section before", onclick: move |_| on_press.call(Press::Section(-1)),
                        Icon { name: I::SectionBack, size: 20 }
                    }
                    button { class: "ln-tr play", "data-home-press": "play-song", title: if playing { "Pause" } else { "Listen to the set from this song" }, onclick: move |_| on_press.call(Press::PlaySong),
                        Icon { name: if playing { I::Pause } else { I::Play }, size: 22 }
                    }
                    button { class: "ln-tr", "data-home-press": "section-forward", title: "The section after", onclick: move |_| on_press.call(Press::Section(1)),
                        Icon { name: I::SectionForward, size: 20 }
                    }
                    button { class: "ln-tr", "data-home-press": "next", title: "The song after", onclick: move |_| on_press.call(Press::Step(1)),
                        Icon { name: I::Skip, size: 20 }
                    }
                }
            }
            div { class: "ln-footrow",
                if !tabs.is_empty() {
                    div { class: "tabs ln-tabs", "data-home-pill": "",
                        for (label , icon , on , press , kind) in tabs {
                            button {
                                key: "{label}",
                                class: "tab fav",
                                "data-home-tab": if kind == "tab" { label.clone() } else { String::new() },
                                "data-home-place": if kind == "place" { label.clone() } else { String::new() },
                                "aria-current": if on { "page" } else { "false" },
                                onclick: move |_| on_press.call(press.clone()),
                                Icon { name: icon, size: 20 }
                                span { "{label}" }
                            }
                        }
                    }
                }
                if let Some((label, icon, name, press)) = primary {
                    button {
                        class: if name == "guide" { "round ln-prim ln-guide-round" } else { "round prim ln-prim" },
                        "data-home-press": name,
                        "aria-pressed": if name == "guide" { "{guide}" } else { "false" },
                        title: "{label}",
                        aria_label: "{label}",
                        onclick: move |_| on_press.call(press.clone()),
                        Icon { name: icon, size: 22, w: 2.2 }
                    }
                }
            }
        }
    }
}

/// The More sheet, up from the foot, over a scrim that closes it.
#[component]
pub fn MoreSheet(on_press: EventHandler<Press>) -> Element {
    rsx! {
        div { class: "scrim ln-scrim", onclick: move |_| on_press.call(Press::Back) }
        div { class: "bsheet ln-sheet", "data-home-more-sheet": "",
            div { class: "grab" }
            div { class: "bhead", b { "More for this set" } }
            for more in MORE {
                button {
                    key: "{more.name()}",
                    class: "mi big",
                    "data-home-more": more.name(),
                    onclick: move |_| on_press.call(Press::More(more)),
                    span { class: "ic", Icon { name: more_icon(more), size: 19 } }
                    span { "{more.name()}" }
                }
            }
        }
    }
}

/// The rail's own sheet: it's drawn in a project's window, where the
/// Launcher's sheets aren't.
const RAIL_STYLE: &str = "
.ln-rail { flex: none; height: 100%; display: flex; flex-direction: column; align-items: center; gap: 6px; padding-top: 8px; background: #0e0e11; border-right: 1px solid #2b2b31; box-sizing: border-box; font-family: \"Instrument Sans\", system-ui, sans-serif; }
.ln-railb { width: 52px; height: 52px; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 3px; border-radius: 12px; color: #8b8b94; background: none; border: 0; padding: 0; cursor: pointer; font-size: 10px; font-weight: 650; }
.ln-railb:hover { background: rgba(255,255,255,.06); color: #f4f4f5; }
.ln-railb[aria-current=\"page\"] { background: rgba(45,212,191,.13); color: #f4f4f5; }
.ln-railb span { max-width: 48px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.ln-railb svg { display: block; }
";

/// The places down a project's window's left: the Launcher, lit when
/// `at_home`; and the project open, named `project`, when there is one,
/// lit when not at the Launcher.
#[component]
pub fn PlaceRail(
    at_home: ReadSignal<bool>,
    project: ReadSignal<Option<String>>,
    on_home: EventHandler<()>,
    on_project: EventHandler<()>,
) -> Element {
    let home = at_home();
    rsx! {
        style { {RAIL_STYLE} }
        nav { class: "ln-rail", "data-place-rail": "", style: "width:{RAIL_WIDTH}px;",
            button {
                class: "ln-railb",
                "data-place": "home",
                title: "Launcher: new project, sessions, setlists, signal",
                "aria-current": if home { "page" } else { "false" },
                onclick: move |_| on_home.call(()),
                Icon { name: I::Home, size: 22 }
                span { "Launcher" }
            }
            if let Some(name) = project() {
                button {
                    class: "ln-railb",
                    "data-place": "project",
                    title: "{name}",
                    "aria-current": if home { "false" } else { "page" },
                    onclick: move |_| on_project.call(()),
                    Icon { name: I::Disc, size: 22 }
                    span { "{name}" }
                }
            }
        }
    }
}
