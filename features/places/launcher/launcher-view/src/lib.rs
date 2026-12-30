//! The Launcher on screen (#985), after the launcher prototype (old
//! Studio's `docs/design/launcher/prototype`): four places (Home,
//! Sessions, Setlists, Signal), a stack of detail pages over them, each
//! with its own tabs at the foot (a setlist's Setlist · Chart · Lyrics ·
//! More and its round **Listen**; a session's Album · Review and
//! **Play the latest versions**), and the More sheet.
//!
//! One page for every width, drawn from one [`Where`]: at a desktop's
//! width the places are a sidebar down the left; at a phone's
//! ([`PHONE_WIDTH`] and under) they're a tab pill at the foot, and the
//! sidebar is a drawer. A detail page's tabs are the pill at either. No
//! page has a fixed measure: its grids take as many columns as fit.
//!
//! [`LauncherPage`] picks the page and the frame round it; a song's chart
//! or lyrics is the app's (`page`), drawn into the room it leaves. Every
//! press is [`launcher_model::press`]'s, handed to `on_does` as a
//! [`Does`]: where to go, for the app to keep, or something for it to do.
//! Nothing here opens or writes anything.
//!
//! [`PlaceRail`]: down a project's window's left, the Launcher and the
//! project.
//!
//! All Dioxus and CSS: old Studio's sheets (`assets/style.css`,
//! `app.css`) and the Launcher's own (`launcher.css`, `sessions.css`).

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_editing;

mod chrome;
pub mod editing;
pub mod folders;
mod icons;
#[allow(dead_code)]
mod look;
pub use look::str_hue as cover_hue;
mod pages {
    pub mod detail;
    pub mod every;
    pub mod fixture_test;
    pub mod home;
    pub mod mode;
    pub mod sessions;
    pub mod set;
    pub mod set_over;
    pub mod set_sheets;
    pub mod shared;
    pub mod shows;
}
mod pieces;
pub use pieces::Cover;
/// The generated song art, also used outside the launcher on Listen.
pub const COVER_STYLE: &str = include_str!("../assets/cover.css");
pub mod theme;

pub use chrome::PlaceRail;

/// Old Studio's sheets (`apps/studio/assets/style.css` and `app.css`,
/// 6985ad98f), as they were, and what the rewrite adds to them.
const STYLE: &str = include_str!("../assets/style.css");
const APP_STYLE: &str = include_str!("../assets/app.css");
const HOME_STYLE: &str = include_str!("../assets/home.css");
const LAUNCHER_STYLE: &str = include_str!("../assets/launcher.css");
const SESSIONS_STYLE: &str = include_str!("../assets/sessions.css");

use dioxus::prelude::*;
use launcher_model::navigation::{App, Opened, Place, Tab, TabSet, Where};
use launcher_model::{Does, Launcher, Press, RunningOrder, SessionFacts, SongSheet};
use setlist::SetlistId;

pub use chrome::{ChoosingSet, NoSetPanel, tab_icon};
use chrome::{Foot, MoreSheet, SetChoice, SetOpen, SetsSheet, Sidebar};
pub use chrome::{NowPlaying, NowPress, shows_now_playing};
pub use icons::{I, Icon};
use pages::detail::{AlbumView, NotesView, ReviewView, SongView};
pub use pages::fixture_test::{FixturePicker, FixtureTester};
pub use pages::home::AlsoOnHome;
pub use pages::sessions::{LibraryBody, LibraryTools, PhoneHome};

#[derive(Clone, Copy)]
struct ReturnToSong(Callback<()>);

/// Devices that offer sessions to this launcher. The host handles the connection.
#[derive(Clone, Copy)]
pub struct OtherSessions {
    pub create_here: bool,
    pub list: Memo<OtherList>,
    pub settings: Callback<(), Element>,
    pub set: &'static str,
    pub open: Callback<launcher_model::OnDevice>,
    pub copy: Callback<launcher_model::OnDevice>,
    pub new: Callback<(String, String, f64)>,
    pub leave: Callback<()>,
    pub pause: Callback<()>,
}

