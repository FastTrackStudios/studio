//! Home on screen (#985, the first slice), and the places rail that gets
//! back to it.
//!
//! [`HomePage`]: the page's name, a primary **New project** (its key,
//! Ctrl+N, beside its label), then the projects opened lately and the
//! setlists side by side, each one press to open; with neither, one card
//! saying how to start. A setlist pressed shows its running order: Back,
//! **Play the set**, and every song, one press to load it (a song whose
//! session isn't on this machine is dim and does nothing).
//!
//! [`PlaceRail`]: down the window's left, Home, and the project open when
//! there is one; the one showing lit.
//!
//! Every press is [`home_model::press`]'s, handed to `on_does` as a
//! [`Does`] for the app to do; nothing here opens or writes anything.
//! Drawn from the look's Frame pages (`home.*`, `place.*`; FTS's in
//! `themes/console/home.frame`): this lays them out and binds their fields.

#[cfg(test)]
mod tests;

use dioxus::prelude::*;
use home_model::{Does, Home, Press, RowKind, RunningOrder, Showing};
use setlist::EntryId;
use theme::pages::Values;
use theme_widget::Page;

/// The page names.
pub const GROUND: &str = "home.ground";
pub const TITLE: &str = "home.title";
pub const BUTTON: &str = "home.button";
pub const HEADING: &str = "home.heading";
pub const CARD: &str = "home.card";
pub const EMPTY: &str = "home.empty";
pub const ROW: &str = "home.row";
pub const RAIL: &str = "place.rail";
pub const PLACE: &str = "place.item";

/// Every page Home and the rail draw.
pub const PAGES: [&str; 9] = [GROUND, TITLE, BUTTON, HEADING, CARD, EMPTY, ROW, RAIL, PLACE];

/// The rail's width, and a place's height on it, logical px.
pub const RAIL_WIDTH: f64 = 64.0;
const PLACE_HEIGHT: f64 = 56.0;
/// The parts' heights.
const TITLE_HEIGHT: f64 = 64.0;
const BUTTON_HEIGHT: f64 = 44.0;
const HEADING_HEIGHT: f64 = 32.0;
const CARD_HEIGHT: f64 = 60.0;
const EMPTY_HEIGHT: f64 = 120.0;
const ROW_HEIGHT: f64 = 42.0;
const SECTION_HEIGHT: f64 = 34.0;

/// New project's key, as its button says.
pub const NEW_PROJECT_KEY: &str = "Ctrl+N";

/// Where a script points on Home.
pub const POINTING: &[(&str, &str)] = &[
    ("Home", "[data-home]"),
    ("New project", "[data-home-press=new-project]"),
    ("the recent project {name}", "[data-home-recent={name}]"),
    ("the setlist {name}", "[data-home-setlist={name}]"),
    ("the song {name}", "[data-home-song={name}]"),
    ("Play the set", "[data-home-press=play-set]"),
    ("Back to Home", "[data-home-press=back]"),
    ("the Home place", "[data-place=home]"),
    ("the project place", "[data-place=project]"),
];

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    New,
    Recent(usize),
    Setlist(usize),
    Row(EntryId),
    Play,
    Back,
}

/// What a button's page binds.
pub fn button_values(label: &str, hint: &str, primary: bool, hover: bool) -> Values {
    Values::new()
        .text("button.label", label)
        .text("button.hint", hint)
        .flag("button.primary", primary)
        .flag("button.hover", hover)
}

/// What the title's page binds.
pub fn title_values(title: &str, detail: &str) -> Values {
    Values::new().text("home.title", title).text("home.detail", detail)
}

/// What a card's page binds.
pub fn card_values(title: &str, detail: &str, count: &str, hover: bool) -> Values {
    Values::new()
        .text("card.title", title)
        .text("card.detail", detail)
        .text("card.count", count)
        .flag("button.hover", hover)
}

