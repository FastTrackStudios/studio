//! Home on screen (#985), after the launcher prototype (old Studio's
//! `docs/design/launcher/prototype`): four places (Home, Sessions,
//! Setlists, Signal), a stack of detail pages over them, each with its own
//! tabs at the foot (a setlist's Setlist · Chart · Lyrics · More and its
//! round **Play the set**; a session's Album · Review and **Play the
//! latest versions**), and the More sheet.
//!
//! One page for every width, drawn from one [`Where`]: at a desktop's
//! width the places are a sidebar down the left; at a phone's
//! ([`PHONE_WIDTH`] and under) they're a tab pill at the foot, and the
//! sidebar is a drawer. A detail page's tabs are the pill at either.
//!
//! [`LauncherPage`] lays the parts out and binds their fields; a song's chart
//! or lyrics is the app's (`page`), drawn into the room it leaves. Every
//! press is [`launcher_model::press`]'s, handed to `on_does` as a [`Does`]:
//! where to go, for the app to keep, or something for it to do. Nothing
//! here opens or writes anything.
//!
//! [`PlaceRail`]: down a project's window's left, Home and the project.
//!
//! Drawn from the look's Frame pages (`home.*`, `place.*`; FTS's in
//! `themes/console/home.frame`).

#[cfg(test)]
mod tests;

mod icons;
#[allow(dead_code)]
mod look;
mod pages {
    pub mod sessions;
    pub mod set;
}
mod pieces;

/// Old Studio's sheets (`apps/studio/assets/style.css` and `app.css`,
/// 6985ad98f), as they were, and what the rewrite adds to them.
const STYLE: &str = include_str!("../assets/style.css");
const APP_STYLE: &str = include_str!("../assets/app.css");
const HOME_STYLE: &str = include_str!("../assets/home.css");

use dioxus::prelude::*;
use launcher_model::navigation::{MORE, More, Opened, PLACES, Place, Tab, Where};
use launcher_model::{Does, Launcher, Press, RowKind, RunningOrder, SessionFacts, SongSheet, section_colour, section_short};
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
pub const SIDE_ROW: &str = "home.place";
pub const ICON: &str = "home.icon";
pub const ROUND: &str = "home.round";
pub const HERO: &str = "home.hero";
pub const PILL: &str = "home.pill";
pub const TAB: &str = "home.tab";
pub const SONG_HEAD: &str = "home.songhead";
pub const SEGMENT: &str = "home.segment";
pub const SHEET: &str = "home.sheet";
pub const SCRIM: &str = "home.scrim";
pub const RAIL: &str = "place.rail";
pub const PLACE: &str = "place.item";

/// Every page Home and the rail draw.
pub const PAGES: [&str; 19] = [
    GROUND, TITLE, BUTTON, HEADING, CARD, EMPTY, ROW, SIDE_ROW, ICON, ROUND, HERO, PILL, TAB, SONG_HEAD, SEGMENT, SHEET, SCRIM, RAIL, PLACE,
];

/// At this width and under, Home is a phone's: the places a pill at the
/// foot, the sidebar a drawer.
pub const PHONE_WIDTH: f64 = 720.0;
/// The sidebar's width (and the drawer's).
pub const SIDEBAR_WIDTH: f64 = 248.0;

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
const SIDE_ROW_HEIGHT: f64 = 40.0;
const HERO_HEIGHT: f64 = 128.0;
const PILL_HEIGHT: f64 = 56.0;
/// Under the page's last line, room for the pill and the transport.
const FOOT_ROOM: f64 = 170.0;

/// New project's key, as its button says.
pub const NEW_PROJECT_KEY: &str = "Ctrl+N";

/// Where a script points on Home.
pub const POINTING: &[(&str, &str)] = &[
    ("Home", "[data-home]"),
    ("New project", "[data-home-press=new-project]"),
    ("the recent project {name}", "[data-home-recent={name}]"),
    ("the setlist {name}", "[data-home-setlist={name}]"),
    ("the session {name}", "[data-home-session={name}]"),
    ("the song {name}", "[data-home-song={name}]"),
    ("the place {name}", "[data-home-place={name}]"),
    ("the tab {name}", "[data-home-tab={name}]"),
    ("the More item {name}", "[data-home-more={name}]"),
    ("next up", "[data-home-next]"),
    ("the library's {name}", "[data-home-library={name}]"),
    ("Play the set", "[data-home-press=primary]"),
    ("the primary button", "[data-home-press=primary]"),
    ("Back", "[data-home-press=back]"),
    ("the drawer button", "[data-home-press=drawer]"),
    ("the next song", "[data-home-press=next]"),
    ("the previous song", "[data-home-press=previous]"),
    ("the Home place", "[data-place=home]"),
    ("the project place", "[data-place=project]"),
];

/// The icons' numbers, as `home.icon` draws them.
pub mod icon {
    pub const HOME: u8 = 0;
    pub const SESSIONS: u8 = 1;
    pub const SETLISTS: u8 = 2;
    pub const SIGNAL: u8 = 3;
    pub const BACK: u8 = 4;
    pub const DRAWER: u8 = 5;
    pub const NEW: u8 = 6;
    pub const PLAY: u8 = 7;
    pub const CHART: u8 = 8;
    pub const LYRICS: u8 = 9;
    pub const MORE: u8 = 10;
    pub const ALBUM: u8 = 11;
    pub const REVIEW: u8 = 12;
    pub const PREVIOUS: u8 = 13;
    pub const NEXT: u8 = 14;
    pub const ARRANGEMENT: u8 = 15;
    pub const MIXER: u8 = 16;
    pub const LIGHTS: u8 = 17;
    pub const CUES: u8 = 18;
    pub const NOTES: u8 = 19;
    pub const PROJECT: u8 = 20;
}