#[derive(Clone, Default, PartialEq)]
pub struct OtherList {
    pub rows: Vec<launcher_model::SessionCard>,
    pub places: Vec<(String, String)>,
    pub current: Option<(String, u64)>,
    pub problem: Option<String>,
}
use pages::home::{HomeView, LightShowsView, SignalView};
pub use pages::mode::{ModeSwitch, with_setting};
pub use pages::shared::{
    BuskShared, FEED_ASPECT, LinkChip, Picked, RemoteBusk, RigAddresses, RigTest, feed_height, now_ms, set_clock_offset, use_busk, use_send,
};
use pages::shows::{SetlistsView, ShowView};

/// At this width and under, the Launcher is a phone's: the places a pill
/// at the foot, the sidebar a drawer.
pub const PHONE_WIDTH: f64 = 720.0;

/// The sidebar's width.
pub const SIDEBAR_WIDTH: f64 = 248.0;
/// The rail's width, logical px.
pub const RAIL_WIDTH: f64 = 64.0;

/// New project's key, as its button says.
pub const NEW_PROJECT_KEY: &str = "Ctrl+N";

/// Where a script points in the Launcher.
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
    ("Listen", "[data-home-press=primary]"),
    ("Open the set", "[data-home-press=open-the-set]"),
    ("the primary button", "[data-home-press=primary]"),
    ("Back", "[data-home-press=back]"),
    ("the drawer button", "[data-home-press=drawer]"),
    ("the next song", "[data-home-press=next]"),
    ("the previous song", "[data-home-press=previous]"),
    ("the Home place", "[data-place=home]"),
    ("the project place", "[data-place=project]"),
];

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

/// The width a song's chart or lyrics gets in a Launcher `width` wide: the
/// page beside the sidebar, less its gutters; a sheet of paper, so never
/// wider than one reads.
pub fn page_width(width: f64) -> f64 {
    if width <= PHONE_WIDTH {
        // A phone's chart is the page edge to edge.
        width.max(200.0)
    } else {
        (width - SIDEBAR_WIDTH - 80.0).clamp(200.0, 1000.0)
    }
}

/// What the page the app draws into the Launcher is given of it: the
/// places, where it is, the set's running order, and its presses (a song
/// stepped, play, a set loaded). For a page with its own foot
/// ([`LauncherPage`]'s `foot` off).
#[derive(Clone, Copy, PartialEq)]
pub struct InLauncher {
    pub home: Signal<Launcher>,
    pub at: Signal<Where>,
    pub order: Signal<Option<RunningOrder>>,
    pub press: EventHandler<Press>,
}

impl InLauncher {
    /// The song showing and its set, by name; empty for none.
    #[must_use]
    pub fn names(self) -> (String, String) {
        let at = self.at.read();
        let order = self.order.read();
        let set = set_name(&at, order.as_ref()).unwrap_or_default();
        let song = if set.is_empty() {
            None
        } else {
            order
                .as_ref()
                .and_then(|order| order.songs().get(at.song).map(|row| row.title.clone()))
        };
        (song.unwrap_or_default(), set)
    }
}

/// The Launcher: `home` what every place lists, `at` where it is, and what
/// the page on top shows, read by the app as it's opened: `order` a
/// setlist's running order, `session` a session's facts, `song` the song
/// on Chart or Lyrics, `page` its chart or lyrics, or on an Ignition tab
/// (`ignition-pages`: the stage's feed and that tab's controls; the app's to
/// draw).
/// `width` is the page's, for a phone's layout or a desktop's. Every press
/// goes to `on_does`.
/// In a window drawn still (a headless look, a gallery's shot): pages
/// shown as they rest, their ways in (slides, fades) at their end. A drawn
/// frame doesn't advance animations, so it would catch each at its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Still;