/// How many songs, in words.
pub fn songs_words(songs: usize) -> String {
    match songs {
        1 => "1 song".to_owned(),
        n => format!("{n} songs"),
    }
}

/// The empty state's three lines: what's there, how New project starts,
/// and where setlists are looked for.
pub fn empty_values(home: &Home) -> Values {
    Values::new()
        .text("empty.title", "Nothing here yet")
        .text(
            "empty.text",
            &format!(
                "New project ({NEW_PROJECT_KEY}) makes an empty song in {} and opens it.",
                home.songs_folder
            ),
        )
        .text(
            "empty.more",
            &format!("Setlists show here once there are some in {}.", home.setlists_folder),
        )
}

/// What a running order's row binds.
pub fn row_values(kind: &RowKind, title: &str, hover: bool) -> Values {
    let (number, detail, here, section) = match kind {
        RowKind::Song { number, key, here } => (number.to_string(), key.clone().unwrap_or_default(), *here, false),
        RowKind::Section => (String::new(), String::new(), true, true),
        RowKind::Item => (String::new(), String::new(), false, false),
    };
    let detail = if matches!(kind, RowKind::Song { here: false, .. }) {
        "not here".to_owned()
    } else {
        detail
    };
    Values::new()
        .text("row.number", &number)
        .text("row.title", title)
        .text("row.detail", &detail)
        .flag("row.here", here)
        .flag("row.section", section)
        .flag("button.hover", hover)
}

/// What a place on the rail binds: `icon` 0 Home, 1 the project.
pub fn place_values(label: &str, icon: u8, on: bool, hover: bool) -> Values {
    Values::new()
        .text("place.label", label)
        .num("place.icon", f64::from(icon))
        .flag("button.on", on)
        .flag("button.hover", hover)
}

/// Home: `home` what it lists, `showing` which page, `order` the running
/// order of the setlist showing (read by the app when it's shown). Every
/// press goes to `on_does`.
#[component]
pub fn HomePage(home: Signal<Home>, showing: Signal<Showing>, order: Signal<Option<RunningOrder>>, on_does: EventHandler<Does>) -> Element {
    let look = theme::current::use_look();
    let mut hover = use_signal(|| None::<Over>);
    let ink = theme::pages::paint_of(look.chrome.text);
    let page = |role: &str, values: Values| {
        rsx! {
            Page { pages: look.pages.clone(), role: role.to_owned(), values, ink, style: "position:absolute; inset:0;" }
        }
    };
    let pressed = move |press: Press| {
        let does = home_model::press(&home.peek(), &showing.peek(), order.peek().as_ref(), press);
        on_does.call(does);
    };
    // On a setlist's page, playing it is the main thing; New project stays, plain.
    let on_setlist = matches!(showing(), Showing::Setlist(_));
    let new_project = rsx! {
        div {
            "data-home-press": "new-project",
            title: "An empty project, no tracks, in your songs' folder ({NEW_PROJECT_KEY} anywhere)",
            style: "position:relative; flex:none; width:240px; height:{BUTTON_HEIGHT}px; cursor:pointer;",
            onmouseenter: move |_| hover.set(Some(Over::New)),
            onmouseleave: move |_| hover.set(None),
            onclick: move |_| pressed(Press::NewProject),
            {page(BUTTON, button_values("New project", NEW_PROJECT_KEY, !on_setlist, hover() == Some(Over::New)))}
        }
    };
    let setlist_buttons = on_setlist.then(|| setlist_buttons(order.read().is_some(), page, hover, pressed));
    let body = match showing() {
        Showing::Start => start(&home.read(), page, hover, pressed),
        Showing::Setlist(_) => running(order.read().as_ref(), page, hover, pressed),
    };
    let (title, detail) = match (showing(), order.read().as_ref()) {
        (Showing::Setlist(_), Some(order)) => (order.name.clone(), order.detail.clone()),
        (Showing::Setlist(id), None) => (id.0.clone(), "This setlist doesn't read".to_owned()),
        (Showing::Start, _) => ("Home".to_owned(), format!("Songs in {}", home.read().songs_folder)),
    };
    rsx! {
        div {
            "data-home": "",
            style: "position:relative; flex:1 1 0px; min-width:0; min-height:0; height:100%;",
            {page(GROUND, Values::new())}
            div {
                style: "position:absolute; inset:0; overflow-y:auto;",
                div {
                    style: "display:flex; flex-direction:column; gap:20px; padding:40px 48px; max-width:1100px; box-sizing:border-box;",
                    div { style: "position:relative; flex:none; height:{TITLE_HEIGHT}px;", {page(TITLE, title_values(&title, &detail))} }
                    div { style: "display:flex; gap:12px; flex-wrap:wrap;", {setlist_buttons} {new_project} }
                    {body}
                }
            }
        }
    }
}