/// An icon's ink: dim, bright, or on the accent.
const DIM: u8 = 0;
const BRIGHT: u8 = 1;
const ON_ACCENT: u8 = 2;

/// A place's icon.
pub fn place_icon(place: Place) -> u8 {
    match place {
        Place::Home => icon::HOME,
        Place::Sessions => icon::SESSIONS,
        Place::Setlists => icon::SETLISTS,
        Place::Signal => icon::SIGNAL,
    }
}

/// A tab's icon.
pub fn tab_icon(tab: Tab) -> u8 {
    match tab {
        Tab::Setlist => icon::SETLISTS,
        Tab::Chart => icon::CHART,
        Tab::Lyrics => icon::LYRICS,
        Tab::More => icon::MORE,
        Tab::Album => icon::ALBUM,
        Tab::Review => icon::REVIEW,
    }
}

/// A More item's icon.
pub fn more_icon(more: More) -> u8 {
    match more {
        More::Arrangement => icon::ARRANGEMENT,
        More::Mixer => icon::MIXER,
        More::LightingVisualizer => icon::LIGHTS,
        More::LightingCues => icon::CUES,
        More::Notes => icon::NOTES,
    }
}

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    New,
    Recent(usize),
    Setlist(usize),
    Session(usize),
    Row(EntryId),
    Place(Place),
    Tab(Tab),
    More(More),
    Project,
    Library(Place),
    Primary,
    /// The phone's round New project.
    NewRound,
    Back,
    Drawer,
    Previous,
    Next,
    PlaySong,
}

impl Over {
    /// A round button's name, for a script to point at.
    fn press(self) -> &'static str {
        match self {
            Over::Primary => "primary",
            Over::NewRound => "new-project-round",
            Over::Back => "back",
            Over::Drawer => "drawer",
            Over::Previous => "previous",
            Over::Next => "next",
            Over::PlaySong => "play-song",
            Over::New
            | Over::Recent(_)
            | Over::Setlist(_)
            | Over::Session(_)
            | Over::Row(_)
            | Over::Place(_)
            | Over::Tab(_)
            | Over::More(_)
            | Over::Library(_)
            | Over::Project => "",
        }
    }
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
    count_words(songs, "song", "songs")
}