#[component]
pub fn LauncherPage(
    home: Signal<Launcher>,
    at: Signal<Where>,
    order: Signal<Option<RunningOrder>>,
    session: Signal<Option<SessionFacts>>,
    song: Signal<Option<SongSheet>>,
    width: ReadSignal<f64>,
    page: Element,
    #[props(default)] start: Option<Element>,
    on_does: EventHandler<Does>,
    /// The set showing is playing (the transport shows Pause).
    #[props(default)]
    playing: bool,
    /// Listening with the guide.
    #[props(default)]
    guide: bool,
    /// A song's progress bar on Chart and Lyrics, the app's to draw (else
    /// its sections as a strip); on Ignition's tabs, over the transport.
    #[props(default)]
    progress: Option<Element>,
    /// The song the engine has: the now-playing bar over the pill on a
    /// phone's places and Overview tabs; its presses to `on_now`.
    #[props(default)]
    now: Option<NowPlaying>,
    #[props(default)] on_now: Option<EventHandler<NowPress>>,
    /// Laid over the whole page (Ignition starting: [`IgnitionStarting`]).
    #[props(default)]
    over: Option<Element>,
    /// The window's title bar shows the set open and switches it (the
    /// desktop's setlist bar, drawn past a phone's width): the foot's set
    /// button only when none is open there.
    #[props(default)]
    set_in_title: bool,
    /// The Launcher's own foot (the pill, the transport). Off: the page has
    /// its own, pressing through [`InLauncher`].
    #[props(default = true)]
    foot: bool,
    /// Its places can be gone to from its bar on a phone. Off: a panel in an
    /// app whose own window goes to them.
    #[props(default = true)]
    places: bool,
    /// The Session set's pages are a thumb's (`session-touch`), on a phone
    /// or a tablet: laid out as a phone at any width, with a foot of their
    /// own.
    #[props(default)]
    touch: bool,
    /// The tabs this app has no page for: not in the pill.
    #[props(default)]
    without: Vec<Tab>,
) -> Element {
    let others = try_use_context::<OtherSessions>();
    let browse = use_context_provider(pages::sessions::Browse::new);
    let mut library = use_hook(|| PhoneHome::new(browse));
    let integrated = touch && at.read().app == App::Session && start.is_some();
    let opened = at.read().set() == Some(TabSet::Session);
    // Follow direct links at the root. While a song is open, its route
    // stays put and the places pill navigates only the library above it.
    let root_place = (integrated && at.read().top().is_none()).then(|| at.read().place);
    use_effect(use_reactive!(|root_place| {
        if let Some(place) = root_place {
            library.select(place);
        }
    }));
    let identity = order
        .read()
        .as_ref()
        .map(|order| (order.id.clone(), order.rows.first().map(|row| row.title.clone())));
    use_effect(use_reactive!(|identity| {
        if identity.is_some() {
            library.visible.set(false);
        }
    }));
    use_context_provider(|| {
        ReturnToSong(Callback::new(move |()| {
            if let Some(other) = others {
                let here = at.peek().clone();
                let set = Opened::Setlist(SetlistId(other.set.to_owned()));
                on_does.call(Does::Go(Where::at(here.place).within(here.app).push(set).show_tab(Tab::Session)));
            }
        }))
    });
    let on_press = use_callback(move |press: Press| {
        let press = match press {
            Press::Place(place) if integrated && at.peek().set() == Some(TabSet::Session) => {
                library.select(place);
                library.visible.set(true);
                return;
            }
            Press::Back if integrated && at.peek().set() == Some(TabSet::Session) && !at.peek().sheet => {
                library.visible.set(true);
                return;
            }
            Press::Session(index) if integrated => {
                let card = home.peek().sessions.get(index).cloned();
                if let Some(card) = card {
                    if order.peek().as_ref().is_some_and(|order| order.id == card.single_id()) {
                        library.visible.set(false);
                        return;
                    }
                    if cfg!(target_arch = "wasm32")
                        && let Some(other) = others
                        && other.list.peek().current.is_some()
                    {
                        other.leave.call(());
                    }
                    on_does.call(Does::Open(card.path));
                }
                return;
            }
            Press::Setlist(set) if integrated && home.peek().setlists.get(set).is_some_and(|s| s.songs > 0) => {
                library.visible.set(false);
                let id = home.peek().setlists[set].id.clone();
                let here = at.peek().clone();
                let next = here
                    .show_place(launcher_model::navigation::Place::Setlists)
                    .push(Opened::Setlist(id))
                    .show_tab(Tab::Session);
                on_does.call(Does::Go(next));
                return;
            }
            other => other,
        };
        if let Some(other) = others
            && matches!(press, Press::Back)
        {
            let here = at.peek().clone();
            if !here.sheet && !here.drawer && matches!(here.top(), Some(Opened::Setlist(id)) if id.0 == other.set) {
                on_does.call(Does::Go(Where {
                    stack: Vec::new(),
                    tab: None,
                    song: 0,
                    ..here
                }));
                return;
            }
        }
        if let Some(other) = others
            && cfg!(target_arch = "wasm32")
            && matches!(press, Press::Session(_) | Press::Recent(_) | Press::NewProject | Press::Song(_))
            && other.list.peek().current.is_some()
        {
            other.leave.call(());
        }
        let does = launcher_model::press(&home.peek(), &at.peek(), order.peek().as_ref(), press);
        on_does.call(does);
    });
    let here = at();
    // Pressed with a finger: every page's buttons are a thumb's.
    let finger = touch;
    let touch = touch && here.set() == Some(TabSet::Session);
    let phone = width() <= PHONE_WIDTH || touch;
    let foot = foot && !touch;
    // An app that is its view alone (Ignition): no places beside it; its
    // set is loaded from the foot's button, through the sets sheet.
    let alone = here.app.is_its_view_alone();
    let mut choosing = use_signal(|| false);
    // There, the set looked at over it, to be changed.
    let mut looking = use_signal(|| None::<SetlistId>);
    // The sheet that changes a set, over the page.
    let sheets = use_signal(|| None::<editing::Sheet>);
    use_context_provider(|| editing::Sheets(sheets));
    use_context_provider(|| ChoosingSet(choosing));
    use_context_provider(|| chrome::HasPlaces(places));
    use_context_provider(|| InLauncher {
        home,
        at,
        order,
        press: on_press,
    });
    // Whose things show: the organization's picked, else mine.
    let mut listed = Launcher {
        scope: here.org.clone(),
        ..home.read().clone()
    };
    if let Some(other) = others
        && listed.scope.is_none()
    {
        listed.sessions = launcher_model::together(listed.sessions, &other.list.read().rows);
    }
    let app = here.app;
    let sheet = use_memo(use_reactive!(|app| [
        COVER_STYLE,
        STYLE,
        APP_STYLE,
        HOME_STYLE,
        LAUNCHER_STYLE,
        SESSIONS_STYLE,
        &theme::css(app)
    ]
    .concat()));
    let form = if phone { "phone" } else { "desktop" };
    // The now-playing bar over the pill: the pages leave it room.
    let with_now = phone && now.is_some() && on_now.is_some() && shows_now_playing(&here);
    // A laptop's Ignition tab: the song's progress bar across the top,
    // under the window's bar, not over the transport.
    // Realtime too, in an app that is its view alone: its lighting page the same.
    let laid_out = matches!(here.top(), Some(Opened::Setlist(_))) || (alone && matches!(here.top(), Some(Opened::Realtime)));
    let progress_on_top = foot && !phone && laid_out && here.tab().is_some_and(Tab::is_lights);
    if integrated && (here.top().is_none() || opened) {
        let body = if opened { page } else { start.unwrap_or_else(VNode::empty) };
        return rsx! {
            style { {sheet} }
            div { class:"ln", "data-home":"", "data-home-width":"phone", "data-home-finger":"on",
                LibraryHost { library, body, opened }
                pages::set_sheets::SetSheets {today:listed.today}
                {over}
            }
        };
    }
    let shown = match (here.top(), here.tab()) {
        (None, _) => match here.place {
            Place::Home => {
                rsx! { HomeView { home: listed.clone(), phone, lights: here.app.has(TabSet::Ignition), on_press } }
            }
            Place::Sessions => rsx! {
                pages::sessions::SessionsView {
                    records: listed.records.clone(),
                    sessions: listed.sessions.clone(),
                    here: listed.sessions.iter().map(|card| listed.session_here(card)).collect::<Vec<_>>(),
                    folder: listed.songs_folder.clone(),
                    today: listed.today,
                    phone,
                    on_press,
                }
            },
            Place::Setlists => rsx! { SetlistsView { home: listed.clone(), phone, on_press } },
            Place::LightShows => rsx! { LightShowsView { home: listed.clone(), phone, on_press } },
            Place::Rig => rsx! { SignalView { home: listed.clone(), phone, on_press } },
        },
        (Some(Opened::Setlist(_)), Some(Tab::Chart | Tab::Lyrics)) => rsx! {
            SongView { song: song(), page: page.clone(), on_press, progress: progress.clone(), fills: finger && here.tab() == Some(Tab::Lyrics) }
        },
        // Ignition's tabs: the app's page (`ignition-pages`: the stage's feed
        // and that tab's controls), the whole stage area.
        (Some(Opened::Setlist(_)), Some(tab)) if tab.is_lights() => rsx! {
            div { style: "position:absolute; inset:0; display:flex;", {page.clone()} }
        },
        // Signal's pages and the Session's (its arrangement, mixer, FX and
        // editor): the app's page, the whole stage area.
        (
            Some(Opened::Setlist(_)),
            Some(Tab::Signal | Tab::Switches | Tab::Macros | Tab::Browser | Tab::Session | Tab::Mixer | Tab::SessionFx | Tab::Editor),
        ) => rsx! {
            div { style: "position:absolute; inset:0; display:flex;", {page.clone()} }
        },
        (Some(Opened::Realtime), _) => rsx! {
            div { style: "position:absolute; inset:0; display:flex;", {page.clone()} }
        },
        (Some(Opened::Setlist(_)), Some(Tab::Notes)) => rsx! { NotesView { order: order(), on_press } },
        (Some(Opened::Setlist(_)), Some(Tab::Teams)) => rsx! { pages::detail::TeamsView { order: order(), on_press } },
        (Some(Opened::Setlist(_)), _) => rsx! {
            pages::set::SetView { order: order(), today: listed.today, phone, wide: !phone && width() >= pages::set::INSPECTOR_FROM, lighting: here.app == App::Ignition, rigs: here.app == App::Signal, listens: here.app != App::Keyflow, on_press }
        },
        (Some(Opened::Session(_)), Some(Tab::Review)) => rsx! {
            ReviewView { title: session.read().as_ref().map(|facts| facts.title.clone()).unwrap_or_default(), on_press }
        },
        (Some(Opened::Session(_)), _) => rsx! { AlbumView { facts: session(), on_press } },
        (Some(Opened::Notes(_)), _) => rsx! { NotesView { order: order(), on_press } },
        (Some(Opened::Show(id)), _) => rsx! { ShowView { home: listed.clone(), id: id.clone(), on_press } },
    };
    rsx! {
        // One sheet, the app's own tokens last (theme.rs), the same on every
        // platform: Blitz doesn't keep several in order when the page is shown again.
        style { {sheet} }
        // Drawn still (a look drawn from state): every way in at its end,
        // as the window shows it once it's settled.
        if try_use_context::<Still>().is_some() {
            style { "*, *::before, *::after {{ animation: none !important; transition: none !important; }}" }
        }
        div {
            class: "ln",
            "data-home": "",
            "data-home-width": form,
            "data-home-finger": if finger { "on" } else { "" },
            "data-home-now": if with_now { "on" } else { "" },
            "data-home-transport": if here.drives_the_engine() { "on" } else { "" },
            // A laptop's Ignition tab is the whole window: no places beside it.
            if !phone && !progress_on_top && !alone {
                nav { class: "ln-side", "data-home-sidebar": "",
                    Sidebar { home: listed.clone(), at: here.clone(), on_press }
                }
            }
            div { class: if progress_on_top { "ln-main laptop" } else { "ln-main" },
                // A song's progress: none to show in Realtime.
                if progress_on_top && matches!(here.top(), Some(Opened::Setlist(_))) && let Some(progress) = progress.clone() {
                    div { class: "ln-top-progress", "data-home-progress": "top", {progress} }
                }
                div { class: "content", "data-form": form,
                    main { class: "stage", {shown} }
                }
                if foot {
                    Foot {
                        at: here.clone(),
                        phone,
                        without: without.clone(),
                        cued: order.read().as_ref().is_some_and(|order| order.cued),
                        playing,
                        guide,
                        now,
                        on_now,
                        progress: progress.clone().filter(|_| here.drives_the_engine() && !progress_on_top),
                        set_open: (alone && !(set_in_title && !phone && matches!(here.top(), Some(Opened::Setlist(_))))).then(|| SetOpen { name: set_name(&here, order.read().as_ref()), on_choose: EventHandler::new(move |()| choosing.set(true)) }),
                        on_press,
                    }
                }
            }
            if phone && here.drawer {
                div { class: "scrim ln-scrim", onclick: move |_| on_press.call(Press::Drawer(false)) }
                nav { class: "drawer ln-drawer", "data-home-drawer": "",
                    Sidebar { home: listed.clone(), at: here.clone(), on_press }
                }
            }
            if here.sheet {
                MoreSheet { app: here.app, thumb: finger || phone, on_press }
            }
            if alone && choosing() {
                SetsSheet { choices: set_choices(&listed, &here), realtime: matches!(here.top(), Some(Opened::Realtime)), on_press, on_look: move |id| looking.set(Some(id)), on_close: move |()| choosing.set(false) }
            }
            if alone && let Some(id) = looking() {
                pages::set_over::SetOver { key: "{id.0}", id, home, order, phone, on_press, on_close: move |()| looking.set(None) }
            }
            pages::set_sheets::SetSheets { today: listed.today }
            {over}
        }
    }
}