/// The start page's lists: recent projects and setlists side by side, or
/// the empty state.
fn start(
    home: &Home,
    page: impl Fn(&str, Values) -> Element,
    mut hover: Signal<Option<Over>>,
    pressed: impl Fn(Press) + Copy + 'static,
) -> Element {
    if home.is_empty() {
        return rsx! {
            div { "data-home-empty": "", style: "position:relative; flex:none; height:{EMPTY_HEIGHT}px; max-width:720px;", {page(EMPTY, empty_values(home))} }
        };
    }
    let none = |text: String| {
        rsx! {
            div { style: "position:relative; flex:none; height:{CARD_HEIGHT}px;", {page(CARD, card_values("Nothing yet", &text, "", false))} }
        }
    };
    let over = hover();
    rsx! {
        div {
            style: "display:flex; gap:32px; flex-wrap:wrap; align-items:flex-start;",
            div {
                "data-home-list": "recent",
                style: "flex:1 1 320px; min-width:280px; display:flex; flex-direction:column; gap:4px;",
                div { style: "position:relative; flex:none; height:{HEADING_HEIGHT}px;", {page(HEADING, Values::new().text("heading.text", "Recent projects"))} }
                if home.recent.is_empty() {
                    {none("Projects you open or make show here".to_owned())}
                }
                for (n, recent) in home.recent.iter().enumerate() {
                    div {
                        key: "{recent.path}",
                        "data-home-recent": "{recent.title}",
                        title: "{recent.path}",
                        style: "position:relative; flex:none; height:{CARD_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::Recent(n))),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Recent(n)),
                        {page(CARD, card_values(&recent.title, &recent.path, "", over == Some(Over::Recent(n))))}
                    }
                }
            }
            div {
                "data-home-list": "setlists",
                style: "flex:1 1 320px; min-width:280px; display:flex; flex-direction:column; gap:4px;",
                div { style: "position:relative; flex:none; height:{HEADING_HEIGHT}px;", {page(HEADING, Values::new().text("heading.text", "Setlists"))} }
                if home.setlists.is_empty() {
                    {none(format!("Setlists in {} show here", home.setlists_folder))}
                }
                for (n, card) in home.setlists.iter().enumerate() {
                    div {
                        key: "{card.id.0}",
                        "data-home-setlist": "{card.name}",
                        style: "position:relative; flex:none; height:{CARD_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::Setlist(n))),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Setlist(n)),
                        {page(CARD, card_values(&card.name, &card.detail, &songs_words(card.songs), over == Some(Over::Setlist(n))))}
                    }
                }
            }
        }
    }
}

