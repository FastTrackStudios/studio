//! What frames every page of the Launcher: a place's bar, the sidebar (a
//! phone's drawer), the foot (a detail page's tabs and its round button,
//! a phone's places), the More sheet; and the rail down a project's
//! window back to the Launcher.

use dioxus::prelude::*;
use launcher_model::navigation::{App, More, Opened, Place, Round, Tab, TabSet, Where};
use launcher_model::{Launcher, Press};
use setlist::SetlistId;

use crate::editing::{AskSignIn, Sheet, use_editing, use_sheets, use_sign_in};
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
        Place::LightShows => I::Bulb,
        Place::Rig => I::Rig,
    }
}

/// A tab's icon.
pub fn tab_icon(tab: Tab) -> I {
    match tab {
        Tab::Overview => I::Setlist,
        Tab::Notes => I::Pencil,
        Tab::Teams => I::Users,
        Tab::Chart => I::Chart,
        Tab::Lyrics => I::Type,
        Tab::Session => I::Layers,
        Tab::Mixer => I::Sliders,
        Tab::SessionFx => I::Loop,
        Tab::Editor => I::Keys,
        Tab::Signal => I::Rig,
        Tab::Switches => I::Pads,
        Tab::Macros => I::Tuner,
        Tab::Browser => I::Library,
        Tab::Ignition => I::Bulb,
        Tab::Looks => I::Hash,
        Tab::LightFx => I::Wave,
        Tab::Rig => I::Grip,
        Tab::LightMacros => I::Sliders,
        Tab::LightColours => I::Layers,
        Tab::Cues => I::Cues,
        Tab::More => I::More,
        Tab::Album => I::Disc,
        Tab::Review => I::Message,
    }
}

/// A More item's icon.
pub fn more_icon(more: More) -> I {
    match more {
        More::Session => I::Layers,
        More::Mixer => I::Sliders,
        More::LightingVisualizer => I::Bulb,
        More::LightingCues => I::Cues,
        More::Rig => I::Grip,
        More::ColourPresets => I::Layers,
        More::Notes => I::Pencil,
    }
}

/// Whether a phone's bar has the drawer of places ([`crate::LauncherPage`]'s `places`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HasPlaces(pub bool);

/// A place's bar: no title (the sidebar or the foot already says where
/// this is); on a phone the drawer's button, and the place's `tools`. A
/// desktop with no tools has no bar.
#[component]
pub fn PlaceBar(phone: bool, on_press: EventHandler<Press>, #[props(default)] tools: Option<Element>) -> Element {
    let drawer = phone && try_use_context::<HasPlaces>().is_none_or(|HasPlaces(has)| has);
    match (drawer, tools) {
        (true, tools) => rsx! {
            Bar { menu: EventHandler::new(move |()| on_press.call(Press::Drawer(true))), tools: tools.unwrap_or(VNode::empty()) }
        },
        (false, Some(tools)) => rsx! {
            Bar { tools }
        },
        (false, None) => VNode::empty(),
    }
}