/// The name of the set open at `here`, as its running order says; none
/// for Realtime (or a set still being read: its id then).
fn set_name(here: &Where, order: Option<&RunningOrder>) -> Option<String> {
    let Some(Opened::Setlist(id)) = here.top() else { return None };
    Some(
        order
            .filter(|order| &order.id == id)
            .map_or_else(|| id.0.clone(), |order| order.name.clone()),
    )
}

/// The setlists the sets sheet offers to load: every one but studio work
/// (an album's), each by its place in `listed` ([`Press::Setlist`]), the
/// one open at `here` marked.
fn set_choices(listed: &Launcher, here: &Where) -> Vec<SetChoice> {
    let open = match here.top() {
        Some(Opened::Setlist(id)) => Some(id),
        _ => None,
    };
    listed
        .setlists
        .iter()
        .enumerate()
        .filter(|(_, card)| !card.studio)
        .map(|(n, card)| SetChoice {
            n,
            id: card.id.clone(),
            name: card.name.clone(),
            detail: card.detail.clone(),
            open: open == Some(&card.id),
        })
        .collect()
}

#[component]
fn LibraryHost(library: PhoneHome, body: Element, opened: bool) -> Element {
    use_context_provider(|| library);
    let launcher = use_context::<InLauncher>();
    rsx! {
        div { class:"library-frame",
            div { class:"library-content", {body} }
            if !opened || (library.visible)() {
                Foot {
                    at: Where::at((library.place)()).within(App::Session),
                    phone:true, new_in_header:true, on_press: launcher.press
                }
            }
        }
    }
}