/// A setlist page's buttons: Back, and Play the set when it reads.
fn setlist_buttons(
    reads: bool,
    page: impl Fn(&str, Values) -> Element,
    mut hover: Signal<Option<Over>>,
    pressed: impl Fn(Press) + Copy + 'static,
) -> Element {
    let over = hover();
    rsx! {
            div {
                "data-home-press": "back",
                style: "position:relative; flex:none; width:140px; height:{BUTTON_HEIGHT}px; cursor:pointer;",
                onmouseenter: move |_| hover.set(Some(Over::Back)),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| pressed(Press::Back),
                {page(BUTTON, button_values("‹ Home", "", false, over == Some(Over::Back)))}
            }
            if reads {
                div {
                    "data-home-press": "play-set",
                    title: "Open the set, its first song loaded, with the setlist bar",
                    style: "position:relative; flex:none; width:180px; height:{BUTTON_HEIGHT}px; cursor:pointer;",
                    onmouseenter: move |_| hover.set(Some(Over::Play)),
                    onmouseleave: move |_| hover.set(None),
                    onclick: move |_| pressed(Press::PlaySet),
                    {page(BUTTON, button_values("Play the set", "", true, over == Some(Over::Play)))}
                }
            }
    }
}

/// A setlist's running order, each song one press to load.
fn running(
    order: Option<&RunningOrder>,
    page: impl Fn(&str, Values) -> Element,
    mut hover: Signal<Option<Over>>,
    pressed: impl Fn(Press) + Copy + 'static,
) -> Element {
    let over = hover();
    let rows = order.map(|order| order.rows.clone()).unwrap_or_default();
    rsx! {
        div {
            "data-home-list": "running-order",
            style: "display:flex; flex-direction:column; gap:2px; max-width:760px;",
            for row in rows {
                {
                    let entry = row.entry;
                    let section = matches!(row.what, RowKind::Section);
                    let height = if section { SECTION_HEIGHT } else { ROW_HEIGHT };
                    let cursor = if matches!(row.what, RowKind::Song { here: true, .. }) { "pointer" } else { "default" };
                    rsx! {
                        div {
                            key: "{entry.0}",
                            "data-home-song": "{row.title}",
                            style: "position:relative; flex:none; height:{height}px; cursor:{cursor};",
                            onmouseenter: move |_| hover.set(Some(Over::Row(entry))),
                            onmouseleave: move |_| hover.set(None),
                            onclick: move |_| pressed(Press::Song(entry)),
                            {page(ROW, row_values(&row.what, &row.title, over == Some(Over::Row(entry))))}
                        }
                    }
                }
            }
        }
    }
}

/// The places down the window's left: Home, lit when `at_home`; and the
/// project open, named `project`, when there is one, lit when not at Home.
#[component]
pub fn PlaceRail(
    at_home: ReadSignal<bool>,
    project: ReadSignal<Option<String>>,
    on_home: EventHandler<()>,
    on_project: EventHandler<()>,
) -> Element {
    let look = theme::current::use_look();
    let mut hover = use_signal(|| None::<u8>);
    let ink = theme::pages::paint_of(look.chrome.text);
    let page = |role: &str, values: Values| {
        rsx! {
            Page { pages: look.pages.clone(), role: role.to_owned(), values, ink, style: "position:absolute; inset:0;" }
        }
    };
    let home = at_home();
    rsx! {
        div {
            "data-place-rail": "",
            style: "position:relative; flex:none; width:{RAIL_WIDTH}px; height:100%; display:flex; flex-direction:column; padding-top:6px; box-sizing:border-box;",
            {page(RAIL, Values::new())}
            div {
                "data-place": "home",
                title: "Home: new project, recent projects, setlists",
                style: "position:relative; flex:none; height:{PLACE_HEIGHT}px; cursor:pointer;",
                onmouseenter: move |_| hover.set(Some(0)),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| on_home.call(()),
                {page(PLACE, place_values("Home", 0, home, hover() == Some(0)))}
            }
            if let Some(name) = project() {
                div {
                    "data-place": "project",
                    title: "{name}",
                    style: "position:relative; flex:none; height:{PLACE_HEIGHT}px; cursor:pointer;",
                    onmouseenter: move |_| hover.set(Some(1)),
                    onmouseleave: move |_| hover.set(None),
                    onclick: move |_| on_project.call(()),
                    {page(PLACE, place_values(&name, 1, !home, hover() == Some(1)))}
                }
            }
        }
    }
}