/// Realtime: a session with no set planned, for busking (the Home bar's
/// button).
#[component]
pub fn OpenRealtime(on_press: EventHandler<Press>) -> Element {
    rsx! {
        button {
            class: "ln-rig",
            "data-home-press": "realtime",
            title: "Realtime: no set planned, for busking (the lights today)",
            onclick: move |_| on_press.call(Press::Realtime),
            Icon { name: I::Bulb, size: 18 }
            span { "Realtime" }
        }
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
        Some(Opened::Session(_) | Opened::Realtime) | None => (None, None),
    };
    let loose: Vec<(usize, launcher_model::SetlistCard)> = home.loose().map(|(n, card)| (n, card.clone())).collect();
    let at_place = at.stack.is_empty();
    let me = home.me.clone().unwrap_or_else(|| "Me".to_owned());
    rsx! {
        div { class: "ln-brand",
            span { class: "mark", "{&at.app.name()[..1]}" }
            span { class: "nm",
                b { "{at.app.name()}" }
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
                for place in at.app.places().iter().copied() {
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

/// How far the pill is dragged before it swipes to another set, px.
pub const SWIPE: f64 = 40.0;

/// The sets a drag `dx` px across the pill moves: left (negative) the
/// next, right the one before, a short one none.
#[must_use]
pub fn swipe_by(dx: f64) -> isize {
    if dx <= -SWIPE {
        1
    } else if dx >= SWIPE {
        -1
    } else {
        0
    }
}

/// A set's main tab's class: drawn in its set's colour.
pub fn lead_class(tab: Tab) -> &'static str {
    use launcher_model::navigation::Accent;
    match tab
        .set()
        .filter(|_| tab.leads())
        .and_then(launcher_model::navigation::TabSet::accent)
    {
        Some(Accent::Blue) => "tab fav lead blue",
        Some(Accent::Green) => "tab fav lead green",
        Some(Accent::Orange) => "tab fav lead orange",
        None => "tab fav",
    }
}

/// The round button beside the pill: its icon, its name in the
/// gallery's presses, and its class.
pub fn round_look(round: Round) -> (I, &'static str, &'static str) {
    match round {
        Round::Play => (I::Play, "primary", "round prim ln-prim"),
        Round::Guide => (I::Metronome, "guide", "round ln-prim ln-guide-round"),
        Round::LightingSettings => (I::Gear, "lighting-settings", "round ln-prim ln-gear"),
        Round::More => (I::More, "more-round", "round ln-prim ln-more-round"),
        // A split app's Overview: into its own view.
        Round::Open => (I::ChevRight, "open-view", "round prim ln-prim ln-open-view"),
    }
}

/// The way a set moves in, after a swipe or a dot: from the right (the
/// next) or the left.
fn slide_class(from: Option<TabSet>, to: Option<TabSet>, sets: &[TabSet]) -> &'static str {
    let at = |set: Option<TabSet>| set.and_then(|set| sets.iter().position(|each| *each == set));
    match (at(from), at(to)) {
        (Some(from), Some(to)) if to > from => "tabs ln-tabs ln-slide-next",
        (Some(from), Some(to)) if to < from => "tabs ln-tabs ln-slide-back",
        _ => "tabs ln-tabs",
    }
}

/// The song the engine has, as the now-playing bar shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NowPlaying {
    pub title: String,
    /// The section playing and where it plays from ("Chorus · JT's Senior
    /// Recital"), as desktop Studio's bar says it.
    pub line: String,
    pub playing: bool,
    /// Seconds in, and the song's length (none: not known).
    pub seconds: f64,
    pub length: Option<f64>,
}

impl NowPlaying {
    /// How far through the song, 0 to 1.
    pub fn through(&self) -> f64 {
        self.length
            .filter(|length| *length > 0.0)
            .map_or(0.0, |length| (self.seconds / length).clamp(0.0, 1.0))
    }

    /// "1:05 / 3:40", or "1:05" with no length.
    pub fn clock(&self) -> String {
        let time = |seconds: f64| {
            let whole = seconds.max(0.0).floor() as u64;
            format!("{}:{:02}", whole / 60, whole % 60)
        };
        match self.length {
            Some(length) => format!("{} / {}", time(self.seconds), time(length)),
            None => time(self.seconds),
        }
    }
}

/// A press on the now-playing bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NowPress {
    /// The song's title: its chart.
    Open,
    /// Play or pause.
    Toggle,
    /// The song before (its start first, when into it), or after.
    Previous,
    Next,
}

/// Whether the now-playing bar shows at `at`: a phone's places, and the
/// Overview set's tabs but Chart and Lyrics (their transport takes its
/// place, as in the design).
pub fn shows_now_playing(at: &Where) -> bool {
    match at.top() {
        None => true,
        // Notes has no tabs of its own: the bar is all that stops the song.
        Some(Opened::Notes(_)) => true,
        Some(Opened::Setlist(_)) => at.set() == Some(TabSet::Overview) && !matches!(at.tab(), Some(Tab::Chart | Tab::Lyrics)),
        Some(_) => false,
    }
}

/// Now playing, over the pill (the design's `.np`): the song, its section
/// and set, the time, the song before, play or pause, the song after, and
/// how far through as a line along its foot.
#[component]
fn NowPlayingBar(now: NowPlaying, on_now: EventHandler<NowPress>) -> Element {
    let through = now.through() * 100.0;
    let clock = now.clock();
    rsx! {
        div { class: "np ln-np", "data-home-now-playing": "",
            button { class: "npmain", "data-home-press": "now-playing", title: "Its chart", onclick: move |_| on_now.call(NowPress::Open),
                span { class: "ln-npart", Icon { name: I::Disc, size: 20 } }
                span { class: "mid",
                    span { class: "t1", "data-home-now-title": "", "{now.title}" }
                    span { class: "s1", "{now.line}" }
                }
            }
            span { class: "ln-npclock", "data-home-now-clock": "", "{clock}" }
            button { class: "npb", "data-home-press": "now-previous", aria_label: "The song before", onclick: move |_| on_now.call(NowPress::Previous),
                Icon { name: I::SkipBack, size: 20, w: 2.0 }
            }
            button { class: "npb", "data-home-press": "now-toggle", aria_label: if now.playing { "Pause" } else { "Play" }, onclick: move |_| on_now.call(NowPress::Toggle),
                Icon { name: if now.playing { I::Pause } else { I::Play }, size: 20, w: 2.0 }
            }
            button { class: "npb", "data-home-press": "now-next", aria_label: "The song after", onclick: move |_| on_now.call(NowPress::Next),
                Icon { name: I::Skip, size: 20, w: 2.0 }
            }
            span { class: "npprog",
                i { style: "width:{through}%; transition:none;" }
            }
        }
    }
}

/// The foot: a detail page's tabs and its tab's round button (a
/// setlist's: the set showing of its four, swiped between with a finger
/// or the pointer, its dots under the pill, in the window's bottom band); on
/// a phone at a place, the places and New project; on Chart and Lyrics,
/// the transport over them; on Ignition's tabs in a set, the song's
/// progress bar (`progress`, the app's) and the transport over them.
/// Nothing at a desktop's place. `cued`: the set
/// is a dedicated show (Ignition's Cues for its Rig).
#[component]
pub fn Foot(
    at: Where,
    phone: bool,
    #[props(default)] cued: bool,
    #[props(default)] touch: Option<crate::TouchTabs>,
    /// The tabs this app has no page for: not in the pill.
    #[props(default)]
    without: Vec<Tab>,
    #[props(default)] playing: bool,
    #[props(default)] guide: bool,
    /// The song the engine has, for the now-playing bar.
    #[props(default)]
    now: Option<NowPlaying>,
    #[props(default)] on_now: Option<EventHandler<NowPress>>,
    /// The song's progress bar, the app's to draw: over the transport on
    /// Ignition's tabs (Chart and Lyrics have theirs in the page).
    #[props(default)]
    progress: Option<Element>,
    /// The set open, named, in an app that is its view alone (Ignition):
    /// its button, where Back would be, puts up the sets to load.
    #[props(default)]
    set_open: Option<SetOpen>,
    on_press: EventHandler<Press>,
) -> Element {
    let transport = at.shows_transport();
    let progress = progress.filter(|_| at.drives_the_engine());
    let now = now.filter(|_| phone && !transport && shows_now_playing(&at)).zip(on_now);
    let sets = at.sets();
    let set = at.set();
    let mut swipe_from = use_signal(|| None::<f64>);
    // The set showing before, for the way the next slides in.
    let mut was = use_signal(|| set);
    let slide = slide_class(*was.peek(), set, &sets);
    if *was.peek() != set {
        was.set(set);
    }
    let mut swiped = move |x: f64| {
        if let Some(from) = swipe_from.take() {
            let by = swipe_by(x - from);
            if by != 0 {
                on_press.call(Press::Swipe(by));
            }
        }
    };
    type TabPill = (String, I, bool, Press, &'static str);
    type RoundPill<'a> = (String, I, &'a str, &'a str);
    let (tabs, round): (Vec<TabPill>, Option<RoundPill<'_>>) = match at.top() {
        Some(top) if !top.tabs().is_empty() => {
            let showing = lit(at.tab(), &without);
            let mut tabs: Vec<TabPill> = at
                .pill(cued)
                .into_iter()
                .filter(|tab| !without.contains(tab))
                .map(|tab| {
                    let on = showing == Some(tab) || (tab == Tab::More && at.sheet);
                    let (name, icon) = touch.and_then(|touch| touch_tab(tab, touch)).unwrap_or((tab.name(), tab_icon(tab)));
                    // A thumb's pages are the set: none of them leads to it.
                    let class = if touch.is_some() { "tab fav" } else { lead_class(tab) };
                    (name.to_owned(), icon, on, Press::Tab(tab), class)
                })
                .collect();
            if touch.is_some() {
                // Moving through the song before its takes.
                tabs.sort_by_key(|(name, ..)| ["Play", "Mixer", "Arrange"].iter().position(|first| first == name).unwrap_or(3));
            }
            // The tab's own round button: Play, the guide (Chart and
            // Lyrics, their transport playing), Lighting settings, or More.
            let round = at.round().map(|round| {
                let (icon, name, class) = round_look(round);
                let label = match (round, top.primary()) {
                    (Round::Play, Some(label)) => label.to_owned(),
                    (Round::Open, _) => format!("Open {}", at.app.name()),
                    _ => round.name().to_owned(),
                };
                (label, icon, name, class)
            });
            (tabs, round)
        }
        Some(_) => (Vec::new(), None),
        None if phone => {
            let tabs = at
                .app
                .places()
                .iter()
                .copied()
                .map(|place| {
                    (
                        place.name().to_owned(),
                        place_icon(place),
                        at.place == place,
                        Press::Place(place),
                        "tab fav place",
                    )
                })
                .collect();
            (
                tabs,
                at.app
                    .makes_projects()
                    .then(|| ("New project".to_owned(), I::Plus, "new-project-round", "round prim ln-prim")),
            )
        }
        None => (Vec::new(), None),
    };
    if tabs.is_empty() && round.is_none() && !transport && now.is_none() && set_open.is_none() {
        return rsx! {};
    }
    let at_place = at.top().is_none();
    // An app that is its view alone has nothing to go back to: its set's button instead.
    let in_view = at.app.view().is_some() && at.set() == at.app.view() && !at.app.is_its_view_alone();
    // Over Ignition's busk page the transport and the bar take the
    // Console's look, not Home's.
    let console = at.app == App::Ignition && at.tab() == Some(Tab::Ignition) && at.drives_the_engine();
    rsx! {
        div { class: "ln-foot", "data-home-foot": "", "data-foot-look": if console { "console" } else { "" },
            if let Some((now, on_now)) = now {
                NowPlayingBar { now, on_now }
            }
            if let Some(progress) = progress {
                div { class: "ln-foot-progress", "data-home-progress": "app", {progress} }
            }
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
                if let Some(open) = set_open {
                    SetButton { open }
                }
                // A split app in its own view (docs/apps.md): Back, out to
                // the set's Overview, its pages having no bar of their own.
                if in_view {
                    button {
                        class: "round ln-back",
                        "data-home-press": "back",
                        title: "Overview",
                        aria_label: "Back to the Overview",
                        onclick: move |_| on_press.call(Press::Back),
                        Icon { name: I::ChevLeft, size: 22, w: 2.2 }
                    }
                }
                if !tabs.is_empty() {
                    div {
                        // Keyed by the set: a new set's tabs slide in.
                        key: "{set.map_or(\"\", TabSet::name)}",
                        class: slide,
                        "data-home-pill": "",
                        // Swiped sideways, by finger or pointer: the next
                        // set (left) or the one before.
                        onpointerdown: move |event: PointerEvent| swipe_from.set(Some(event.client_coordinates().x)),
                        onpointerup: move |event: PointerEvent| swiped(event.client_coordinates().x),
                        onpointercancel: move |_| swipe_from.set(None),
                        ontouchstart: move |event: TouchEvent| {
                            if let Some(touch) = event.touches().first() {
                                swipe_from.set(Some(touch.client_coordinates().x));
                            }
                        },
                        ontouchend: move |event: TouchEvent| {
                            if let Some(touch) = event.touches_changed().first() {
                                swiped(touch.client_coordinates().x);
                            }
                        },
                        for (label , icon , on , press , class) in tabs {
                            button {
                                key: "{label}{class}",
                                class,
                                "data-home-tab": if class.contains("place") { String::new() } else { label.clone() },
                                "data-home-place": if class.contains("place") { label.clone() } else { String::new() },
                                "aria-current": if on { "page" } else { "false" },
                                // The same for tests, whose tree keeps `data-` only.
                                "data-home-on": if on { "page" } else { "" },
                                onclick: move |_| on_press.call(press.clone()),
                                Icon { name: icon, size: 20 }
                                span { "{label}" }
                            }
                        }
                    }
                }
                if let Some((label, icon, name, class)) = round {
                    button {
                        class,
                        "data-home-press": name,
                        "aria-pressed": if name == "guide" { "{guide}" } else if name == "more-round" { "{at.sheet}" } else { "false" },
                        title: "{label}",
                        aria_label: "{label}",
                        onclick: move |_| on_press.call(if at_place { Press::NewProject } else { Press::Round }),
                        Icon { name: icon, size: 22, w: 2.2 }
                    }
                }
            }
            // The sets' dots, at the window's bottom under the pill: which
            // set shows (the pill is swiped between them), taking no room.
            if sets.len() > 1 {
                div { class: "ln-setdots", "data-home-sets": "", aria_hidden: "true",
                    for each in sets.iter().copied() {
                        span {
                            key: "{each.name()}",
                            class: if Some(each) == set { "ln-setdot on" } else { "ln-setdot" },
                            "data-home-set": "{each.name()}",
                        }
                    }
                }
            }
        }
    }
}

/// The set open in an app that is its view alone, for its foot's button.
#[derive(Debug, Clone, PartialEq)]
pub struct SetOpen {
    /// Its name; none: Realtime, no set.
    pub name: Option<String>,
    /// Told when the button is pressed: the sets to load put up.
    pub on_choose: EventHandler<()>,
}

/// The tab lit while `tab` shows: where the app has no page for it (one of
/// `without`, by an address), its set's main page is what's there.
pub(crate) fn lit(tab: Option<Tab>, without: &[Tab]) -> Option<Tab> {
    match tab {
        Some(tab) if without.contains(&tab) => tab.set().map(TabSet::main),
        tab => tab,
    }
}

/// What a Session tab is over a thumb's pages, and its picture.
fn touch_tab(tab: Tab, touch: crate::TouchTabs) -> Option<(&'static str, I)> {
    match tab {
        Tab::Session => Some(("Play", I::Play)),
        Tab::Mixer => Some(("Mixer", tab_icon(tab))),
        Tab::Editor => Some(("Arrange", tab_icon(Tab::Session))),
        Tab::SessionFx => Some((if touch.records { "Record" } else { "Takes" }, I::Disc)),
        _ => None,
    }
}

/// Whether the sets sheet is up, shared down the page of an app that is
/// its view alone: its no-set panel ([`NoSetPanel`]) puts it up too.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChoosingSet(pub Signal<bool>);

/// Where a set's arrangement would be when none is loaded (Ignition's
/// Realtime on a laptop): what this is, and Load a setlist.
#[component]
pub fn NoSetPanel() -> Element {
    let choosing = try_use_context::<ChoosingSet>();
    rsx! {
        div { class: "ln-noset", "data-home-noset": "",
            b { "No setlist" }
            button {
                class: "ln-noset-load",
                "data-home-press": "load-set",
                onclick: move |_| {
                    if let Some(ChoosingSet(mut choosing)) = choosing {
                        choosing.set(true);
                    }
                },
                Icon { name: I::Setlist, size: 18 }
                span { "Load a setlist" }
            }
        }
    }
}

/// The set open, by name, pressed to load another (Ignition's foot).
#[component]
fn SetButton(open: SetOpen) -> Element {
    let name = open.name.clone().unwrap_or_else(|| "No set · Realtime".to_owned());
    rsx! {
        button {
            class: if open.name.is_some() { "ln-setbtn" } else { "ln-setbtn none" },
            "data-home-press": "sets",
            // The set's name on the button too: a phone's hides the words.
            "data-home-set-open": "{name}",
            title: "{name} · load a setlist",
            onclick: move |_| open.on_choose.call(()),
            Icon { name: I::Setlist, size: 17 }
            span { class: "ln-setbtn-name", "{name}" }
            Icon { name: I::Updown, size: 14 }
        }
    }
}

/// A setlist the sets sheet offers: its place in the launcher's setlists
/// (what [`Press::Setlist`] names), its name and its line.
#[derive(Debug, Clone, PartialEq)]
pub struct SetChoice {
    pub n: usize,
    pub id: SetlistId,
    pub name: String,
    pub detail: String,
    pub open: bool,
}

/// The sets to load, up from the foot over a scrim that closes it: each
/// setlist, Realtime (no set), and a new set where one can be made.
#[component]
pub fn SetsSheet(
    choices: Vec<SetChoice>,
    realtime: bool,
    on_press: EventHandler<Press>,
    /// A set looked at, to be changed, with what's open left open.
    on_look: EventHandler<SetlistId>,
    on_close: EventHandler<()>,
) -> Element {
    let press = move |press: Press| {
        on_close.call(());
        on_press.call(press);
    };
    let sheets = use_sheets();
    let edits = use_editing().is_some();
    let signed_out = use_sign_in();
    rsx! {
        div { class: "scrim ln-scrim", onclick: move |_| on_close.call(()) }
        div { class: "bsheet ln-sheet ln-sets", "data-home-sets-sheet": "",
            div { class: "grab" }
            div { class: "bhead", b { "Load a setlist" } }
            if choices.is_empty() {
                if let Some(sign_in) = signed_out {
                    AskSignIn { sign_in }
                } else {
                    p { class: "ln-sets-none", "No setlists here yet." }
                }
            }
            for choice in choices {
                div { key: "{choice.n}", class: "ln-setrow",
                    button {
                        class: if choice.open { "mi big on" } else { "mi big" },
                        "data-home-set": "{choice.name}",
                        aria_current: if choice.open { "true" } else { "false" },
                        "data-home-set-on": if choice.open { "on" } else { "" },
                        onclick: move |_| press(Press::Setlist(choice.n)),
                        span { class: "ic", Icon { name: if choice.open { I::Check } else { I::Setlist }, size: 19 } }
                        span { class: "ln-sets-name", "{choice.name}" }
                        span { class: "nt", "{choice.detail}" }
                    }
                    if edits {
                        button {
                            class: "ln-setlook",
                            aria_label: "Change {choice.name}",
                            "data-home-set-look": "{choice.id.0}",
                            onclick: move |_| {
                                on_close.call(());
                                on_look.call(choice.id.clone());
                            },
                            Icon { name: I::Pencil, size: 18 }
                        }
                    }
                }
            }
            if edits {
                button {
                    class: "mi big",
                    "data-home-set": "new",
                    onclick: move |_| {
                        on_close.call(());
                        sheets.open(Sheet::New { event: None, date: None });
                    },
                    span { class: "ic", Icon { name: I::Plus, size: 19 } }
                    span { class: "ln-sets-name", "New set" }
                }
            }
            button {
                class: if realtime { "mi big on" } else { "mi big" },
                "data-home-set": "realtime",
                onclick: move |_| press(Press::Realtime),
                span { class: "ic", Icon { name: I::Bulb, size: 19 } }
                span { class: "ln-sets-name", "No set · Realtime" }
                span { class: "nt", "busk with nothing planned" }
            }
        }
    }
}

/// The More sheet, up from the foot, over a scrim that closes it.
#[component]
pub fn MoreSheet(app: App, on_press: EventHandler<Press>) -> Element {
    rsx! {
        div { class: "scrim ln-scrim", onclick: move |_| on_press.call(Press::Back) }
        div { class: "bsheet ln-sheet", "data-home-more-sheet": "",
            div { class: "grab" }
            div { class: "bhead", b { "More for this set" } }
            for more in app.more().iter().copied() {
                button {
                    key: "{more.name()}",
                    // Session in its blue, as the pill's Session.
                    class: if more == More::Session { "mi big lead blue" } else { "mi big" },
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