/// `n` of something, in words.
pub fn count_words(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// The empty state's three lines: what's there, how New project starts,
/// and where setlists are looked for.
pub fn empty_values(home: &Launcher) -> Values {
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

/// A card that says something, three lines.
pub fn say_values(title: &str, text: &str, more: &str) -> Values {
    Values::new()
        .text("empty.title", title)
        .text("empty.text", text)
        .text("empty.more", more)
}

/// A key's colour: its place round the circle of fifths as a hue (the
/// prototype's `hue`), so neighbouring keys look alike.
pub fn key_colour(key: &str) -> theme::Color {
    let Some(place) = launcher_model::key_place(key) else {
        return theme::Color::rgb(128, 134, 145);
    };
    let hue = (f64::from(place) * 30.0 + 20.0) % 360.0;
    // HSL (s 0.62, l 0.56) to RGB.
    let (saturation, lightness) = (0.62, 0.56);
    let chroma = (1.0 - (2.0f64.mul_add(lightness, -1.0)).abs()) * saturation;
    let side = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (hue / 60.0) as u8 {
        0 => (chroma, side, 0.0),
        1 => (side, chroma, 0.0),
        2 => (0.0, chroma, side),
        3 => (0.0, side, chroma),
        4 => (side, 0.0, chroma),
        _ => (chroma, 0.0, side),
    };
    let base = lightness - chroma / 2.0;
    let byte = |value: f64| ((value + base) * 255.0).round().clamp(0.0, 255.0) as u8;
    theme::Color::rgb(byte(r), byte(g), byte(b))
}

/// What a running order's row binds.
pub fn row_values(kind: &RowKind, title: &str, hover: bool) -> Values {
    let (number, detail, key, here, section) = match kind {
        RowKind::Song {
            number,
            key,
            tempo,
            length,
            folder,
            ..
        } => (
            number.to_string(),
            if folder.is_some() {
                launcher_model::tempo_and_length(*tempo, *length)
            } else {
                "not here".to_owned()
            },
            key.clone().unwrap_or_default(),
            folder.is_some(),
            false,
        ),
        RowKind::Section => (String::new(), String::new(), String::new(), true, true),
        RowKind::Item { .. } => (String::new(), String::new(), String::new(), false, false),
    };
    Values::new()
        .text("row.number", &number)
        .text("row.title", title)
        .text("row.detail", &detail)
        .text("row.key", &key)
        .color("row.keycolour", key_colour(&key))
        .flag("row.here", here)
        .flag("row.section", section)
        .flag("button.hover", hover)
}

/// A plain numbered line (a session's track).
pub fn line_values(number: usize, title: &str, detail: &str) -> Values {
    Values::new()
        .text("row.number", &number.to_string())
        .text("row.title", title)
        .text("row.detail", detail)
        .text("row.key", "")
        .color("row.keycolour", key_colour(""))
        .flag("row.here", true)
        .flag("row.section", false)
        .flag("button.hover", false)
}

/// What a sidebar row binds.
pub fn side_values(label: &str, count: &str, on: bool, hover: bool) -> Values {
    Values::new()
        .text("place.label", label)
        .text("card.count", count)
        .flag("button.on", on)
        .flag("button.hover", hover)
}

/// What an icon binds.
pub fn icon_values(n: u8, ink: u8) -> Values {
    Values::new().num("icon.n", f64::from(n)).num("icon.ink", f64::from(ink))
}

/// What a round button binds.
pub fn round_values(primary: bool, hover: bool) -> Values {
    Values::new().flag("button.primary", primary).flag("button.hover", hover)
}

/// What a detail page's head binds: `colour` 0 to 5; `compact` a phone's.
pub fn hero_values(title: &str, kicker: &str, sub: &str, count: &str, colour: u8, compact: bool) -> Values {
    let initial: String = title.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    Values::new()
        .text("hero.initial", &initial)
        .text("hero.kicker", kicker)
        .text("hero.title", title)
        .text("hero.sub", sub)
        .text("hero.count", count)
        .num("hero.colour", f64::from(colour))
        .flag("hero.compact", compact)
}

/// A name's colour, 0 to 5, the same every time.
pub fn colour_of(name: &str) -> u8 {
    let sum = name
        .bytes()
        .fold(7u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(u32::from(byte)));
    u8::try_from(sum % 6).unwrap_or_default()
}

/// What a tab binds.
pub fn tab_values(label: &str, on: bool, hover: bool) -> Values {
    Values::new()
        .text("tab.label", label)
        .flag("button.on", on)
        .flag("button.hover", hover)
}

/// What a song's head binds.
pub fn song_head_values(song: &SongSheet) -> Values {
    Values::new()
        .text("song.number", &format!("{}/{}", song.number, song.of))
        .text("song.title", &song.title)
        .text("song.key", &song.key_and_tempo())
}

/// What a section of the progress bar binds.
pub fn segment_values(name: &str, on: bool) -> Values {
    Values::new()
        .text("segment.label", &section_short(name))
        .num("segment.colour", f64::from(section_colour(name)))
        .flag("button.on", on)
}

/// What a place on the rail binds: `icon` 0 Home, 1 the project.
pub fn place_values(label: &str, icon: u8, on: bool, hover: bool) -> Values {
    Values::new()
        .text("place.label", label)
        .num("place.icon", f64::from(icon))
        .flag("button.on", on)
        .flag("button.hover", hover)
}

/// The width a song's chart or lyrics gets in a Home `width` wide.
pub fn page_width(width: f64) -> f64 {
    if width <= PHONE_WIDTH {
        (width - 24.0).max(200.0)
    } else {
        (width - SIDEBAR_WIDTH - 80.0).clamp(200.0, 1000.0)
    }
}

type Draw<'a> = &'a dyn Fn(&str, Values) -> Element;

/// Home: `home` what every place lists, `at` where it is, and what the
/// page on top shows, read by the app as it's opened: `order` a setlist's
/// running order, `session` a session's facts, `song` the song on Chart or
/// Lyrics, `page` its chart or lyrics (the app's to draw). `width` is the
/// page's, for a phone's layout or a desktop's. Every press goes to
/// `on_does`.
#[component]
pub fn LauncherPage(
    home: Signal<Launcher>,
    at: Signal<Where>,
    order: Signal<Option<RunningOrder>>,
    session: Signal<Option<SessionFacts>>,
    song: Signal<Option<SongSheet>>,
    width: ReadSignal<f64>,
    page: Element,
    on_does: EventHandler<Does>,
) -> Element {
    let look = theme::current::use_look();
    let hover = use_signal(|| None::<Over>);
    let ink = theme::pages::paint_of(look.chrome.text);
    let draw = |role: &str, values: Values| {
        rsx! {
            Page { pages: look.pages.clone(), role: role.to_owned(), values, ink, style: "position:absolute; inset:0;" }
        }
    };
    let pressed = move |press: Press| {
        let does = launcher_model::press(&home.peek(), &at.peek(), order.peek().as_ref(), press);
        on_does.call(does);
    };
    let phone = width() <= PHONE_WIDTH;
    let here = at();
    let listed = home.read();
    let parts = Parts { draw: &draw, hover, phone };
    // The pages ported from old Studio's Dioxus app: the whole content
    // area, its own bar and scroll.
    let ported = match (here.top(), here.tab()) {
        (None, _) if here.place == Place::Sessions => Some(rsx! {
            pages::sessions::SessionsView {
                records: listed.records.clone(),
                sessions: listed.sessions.clone(),
                folder: listed.songs_folder.clone(),
                on_press: pressed,
            }
        }),
        (Some(Opened::Setlist(_)), Some(Tab::Setlist) | None) => Some(rsx! {
            pages::set::SetView { order: order(), today: listed.today, phone, on_press: pressed }
        }),
        _ => None,
    };
    let body = match (here.top(), here.tab()) {
        (None, _) => parts.place(&listed, here.place, pressed),
        (Some(Opened::Setlist(_)), Some(Tab::Chart | Tab::Lyrics)) => parts.song(song.read().as_ref(), &page, pressed),
        (Some(Opened::Setlist(_)), _) => parts.setlist(order.read().as_ref(), pressed),
        (Some(Opened::Session(_)), Some(Tab::Review)) => parts.review(session.read().as_ref(), pressed),
        (Some(Opened::Session(_)), _) => parts.album(session.read().as_ref(), pressed),
        (Some(Opened::Notes(_)), _) => parts.notes(order.read().as_ref(), pressed),
    };
    let foot = parts.foot(&here, pressed);
    let side = (!phone).then(|| parts.sidebar(&listed, &here, pressed));
    let drawer = (phone && here.drawer).then(|| {
        rsx! {
            div { style: "position:absolute; inset:0; z-index:5;", onclick: move |_| pressed(Press::Drawer(false)), {draw(SCRIM, Values::new())} }
            div { "data-home-drawer": "", style: "position:absolute; left:0; top:0; bottom:0; width:{SIDEBAR_WIDTH + 40.0}px; max-width:85%; z-index:6; display:flex;",
                {parts.sidebar(&listed, &here, pressed)}
            }
        }
    });
    let sheet = here.sheet.then(|| parts.more(pressed));
    let padding = if phone { "12px 12px" } else { "28px 40px" };
    rsx! {
        style { {STYLE} }
        style { {APP_STYLE} }
        style { {HOME_STYLE} }
        div {
            "data-home": "",
            "data-home-width": if phone { "phone" } else { "desktop" },
            style: "position:relative; flex:1 1 0px; min-width:0; min-height:0; height:100%; overflow:hidden;",
            {draw(GROUND, Values::new())}
            div {
                style: "position:absolute; inset:0; display:flex;",
                {side}
                div {
                    style: "position:relative; flex:1 1 0px; min-width:0; height:100%;",
                    if let Some(ported) = ported {
                        div { class: "content", "data-form": if phone { "phone" } else { "desktop" }, style: "position:absolute; inset:0;",
                            main { class: "stage", {ported} }
                        }
                    } else {
                    div {
                        "data-home-scroll": "",
                        style: "position:absolute; inset:0; overflow-y:auto;",
                        div {
                            style: "display:flex; flex-direction:column; gap:16px; padding:{padding}; padding-bottom:{FOOT_ROOM}px; max-width:1100px; box-sizing:border-box;",
                            {body}
                        }
                    }
                    }
                    {foot}
                }
            }
            {drawer}
            {sheet}
        }
    }
}

/// What every part needs: how to draw a page, the pointer, the width.
struct Parts<'a> {
    draw: Draw<'a>,
    hover: Signal<Option<Over>>,
    phone: bool,
}

impl Parts<'_> {
    /// A detail page's head: taller on a phone, its sub lines under the tile.
    fn hero_height(&self) -> f64 {
        if self.phone { HERO_HEIGHT + 8.0 } else { HERO_HEIGHT }
    }

    fn over(&self, what: Over) -> bool {
        (self.hover)() == Some(what)
    }

    /// An icon, 24 by 24, at its box's top left.
    fn icon(&self, n: u8, ink: u8, left: f64, top: f64) -> Element {
        rsx! {
            div { style: "position:absolute; left:{left}px; top:{top}px; width:24px; height:24px; pointer-events:none;", {(self.draw)(ICON, icon_values(n, ink))} }
        }
    }

    /// A round button `size` across, its icon in its middle.
    fn round(&self, label: &str, n: u8, primary: bool, size: f64, what: Over, act: impl Fn() + 'static) -> Element {
        let mut hover = self.hover;
        let press = what.press();
        let ink = if primary { ON_ACCENT } else { BRIGHT };
        let middle = size / 2.0 - 12.0;
        rsx! {
            div {
                "data-home-press": press,
                title: "{label}",
                style: "position:relative; flex:none; width:{size}px; height:{size}px; cursor:pointer;",
                onmouseenter: move |_| hover.set(Some(what)),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| act(),
                {(self.draw)(ROUND, round_values(primary, self.over(what)))}
                {self.icon(n, ink, middle, middle)}
            }
        }
    }

    /// A list's name.
    fn heading(&self, text: &str) -> Element {
        rsx! {
            div { style: "position:relative; flex:none; height:{HEADING_HEIGHT}px;", {(self.draw)(HEADING, Values::new().text("heading.text", text))} }
        }
    }

    /// A card that says something.
    fn say(&self, title: &str, text: &str, more: &str) -> Element {
        rsx! {
            div { "data-home-say": "", style: "position:relative; flex:none; height:{EMPTY_HEIGHT}px; max-width:720px;", {(self.draw)(EMPTY, say_values(title, text, more))} }
        }
    }

    /// A place's title, and on a phone the drawer's button before it.
    fn title(&self, title: &str, detail: &str, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let drawer = self.phone.then(|| {
            self.round("Places", icon::DRAWER, false, 40.0, Over::Drawer, move || {
                pressed(Press::Drawer(true))
            })
        });
        rsx! {
            div { style: "display:flex; gap:12px; align-items:center;",
                {drawer}
                div { style: "position:relative; flex:1 1 0px; min-width:0; height:{TITLE_HEIGHT}px;", {(self.draw)(TITLE, title_values(title, detail))} }
            }
        }
    }

    /// A detail page's bar: Back.
    fn back(&self, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        rsx! {
            div { style: "display:flex;", {self.round("Back", icon::BACK, false, 40.0, Over::Back, move || pressed(Press::Back))} }
        }
    }

    /// The place showing, nothing opened over it.
    fn place(&self, home: &Launcher, place: Place, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        match place {
            Place::Home => self.home(home, pressed),
            Place::Sessions => self.sessions(home, pressed),
            Place::Setlists => self.setlists(home, pressed),
            Place::Signal => self.signal(home, pressed),
        }
    }

    /// Home: today, New project, the setlist next up, the projects to
    /// jump back into, and what's in the library (each a place); or how to
    /// start.
    fn home(&self, home: &Launcher, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let mut hover = self.hover;
        let new_project = rsx! {
            div {
                "data-home-press": "new-project",
                title: "An empty project, no tracks, in your songs' folder ({NEW_PROJECT_KEY} anywhere)",
                style: "position:relative; flex:none; width:240px; height:{BUTTON_HEIGHT}px; cursor:pointer;",
                onmouseenter: move |_| hover.set(Some(Over::New)),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| pressed(Press::NewProject),
                {(self.draw)(BUTTON, button_values("New project", NEW_PROJECT_KEY, true, self.over(Over::New)))}
            }
        };
        let today = home
            .today
            .map_or_else(|| format!("Songs in {}", home.songs_folder), launcher_model::day_words);
        let next = home.next_up().map(|next| {
            let at = next.at;
            rsx! {
                {self.heading("Next up")}
                div {
                    "data-home-next": "{next.name}",
                    style: "position:relative; flex:none; height:{self.hero_height()}px; max-width:760px; cursor:pointer;",
                    onclick: move |_| pressed(Press::Setlist(at)),
                    {(self.draw)(HERO, hero_values(&next.name, &next.when, &next.detail, &songs_words(next.songs), colour_of(&next.name), self.phone))}
                }
            }
        });
        let start = if home.is_empty() {
            rsx! {
                div { "data-home-empty": "", style: "position:relative; flex:none; height:{EMPTY_HEIGHT}px; max-width:720px;", {(self.draw)(EMPTY, empty_values(home))} }
            }
        } else {
            rsx! {
                {self.heading("Jump back in")}
                div {
                    "data-home-list": "recent",
                    style: "display:flex; flex-wrap:wrap; gap:8px;",
                    if home.recent.is_empty() {
                        div { style: "flex:1 1 280px; display:flex;", {self.card_none("Projects you open or make show here")} }
                    }
                    for (n, recent) in home.recent.iter().enumerate().take(6) {
                        div {
                            key: "{recent.path}",
                            "data-home-recent": "{recent.title}",
                            title: "{recent.path}",
                            style: "position:relative; flex:1 1 280px; max-width:420px; height:{CARD_HEIGHT}px; cursor:pointer;",
                            onmouseenter: move |_| hover.set(Some(Over::Recent(n))),
                            onmouseleave: move |_| hover.set(None),
                            onclick: move |_| pressed(Press::Recent(n)),
                            {(self.draw)(CARD, card_values(&recent.title, &recent.path, "", self.over(Over::Recent(n))))}
                        }
                    }
                }
            }
        };
        let signal = &home.signal;
        let library = [
            (
                Place::Sessions,
                count_words(home.sessions.len(), "session", "sessions"),
                home.songs_folder.clone(),
            ),
            (
                Place::Setlists,
                count_words(home.setlists.iter().filter(|card| !card.studio).count(), "setlist", "setlists"),
                home.setlists_folder.clone(),
            ),
            (
                Place::Signal,
                format!(
                    "{} · {}",
                    count_words(signal.rigs.len(), "rig", "rigs"),
                    count_words(signal.presets.len(), "preset", "presets")
                ),
                signal.folder.clone(),
            ),
        ];
        rsx! {
            {self.title("Home", &today, pressed)}
            div { style: "display:flex; gap:12px; flex-wrap:wrap;", {new_project} }
            {next}
            {start}
            {self.heading("In your library")}
            div {
                "data-home-list": "library",
                style: "display:flex; flex-wrap:wrap; gap:8px;",
                for (place, count, folder) in library {
                    div {
                        key: "{place.name()}",
                        "data-home-library": place.name(),
                        title: "{folder}",
                        style: "position:relative; flex:1 1 200px; max-width:320px; height:{CARD_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::Library(place))),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Place(place)),
                        {(self.draw)(CARD, card_values(place.name(), &count, "", self.over(Over::Library(place))))}
                    }
                }
            }
        }
    }

    fn card_none(&self, text: &str) -> Element {
        rsx! {
            div { style: "position:relative; flex:none; width:100%; height:{CARD_HEIGHT}px;", {(self.draw)(CARD, card_values("Nothing yet", text, "", false))} }
        }
    }

    fn setlist_cards(&self, home: &Launcher, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let mut hover = self.hover;
        rsx! {
            if home.setlists.is_empty() {
                {self.card_none(&format!("Setlists in {} show here", home.setlists_folder))}
            }
            for (n, card) in home.setlists.iter().enumerate().filter(|(_, card)| !card.studio) {
                div {
                    key: "{card.id.0}",
                    "data-home-setlist": "{card.name}",
                    style: "position:relative; flex:none; height:{CARD_HEIGHT}px; cursor:pointer;",
                    onmouseenter: move |_| hover.set(Some(Over::Setlist(n))),
                    onmouseleave: move |_| hover.set(None),
                    onclick: move |_| pressed(Press::Setlist(n)),
                    {(self.draw)(CARD, card_values(&card.name, &card.detail, &songs_words(card.songs), self.over(Over::Setlist(n))))}
                }
            }
        }
    }

    /// Sessions: every session folder in the songs' folder.
    fn sessions(&self, home: &Launcher, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let mut hover = self.hover;
        rsx! {
            {self.title("Sessions", &format!("Sessions in {}", home.songs_folder), pressed)}
            div {
                "data-home-list": "sessions",
                style: "display:flex; flex-direction:column; gap:4px; max-width:760px;",
                if home.sessions.is_empty() {
                    {self.card_none(&format!("Sessions in {} show here", home.songs_folder))}
                }
                for (n, card) in home.sessions.iter().enumerate() {
                    div {
                        key: "{card.path}",
                        "data-home-session": "{card.title}",
                        style: "position:relative; flex:none; height:{CARD_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::Session(n))),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Session(n)),
                        {(self.draw)(CARD, card_values(&card.title, &card.path, "", self.over(Over::Session(n))))}
                    }
                }
            }
        }
    }

    /// Setlists: every setlist.
    fn setlists(&self, home: &Launcher, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        rsx! {
            {self.title("Setlists", &format!("Setlists in {}", home.setlists_folder), pressed)}
            div { "data-home-list": "all-setlists", style: "display:flex; flex-direction:column; gap:4px; max-width:760px;", {self.setlist_cards(home, pressed)} }
        }
    }

    /// Signal: the rigs, then the other presets.
    fn signal(&self, home: &Launcher, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let signal = &home.signal;
        let line = |title: &str, detail: &str| {
            rsx! {
                div { style: "position:relative; flex:none; height:{CARD_HEIGHT}px;", {(self.draw)(CARD, card_values(title, detail, "", false))} }
            }
        };
        rsx! {
            {self.title("Signal", &format!("Presets in {}", signal.folder), pressed)}
            div {
                "data-home-list": "signal",
                style: "display:flex; flex-direction:column; gap:4px; max-width:760px;",
                {self.heading("Rigs")}
                if signal.rigs.is_empty() {
                    {self.card_none("A chain saved as a preset is a rig, and shows here")}
                }
                for rig in &signal.rigs {
                    {line(rig, "Rig: a whole chain")}
                }
                {self.heading("Presets")}
                if signal.presets.is_empty() {
                    {self.card_none("Blocks, modules and layers saved as presets show here")}
                }
                for (name, level) in &signal.presets {
                    {line(name, level)}
                }
            }
        }
    }

    /// A setlist's page: its head and its running order.
    fn setlist(&self, order: Option<&RunningOrder>, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let Some(order) = order else {
            return rsx! {
                {self.back(pressed)}
                {self.say("This setlist doesn't read", "Its file may have been moved or broken.", "")}
            };
        };
        let mut hover = self.hover;
        let rows = order.rows.clone();
        rsx! {
            {self.back(pressed)}
            div { style: "position:relative; flex:none; height:{self.hero_height()}px;",
                {(self.draw)(HERO, hero_values(&order.name, &order.detail, &order.venue, &songs_words(order.songs().len()), colour_of(&order.name), self.phone))}
            }
            div {
                "data-home-list": "running-order",
                style: "display:flex; flex-direction:column; gap:2px; max-width:760px;",
                for row in rows {
                    {
                        let entry = row.entry;
                        let height = if matches!(row.what, RowKind::Section) { SECTION_HEIGHT } else { ROW_HEIGHT };
                        let cursor = if row.what.is_here() { "pointer" } else { "default" };
                        rsx! {
                            div {
                                key: "{entry.0}",
                                "data-home-song": "{row.title}",
                                style: "position:relative; flex:none; height:{height}px; cursor:{cursor};",
                                onmouseenter: move |_| hover.set(Some(Over::Row(entry))),
                                onmouseleave: move |_| hover.set(None),
                                onclick: move |_| pressed(Press::Song(entry)),
                                {(self.draw)(ROW, row_values(&row.what, &row.title, self.over(Over::Row(entry))))}
                            }
                        }
                    }
                }
            }
        }
    }

    /// A song's chart or lyrics: its head, its sections, the app's page.
    fn song(&self, song: Option<&SongSheet>, page: &Element, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let Some(song) = song else {
            return rsx! {
                {self.back(pressed)}
                {self.say("No songs in this set", "A setlist with songs shows each one's chart and lyrics here.", "")}
            };
        };
        let sections = song.sections.clone();
        rsx! {
            div { style: "display:flex; align-items:center; gap:0;",
                div { style: "position:relative; flex:1 1 0px; min-width:0; height:40px;",
                    {(self.draw)(SONG_HEAD, song_head_values(song))}
                    div { style: "position:absolute; left:0; top:0;", {self.round("Back", icon::BACK, false, 40.0, Over::Back, move || pressed(Press::Back))} }
                }
            }
            if !sections.is_empty() {
                div { "data-home-progress": "", style: "display:flex; height:22px;",
                    for (n, (name, bars)) in sections.iter().enumerate() {
                        div { key: "{n}", style: "position:relative; flex:{bars.max(&1)} 1 0px; min-width:18px;",
                            {(self.draw)(SEGMENT, segment_values(name, n == 0))}
                        }
                    }
                }
            }
            div { "data-home-sheet-page": "", style: "display:flex; justify-content:center;", {page.clone()} }
        }
    }

    /// A session's Album: what its file says, its tracks.
    fn album(&self, facts: Option<&SessionFacts>, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let Some(facts) = facts else {
            return rsx! { {self.back(pressed)} {self.say("This session isn't there", "Its folder may have been moved.", "")} };
        };
        let sub = [facts.key.clone(), facts.tempo.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let tracks = facts.tracks.clone();
        rsx! {
            {self.back(pressed)}
            div { style: "position:relative; flex:none; height:{self.hero_height()}px;",
                {(self.draw)(HERO, hero_values(&facts.title, "Session", &sub, &count_words(facts.tracks.len(), "track", "tracks"), colour_of(&facts.title), self.phone))}
            }
            if let Some(why) = &facts.unread {
                {self.say("Its session didn't read", why, &facts.path)}
            }
            if !facts.sections.is_empty() {
                {self.heading("Sections")}
                div { style: "display:flex; height:22px; gap:0; max-width:760px;",
                    for (n, name) in facts.sections.iter().enumerate() {
                        div { key: "{n}", style: "position:relative; flex:1 1 0px; min-width:18px;", {(self.draw)(SEGMENT, segment_values(name, false))} }
                    }
                }
            }
            {self.heading("Tracks")}
            div { "data-home-list": "tracks", style: "display:flex; flex-direction:column; gap:2px; max-width:760px;",
                if tracks.is_empty() && facts.unread.is_none() {
                    {self.card_none("An empty session: no tracks yet")}
                }
                for (n, name) in tracks.iter().enumerate() {
                    div { key: "{n}", style: "position:relative; flex:none; height:{ROW_HEIGHT}px;", {(self.draw)(ROW, line_values(n + 1, name, ""))} }
                }
            }
        }
    }

    /// A session's Review: nothing to review until versions are shared.
    fn review(&self, facts: Option<&SessionFacts>, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let title = facts.map(|facts| facts.title.clone()).unwrap_or_default();
        rsx! {
            {self.back(pressed)}
            {self.title(&title, "Review", pressed)}
            {self.say("Nothing to review yet", "The versions of this session people share, and their comments, show here.", "Sharing versions for review isn't in this build yet.")}
        }
    }

    /// A setlist's notes, where and when.
    fn notes(&self, order: Option<&RunningOrder>, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let (name, venue, notes) = order
            .map(|order| (order.name.clone(), order.venue.clone(), order.notes.clone()))
            .unwrap_or_default();
        let notes = if notes.is_empty() {
            "No notes for this set.".to_owned()
        } else {
            notes
        };
        let venue = if venue.is_empty() {
            "No venue or times set.".to_owned()
        } else {
            venue
        };
        rsx! {
            {self.back(pressed)}
            {self.title(&name, "Notes", pressed)}
            {self.say("Notes", &notes, &venue)}
        }
    }

    /// The foot: a detail page's tabs and its round primary button; on a
    /// phone at a place, the places and New project; on Chart and Lyrics,
    /// the transport over them.
    fn foot(&self, at: &Where, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let mut hover = self.hover;
        let (tabs, primary): (Vec<(Element, f64)>, Option<Element>) = match at.top() {
            Some(top) if !top.tabs().is_empty() => {
                let showing = at.tab();
                let tabs = top
                    .tabs()
                    .iter()
                    .map(|&tab| {
                        let on = showing == Some(tab) || (tab == Tab::More && at.sheet);
                        let element = rsx! {
                            div {
                                "data-home-tab": tab.name(),
                                style: "position:relative; flex:1 1 0px; height:48px; cursor:pointer;",
                                onmouseenter: move |_| hover.set(Some(Over::Tab(tab))),
                                onmouseleave: move |_| hover.set(None),
                                onclick: move |_| pressed(Press::Tab(tab)),
                                {(self.draw)(TAB, tab_values(tab.name(), on, self.over(Over::Tab(tab))))}
                                div { style: "position:absolute; left:50%; top:5px; margin-left:-12px; width:24px; height:24px;",
                                    {self.icon(tab_icon(tab), if on { BRIGHT } else { DIM }, 0.0, 0.0)}
                                }
                            }
                        };
                        (element, 80.0)
                    })
                    .collect();
                let primary = top
                    .primary()
                    .map(|label| self.round(label, icon::PLAY, true, PILL_HEIGHT, Over::Primary, move || pressed(Press::Primary)));
                (tabs, primary)
            }
            Some(_) => (Vec::new(), None),
            None if self.phone => {
                let tabs = PLACES
                    .iter()
                    .map(|&place| {
                        let on = at.place == place;
                        let element = rsx! {
                            div {
                                "data-home-place": place.name(),
                                style: "position:relative; flex:1 1 0px; height:48px; cursor:pointer;",
                                onmouseenter: move |_| hover.set(Some(Over::Place(place))),
                                onmouseleave: move |_| hover.set(None),
                                onclick: move |_| pressed(Press::Place(place)),
                                {(self.draw)(TAB, tab_values(place.name(), on, self.over(Over::Place(place))))}
                                div { style: "position:absolute; left:50%; top:5px; margin-left:-12px; width:24px; height:24px;",
                                    {self.icon(place_icon(place), if on { BRIGHT } else { DIM }, 0.0, 0.0)}
                                }
                            }
                        };
                        (element, 80.0)
                    })
                    .collect();
                let new = self.round("New project", icon::NEW, true, PILL_HEIGHT, Over::NewRound, move || {
                    pressed(Press::NewProject);
                });
                (tabs, Some(new))
            }
            None => (Vec::new(), None),
        };
        let transport = matches!(at.tab(), Some(Tab::Chart | Tab::Lyrics)).then(|| {
            rsx! {
                div { "data-home-transport": "", style: "position:relative; height:{PILL_HEIGHT}px; width:100%; max-width:420px; display:flex; align-items:center; justify-content:space-around;",
                    {(self.draw)(PILL, Values::new())}
                    {self.round("The song before", icon::PREVIOUS, false, 40.0, Over::Previous, move || pressed(Press::Step(-1)))}
                    {self.round("Play the set from this song", icon::PLAY, false, 46.0, Over::PlaySong, move || pressed(Press::PlaySong))}
                    {self.round("The song after", icon::NEXT, false, 40.0, Over::Next, move || pressed(Press::Step(1)))}
                }
            }
        });
        if tabs.is_empty() && primary.is_none() && transport.is_none() {
            return rsx! {};
        }
        let pill_width: f64 = tabs.iter().map(|(_, width)| width).sum::<f64>() + 8.0;
        rsx! {
            div {
                "data-home-foot": "",
                style: "position:absolute; left:12px; right:12px; bottom:14px; display:flex; flex-direction:column; align-items:center; gap:10px; pointer-events:none;",
                if let Some(transport) = transport {
                    div { style: "pointer-events:auto; width:100%; display:flex; justify-content:center;", {transport} }
                }
                div { style: "display:flex; gap:10px; align-items:center; pointer-events:auto; max-width:100%;",
                    if !tabs.is_empty() {
                        div { "data-home-pill": "", style: "position:relative; width:{pill_width}px; max-width:calc(100vw - 90px); height:{PILL_HEIGHT}px; display:flex; align-items:center; padding:0 4px; box-sizing:border-box;",
                            {(self.draw)(PILL, Values::new())}
                            for (n, (tab, _)) in tabs.into_iter().enumerate() {
                                div { key: "{n}", style: "position:relative; flex:1 1 0px; display:flex;", {tab} }
                            }
                        }
                    }
                    {primary}
                }
            }
        }
    }

    /// The places down the left (the drawer on a phone): each with its
    /// count, the setlists under them, and the project open.
    fn sidebar(&self, home: &Launcher, at: &Where, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let mut hover = self.hover;
        let showing_setlist = match at.stack.first() {
            Some(Opened::Setlist(id) | Opened::Notes(id)) => Some(id.clone()),
            Some(Opened::Session(_)) | None => None,
        };
        let row = |label: &str, count: String, on: bool, what: Over, n: u8| {
            let over = self.over(what);
            (label.to_owned(), count, on, what, n, over)
        };
        let places: Vec<_> = PLACES
            .iter()
            .map(|&place| {
                let count = home.count(place).map(|n| n.to_string()).unwrap_or_default();
                (
                    place,
                    row(place.name(), count, at.place == place, Over::Place(place), place_icon(place)),
                )
            })
            .collect();
        rsx! {
            div {
                "data-home-sidebar": "",
                style: "position:relative; flex:none; width:{SIDEBAR_WIDTH}px; height:100%; overflow-y:auto; padding:18px 10px; box-sizing:border-box; display:flex; flex-direction:column; gap:2px;",
                {(self.draw)(RAIL, Values::new())}
                for (place, (label, count, on, what, n, over)) in places {
                    div {
                        key: "{label}",
                        "data-home-place": "{label}",
                        style: "position:relative; flex:none; height:{SIDE_ROW_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(what)),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Place(place)),
                        {(self.draw)(SIDE_ROW, side_values(&label, &count, on, over))}
                        {self.icon(n, if on { BRIGHT } else { DIM }, 12.0, 8.0)}
                    }
                }
                if !home.setlists.is_empty() {
                    div { style: "height:10px; flex:none;" }
                    {self.heading("Setlists")}
                }
                for (n, card) in home.setlists.iter().enumerate().filter(|(_, card)| !card.studio).take(8) {
                    div {
                        key: "{card.id.0}",
                        "data-home-side-setlist": "{card.name}",
                        style: "position:relative; flex:none; height:{SIDE_ROW_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::Setlist(n))),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Setlist(n)),
                        {(self.draw)(SIDE_ROW, side_values(&card.name, &card.songs.to_string(), showing_setlist.as_ref() == Some(&card.id), self.over(Over::Setlist(n))))}
                        {self.icon(icon::SETLISTS, DIM, 12.0, 8.0)}
                    }
                }
                if let Some(project) = &home.project {
                    div { style: "height:10px; flex:none;" }
                    {self.heading("Open")}
                    div {
                        "data-home-press": "project",
                        title: "Back into {project}",
                        style: "position:relative; flex:none; height:{SIDE_ROW_HEIGHT}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::Project)),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::Project),
                        {(self.draw)(SIDE_ROW, side_values(project, "", false, self.over(Over::Project)))}
                        {self.icon(icon::PROJECT, DIM, 12.0, 8.0)}
                    }
                }
            }
        }
    }

    /// The More sheet, up from the foot.
    fn more(&self, pressed: impl Fn(Press) + Copy + 'static) -> Element {
        let mut hover = self.hover;
        let height = 64.0 + SIDE_ROW_HEIGHT * 1.2 * MORE.len() as f64 + 24.0;
        rsx! {
            div { style: "position:absolute; inset:0; z-index:5;", onclick: move |_| pressed(Press::Back), {(self.draw)(SCRIM, Values::new())} }
            div {
                "data-home-more-sheet": "",
                style: "position:absolute; left:0; right:0; bottom:0; margin:0 auto; max-width:480px; height:{height}px; z-index:6; display:flex; flex-direction:column; padding:56px 14px 0; box-sizing:border-box;",
                div { style: "position:absolute; inset:0;", {(self.draw)(SHEET, Values::new().text("sheet.title", "More for this set"))} }
                for more in MORE {
                    div {
                        key: "{more.name()}",
                        "data-home-more": more.name(),
                        style: "position:relative; flex:none; height:{SIDE_ROW_HEIGHT * 1.2}px; cursor:pointer;",
                        onmouseenter: move |_| hover.set(Some(Over::More(more))),
                        onmouseleave: move |_| hover.set(None),
                        onclick: move |_| pressed(Press::More(more)),
                        {(self.draw)(SIDE_ROW, side_values(more.name(), "", false, self.over(Over::More(more))))}
                        {self.icon(more_icon(more), BRIGHT, 12.0, 12.0)}
                    }
                }
            }
        }
    }
}

/// The places down a project's window's left: Home, lit when `at_home`;
/// and the project open, named `project`, when there is one, lit when not
/// at Home.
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
                title: "Home: new project, sessions, setlists, signal",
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
