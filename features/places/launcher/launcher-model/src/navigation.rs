//! Where Home is (#985): one of the four places, a stack of things opened
//! over it, each with its own tabs (a setlist's Setlist · Chart · Lyrics ·
//! More, a session's Album · Review), the More sheet, the drawer, and the
//! song a setlist's Chart and Lyrics show. One value behind every width:
//! the desktop's sidebar and the phone's tab pill and drawer both draw it.
//!
//! The moves are the prototype's (`docs/design/launcher/prototype`, old
//! Studio): [`Where::show_place`] (`showTab`), [`Where::push`],
//! [`Where::pop`], [`Where::show_tab`] (`setView`).

use people::OrgId;
use setlist::{EventId, SetlistId};

/// The places, in the sidebar and the phone's tab pill. Which an app has
/// is [`App::places`], the one table: Home and Setlists are every app's,
/// Sessions Session's, Shows Ignition's, Rig Signal's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Place {
    /// New project, the projects opened lately, the setlists coming up.
    #[default]
    Home,
    /// The session folders in the songs' folder (Session's).
    Sessions,
    /// Every setlist.
    Setlists,
    /// Ignition's light shows: the lights' Realtime, and each setlist's songs
    /// with their shows (a place named "Shows"; [`Opened::Show`] is an event).
    LightShows,
    /// The rigs and presets (Signal's).
    Rig,
}

/// Every place, in order.
pub const PLACES: [Place; 5] = [Place::Home, Place::Sessions, Place::Setlists, Place::LightShows, Place::Rig];

impl Place {
    /// Its name, as the sidebar and the tab pill say it.
    pub fn name(self) -> &'static str {
        match self {
            Place::Home => "Home",
            Place::Sessions => "Sessions",
            Place::Setlists => "Setlists",
            Place::LightShows => "Shows",
            Place::Rig => "Rig",
        }
    }

    /// The app this place is the own of, when it is one app's alone: where a
    /// link to it from another app says it lives.
    pub fn owner(self) -> Option<App> {
        match self {
            Place::Home | Place::Setlists => None,
            Place::Sessions => Some(App::Session),
            Place::LightShows => Some(App::Ignition),
            Place::Rig => Some(App::Signal),
        }
    }

    /// A place by the name its tab says, any case; `signal` still names the
    /// rig (the old Signal place), and `lights` the shows.
    pub fn named(name: &str) -> Option<Place> {
        let name = name.trim();
        PLACES
            .into_iter()
            .find(|place| place.name().eq_ignore_ascii_case(name))
            .or_else(|| match name.to_ascii_lowercase().as_str() {
                "signal" => Some(Place::Rig),
                "lights" | "show" | "ignition" => Some(Place::LightShows),
                _ => None,
            })
    }
}

/// Something opened over a place: a detail page, everything about it read
/// from its files.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Opened {
    /// A setlist: its running order, its songs' charts and lyrics.
    Setlist(SetlistId),
    /// A session folder.
    Session(String),
    /// A setlist's notes, venue and times.
    Notes(SetlistId),
    /// A show: its setlists, its meetings or its night's order.
    Show(EventId),
    /// Realtime: a session with no set planned, for busking: today the
    /// Lights set alone, on the rig as it is, synced to no set, recording
    /// or wire.
    Realtime,
}

/// A tab inside a detail page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    /// A setlist's own page: its running order.
    Overview,
    /// Its notes, venue and times (in More).
    Notes,
    /// The people playing it.
    Teams,
    Chart,
    Lyrics,
    /// Session's main page: the song's arrangement.
    Session,
    Mixer,
    /// The session's effects: its chains and plugins.
    SessionFx,
    /// The clip open: its notes (MIDI), edited.
    Editor,
    /// Signal's main page: the rig the song plays through.
    Signal,
    Switches,
    Macros,
    /// The rigs and presets to pick from.
    Browser,
    /// Ignition's main page: the stage, what's up now, the master.
    Ignition,
    /// Ignition's console page: rows of groups, colours, FX, levels,
    /// positions and beams, paged.
    LightMacros,
    /// Whole states fired at once, and the palettes under them.
    Looks,
    /// The lights' effects: chases, strobe, movement, their speed.
    LightFx,
    /// The colour presets: browsed, picked, edited (from the main page's
    /// colour chip, and More).
    LightColours,
    /// The groups and fixtures, set by hand.
    Rig,
    /// A programmed show's cue list (a dedicated show's, in Rig's place).
    Cues,
    /// Not a page: opens the More sheet.
    More,
    Album,
    Review,
}

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Notes => "Notes",
            Tab::Teams => "Teams",
            Tab::Chart => "Chart",
            Tab::Lyrics => "Lyrics",
            Tab::Session => "Session",
            Tab::Mixer => "Mixer",
            Tab::Editor => "Editor",
            Tab::SessionFx | Tab::LightFx => "FX",
            Tab::Signal => "Signal",
            Tab::Switches => "Switches",
            Tab::Macros | Tab::LightMacros => "Macros",
            Tab::Browser => "Browser",
            Tab::Ignition => "Ignition",
            Tab::Looks => "Looks",
            Tab::Rig => "Rig",
            Tab::LightColours => "Colour Presets",
            Tab::Cues => "Cues",
            Tab::More => "More",
            Tab::Album => "Album",
            Tab::Review => "Review",
        }
    }

    /// The set it's in, on the pill.
    pub fn set(self) -> Option<TabSet> {
        match self {
            Tab::Overview | Tab::Teams | Tab::Chart | Tab::Lyrics => Some(TabSet::Overview),
            Tab::Session | Tab::Mixer | Tab::SessionFx | Tab::Editor => Some(TabSet::Session),
            Tab::Signal | Tab::Switches | Tab::Macros | Tab::Browser => Some(TabSet::Signal),
            Tab::Ignition | Tab::LightMacros | Tab::Looks | Tab::LightFx | Tab::LightColours | Tab::Rig | Tab::Cues => {
                Some(TabSet::Ignition)
            }
            Tab::Notes | Tab::More | Tab::Album | Tab::Review => None,
        }
    }

    /// Its round button, beside the pill: the set's own, or the default,
    /// More.
    pub fn round(self) -> Round {
        match self {
            Tab::Chart | Tab::Lyrics => Round::Guide,
            // A session's Album and Review: play its latest versions.
            Tab::Album | Tab::Review => Round::Play,
            Tab::Ignition | Tab::LightMacros | Tab::Looks | Tab::LightFx | Tab::LightColours | Tab::Rig | Tab::Cues => {
                Round::LightingSettings
            }
            Tab::Overview
            | Tab::Teams
            | Tab::Notes
            | Tab::Session
            | Tab::Mixer
            | Tab::SessionFx
            | Tab::Editor
            | Tab::Signal
            | Tab::Switches
            | Tab::Macros
            | Tab::Browser
            | Tab::More => Round::More,
        }
    }

    /// One of Ignition's tabs: the stage's feed above it.
    pub fn is_lights(self) -> bool {
        self.set() == Some(TabSet::Ignition)
    }

    /// The first of its set, its main page: drawn in the set's colour.
    pub fn leads(self) -> bool {
        self.set().is_some_and(|set| set.tabs(false).first() == Some(&self))
    }
}

/// The round button beside the pill, each tab's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Round {
    /// Play: the set (a setlist), the latest versions (a session).
    Play,
    /// The guide (click, count-ins, cues) with the reference: Chart and
    /// Lyrics have their own transport.
    Guide,
    /// Ignition's settings: venue and rig, outputs, safety (the strobe
    /// limit), the library.
    LightingSettings,
    /// The More sheet: the default, for a tab with no button of its own.
    More,
    /// A split app's Overview: into the app's own view (Open Ignition).
    Open,
}

impl Round {
    /// What it says (its title).
    pub fn name(self) -> &'static str {
        match self {
            Round::Play => "Play",
            Round::Guide => "Guide: click, count-ins and cues with the reference",
            Round::LightingSettings => "Lighting settings",
            Round::More => "More",
            Round::Open => "Open",
        }
    }
}

/// The pill's sets of tabs, swiped between (rarely switched, so a swipe,
/// not a press), each a part of Studio: the set itself, the session it
/// plays, the players' rigs, the lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabSet {
    Overview,
    Session,
    Signal,
    Ignition,
}

/// Each set's colour, its main tab drawn in it: Overview none, Session
/// blue, Signal green, Ignition orange.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Accent {
    Blue,
    Green,
    Orange,
}

impl TabSet {
    pub fn name(self) -> &'static str {
        match self {
            TabSet::Overview => "Overview",
            TabSet::Session => "Session",
            TabSet::Signal => "Signal",
            TabSet::Ignition => "Ignition",
        }
    }

    /// Its tabs, its main page first. Ignition's are the same on any show
    /// (`cued` kept for the pill's callers): its Cues and Rig are in More.
    pub fn tabs(self, _cued: bool) -> &'static [Tab] {
        match self {
            TabSet::Overview => &[Tab::Overview, Tab::Teams, Tab::Chart, Tab::Lyrics],
            TabSet::Session => &[Tab::Session, Tab::Mixer, Tab::SessionFx, Tab::Editor],
            TabSet::Signal => &[Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser],
            TabSet::Ignition => &[Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx],
        }
    }

    /// Its main tab.
    pub fn main(self) -> Tab {
        self.tabs(false)[0]
    }

    /// More is in its pill: its main tab has a round button of its own
    /// (else the round button is More).
    pub fn has_more(self) -> bool {
        self.main().round() != Round::More
    }

    /// Its colour.
    pub fn accent(self) -> Option<Accent> {
        match self {
            TabSet::Overview => None,
            TabSet::Session => Some(Accent::Blue),
            TabSet::Signal => Some(Accent::Green),
            TabSet::Ignition => Some(Accent::Orange),
        }
    }
}

const SETLIST_TABS: [Tab; 20] = [
    Tab::Overview,
    Tab::Teams,
    Tab::Chart,
    Tab::Lyrics,
    Tab::Session,
    Tab::Mixer,
    Tab::SessionFx,
    Tab::Editor,
    Tab::Signal,
    Tab::Switches,
    Tab::Macros,
    Tab::Browser,
    Tab::Ignition,
    Tab::LightMacros,
    Tab::Looks,
    Tab::LightFx,
    Tab::LightColours,
    Tab::Rig,
    Tab::Cues,
    Tab::More,
];
const SESSION_TABS: [Tab; 2] = [Tab::Album, Tab::Review];
const REALTIME_TABS: [Tab; 8] = [
    Tab::Ignition,
    Tab::LightMacros,
    Tab::Looks,
    Tab::LightFx,
    Tab::LightColours,
    Tab::Rig,
    Tab::Cues,
    Tab::More,
];
const SETLIST_SETS: [TabSet; 4] = [TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition];
const REALTIME_SETS: [TabSet; 1] = [TabSet::Ignition];

impl Opened {
    /// Every tab it has, the first its own page. Notes has none.
    pub fn tabs(&self) -> &'static [Tab] {
        match self {
            Opened::Setlist(_) => &SETLIST_TABS,
            Opened::Session(_) => &SESSION_TABS,
            Opened::Realtime => &REALTIME_TABS,
            Opened::Notes(_) | Opened::Show(_) => &[],
        }
    }

    /// The pill's sets it has, swiped between: a setlist's four; Realtime's
    /// Ignition alone (no set: nothing for the others yet); none for the
    /// rest (their tabs are the pill as they are).
    pub fn sets(&self) -> &'static [TabSet] {
        match self {
            Opened::Setlist(_) => &SETLIST_SETS,
            Opened::Realtime => &REALTIME_SETS,
            Opened::Session(_) | Opened::Notes(_) | Opened::Show(_) => &[],
        }
    }

    /// What its round primary button says.
    pub fn primary(&self) -> Option<&'static str> {
        match self {
            Opened::Setlist(_) => Some("Listen"),
            Opened::Session(_) => Some("Play the latest versions"),
            Opened::Notes(_) | Opened::Show(_) | Opened::Realtime => None,
        }
    }

    /// The place it belongs to, when it's opened from somewhere it isn't
    /// one of (the drawer, the rig).
    pub fn place(&self) -> Place {
        match self {
            Opened::Setlist(_) | Opened::Notes(_) | Opened::Show(_) => Place::Setlists,
            Opened::Session(_) => Place::Sessions,
            Opened::Realtime => Place::Home,
        }
    }
}

/// What the More sheet offers on a setlist: each plays the set and shows
/// it on that screen, but Notes, which is a page here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum More {
    /// The session: its arrangement (Session's blue).
    Session,
    Mixer,
    LightingVisualizer,
    LightingCues,
    /// The rig: its groups and every fixture's DMX address (a page here,
    /// for when a show's Cues have Rig's place in the pill).
    Rig,
    /// The lights' colour presets (a page of Ignition's).
    ColourPresets,
    Notes,
}

/// Every item of the More sheet, in order.
pub const MORE: [More; 7] = [
    More::Session,
    More::Mixer,
    More::LightingVisualizer,
    More::LightingCues,
    More::Rig,
    More::ColourPresets,
    More::Notes,
];

impl More {
    pub fn name(self) -> &'static str {
        match self {
            More::Session => "Session",
            More::Mixer => "Mixer",
            More::LightingVisualizer => "Lighting visualizer",
            More::LightingCues => "Lighting cue list",
            More::Rig => "Rig and addresses",
            More::ColourPresets => "Colour Presets",
            More::Notes => "Notes",
        }
    }
}

/// Where Home is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Where {
    pub place: Place,
    /// What's opened over the place, the top last.
    pub stack: Vec<Opened>,
    /// The top's tab; `None` its first. Under Notes, which has none, the tab
    /// they were opened from, for back.
    pub tab: Option<Tab>,
    /// The More sheet is up.
    pub sheet: bool,
    /// The drawer (the phone's sidebar) is out.
    pub drawer: bool,
    /// The song Chart and Lyrics show: its place among the set's songs.
    pub song: usize,
    /// Whose things show: an organization's (all of it, for its admin),
    /// else none: mine (what I'm scheduled in, and my own).
    pub org: Option<OrgId>,
    /// The tab last shown in each set, for the session: a set swiped (or
    /// its dot pressed) back to opens on it.
    pub last: Vec<Tab>,
    /// Which app Home is in: the sets its pill has (Ignition: lighting).
    pub app: App,
}

/// The app Home is part of (docs/apps.md): Studio has every set; Session
/// the set's Overview and its timeline (the coordinator); Ignition the
/// Overview and the lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum App {
    #[default]
    Studio,
    Session,
    Ignition,
    Signal,
    /// The organization's hub (docs/apps.md, "FastTrackStudio"): projects,
    /// setlists and their planning, teams, sending a set to the musicians;
    /// it opens the other three. Its Launcher pages are a song's Chart and
    /// Lyrics with its reference (gig prep); no view of its own.
    FastTrackStudio,
    /// Charts. Its Launcher pages are the setlists alone: a song of one
    /// opens in Keyflow's own window ([`Does::OpenSong`](crate::Does)).
    Keyflow,
}

impl App {
    /// Its name, as its brand shows it.
    pub fn name(self) -> &'static str {
        match self {
            App::Studio => "Studio",
            App::Session => "Session",
            App::Ignition => "Ignition",
            App::Signal => "Signal",
            App::FastTrackStudio => "FastTrackStudio",
            App::Keyflow => "Keyflow",
        }
    }

    /// A split app's own view (docs/apps.md): the one set of tabs opening
    /// a setlist leads into from its Overview. Studio has none: its pill
    /// swipes between every set.
    pub fn view(self) -> Option<TabSet> {
        match self {
            App::Studio | App::FastTrackStudio | App::Keyflow => None,
            App::Session => Some(TabSet::Session),
            App::Ignition => Some(TabSet::Ignition),
            App::Signal => Some(TabSet::Signal),
        }
    }

    /// `set`'s tabs in this app: Ignition's view is Ignition · Looks · FX ·
    /// Rig (its Macros in More); every other set as the set has them.
    pub fn tabs(self, set: TabSet) -> &'static [Tab] {
        match (self, set) {
            (App::Ignition, TabSet::Ignition) => &[Tab::Ignition, Tab::Looks, Tab::LightFx, Tab::Rig],
            // Ignition is lighting only: its Overview is the set's songs
            // with their lighting (no Teams, Chart or Lyrics: Session's).
            (App::Ignition, TabSet::Overview) => &[Tab::Overview],
            // Signal is the rig only: its Overview is the set's songs with
            // their rigs (Teams, Chart and Lyrics are Session's).
            (App::Signal, TabSet::Overview) => &[Tab::Overview],
            // A set's songs; their charts are the window's own.
            (App::Keyflow, TabSet::Overview) => &[Tab::Overview],
            _ => set.tabs(false),
        }
    }

    /// Whether `tab` is one of its pages: Ignition has its Overview and
    /// its lighting pages, none of the others' (Teams, Chart, Lyrics,
    /// Notes, the session's, Signal's); Signal its Overview and its rig's
    /// pages, and no More (none of its items are Signal's).
    pub fn has_tab(self, tab: Tab) -> bool {
        match self {
            App::Ignition => tab == Tab::Overview || tab == Tab::More || tab.is_lights(),
            App::Signal => tab == Tab::Overview || tab.set() == Some(TabSet::Signal),
            App::Keyflow => tab == Tab::Overview,
            App::Studio | App::Session | App::FastTrackStudio => tab.set().is_none_or(|set| self.has(set)),
        }
    }

    /// What its More sheet offers on a set: Ignition, its lighting pages.
    pub fn more(self) -> &'static [More] {
        match self {
            App::Ignition => &[More::LightingCues, More::Rig, More::ColourPresets],
            // The session's pages, the lights' and the set's notes: none
            // of them Signal's.
            App::Signal => &[],
            // Gig prep: the set's notes; no session, lights or rig pages.
            App::FastTrackStudio | App::Keyflow => &[],
            // The lights' own pages are Ignition's: Session shows the stage alone.
            App::Session => &[More::Session, More::Mixer, More::LightingVisualizer, More::Notes],
            App::Studio => &MORE,
        }
    }

    /// [`more`](Self::more) for a finger. The session's pages are the set's
    /// own there; the others here are a desktop window's layouts, which
    /// would cover the pages with no way back.
    pub fn more_by_thumb(self) -> impl Iterator<Item = More> {
        let by_window = |more: &More| matches!(more, More::Session | More::Mixer | More::LightingVisualizer);
        self.more().iter().copied().filter(move |more| !by_window(more))
    }

    /// The places it has, in the order the sidebar and the phone's pill show
    /// them: the one place an app's navigation is chosen. Home and Setlists
    /// are every app's; then its own: Session's Sessions, Ignition's Shows,
    /// Signal's Rig. Studio, the combined build, keeps every one.
    pub fn places(self) -> &'static [Place] {
        match self {
            App::Studio => &[Place::Home, Place::Sessions, Place::Setlists, Place::LightShows, Place::Rig],
            App::Session => &[Place::Home, Place::Setlists, Place::Sessions],
            App::Ignition => &[Place::Home, Place::Setlists, Place::LightShows],
            App::Signal => &[Place::Home, Place::Setlists, Place::Rig],
            App::FastTrackStudio => &[Place::Home, Place::Setlists],
            App::Keyflow => &[Place::Setlists],
        }
    }

    /// Whether it has `place`.
    pub fn has_place(self, place: Place) -> bool {
        self.places().contains(&place)
    }

    /// Whether it is its view alone (owner, 2026-12-15: Ignition is "just a
    /// lighting application"): it opens on its view and stays there, a set
    /// (or Realtime, an empty show) always open on one of the view's tabs.
    /// No Home, no place, no Overview is ever shown in front of it; a set
    /// is chosen from inside the view.
    pub fn is_its_view_alone(self) -> bool {
        self == App::Ignition
    }

    /// Whether it makes projects (Home's New project).
    pub fn makes_projects(self) -> bool {
        match self {
            App::Studio | App::Session => true,
            // Its projects are Drive projects, made on its own Home.
            App::Ignition | App::Signal | App::FastTrackStudio | App::Keyflow => false,
        }
    }

    /// Whether its pill has `set`.
    pub fn has(self, set: TabSet) -> bool {
        match self {
            App::Studio => true,
            App::Session => matches!(set, TabSet::Overview | TabSet::Session),
            App::Ignition => matches!(set, TabSet::Overview | TabSet::Ignition),
            App::Signal => matches!(set, TabSet::Overview | TabSet::Signal),
            App::FastTrackStudio | App::Keyflow => set == TabSet::Overview,
        }
    }
}

impl Where {
    /// At `place`, nothing opened.
    pub fn at(place: Place) -> Where {
        Where { place, ..Where::default() }
    }

    /// `self` as `app` has it, however it was asked for (a launch argument, a
    /// link): in its places (a place it lacks is Home), its tabs (a tab it lacks
    /// is the page's first) and its sets (Realtime is the lights', Ignition's).
    /// Desktop, phone and web each end their opening here, so no link opens
    /// another app's page.
    #[must_use]
    pub fn within(self, app: App) -> Where {
        let mut at = Where { app, ..self };
        if !app.has_place(at.place) {
            at.place = app.places().first().copied().unwrap_or_default();
        }
        if at.stack.iter().any(|opened| matches!(opened, Opened::Realtime)) && !app.has(TabSet::Ignition) {
            at.stack.retain(|opened| !matches!(opened, Opened::Realtime));
            at.tab = None;
        }
        if at
            .tab
            .is_some_and(|tab| !app.has_tab(tab) || tab.set().is_some_and(|set| !app.has(set)))
        {
            at.tab = None;
        }
        at.last.retain(|tab| app.has_tab(*tab));
        if app.is_its_view_alone() { at.on_its_view() } else { at }
    }

    /// `self` on the app's view: the set open kept (Realtime, an empty
    /// show, when none is), alone, on the tab showing when it is one of the
    /// view's, else the view's main tab. Where a place, Home or a set's
    /// Overview would show, the view shows instead.
    #[must_use]
    fn on_its_view(self) -> Where {
        let Some(view) = self.app.view() else { return self };
        let open = self
            .stack
            .iter()
            .rev()
            .find(|opened| matches!(opened, Opened::Setlist(_) | Opened::Realtime))
            .cloned()
            .unwrap_or(Opened::Realtime);
        let place = if matches!(open, Opened::Setlist(_)) {
            Place::Setlists
        } else {
            Place::Home
        };
        let tab = self
            .tab
            .filter(|tab| tab.set() == Some(view) || (tab.is_lights() && open.tabs().contains(tab)))
            .unwrap_or(view.main());
        let first = open.tabs().first().copied();
        Where {
            place,
            stack: vec![open],
            tab: (Some(tab) != first).then_some(tab),
            drawer: false,
            ..self
        }
    }

    /// What's on top, if anything's opened.
    pub fn top(&self) -> Option<&Opened> {
        self.stack.last()
    }

    /// The top's tab showing: its first unless another was picked.
    pub fn tab(&self) -> Option<Tab> {
        let first = self.top()?.tabs().first().copied()?;
        Some(self.tab.unwrap_or(first))
    }

    /// `place`, from the sidebar, the pill or the drawer: whatever was
    /// opened is closed.
    #[must_use]
    pub fn show_place(&self, place: Place) -> Where {
        // A place another app has changes nothing; nor any in an app that
        // is its view alone (its set is changed from the view).
        if !self.app.has_place(place) || self.app.is_its_view_alone() {
            return self.clone();
        }
        Where {
            org: self.org.clone(),
            last: self.last.clone(),
            app: self.app,
            ..Where::at(place)
        }
    }

    /// `org`'s things (none: mine), at the same place, nothing opened.
    #[must_use]
    pub fn show_org(&self, org: Option<OrgId>) -> Where {
        Where {
            org,
            last: self.last.clone(),
            app: self.app,
            ..Where::at(self.place)
        }
    }

    /// `opened` over what's showing, on its first tab. From the drawer or
    /// Signal it opens in its own place; the same thing again changes nothing.
    #[must_use]
    pub fn push(&self, opened: Opened) -> Where {
        if self.top() == Some(&opened) {
            return Where {
                sheet: false,
                drawer: false,
                ..self.clone()
            };
        }
        let (place, mut stack) = if self.drawer || self.place == Place::Rig {
            (opened.place(), Vec::new())
        } else {
            (self.place, self.stack.clone())
        };
        // Notes over a setlist keep the song and the tab it shows, for back.
        let (song, tab) = if matches!(opened, Opened::Notes(_)) {
            (self.song, self.tab)
        } else {
            (0, None)
        };
        stack.push(opened);
        Where {
            place,
            stack,
            tab,
            song,
            org: self.org.clone(),
            last: self.last.clone(),
            app: self.app,
            ..Where::default()
        }
    }

    /// Back: the sheet down, else the drawer in, else the top's first tab,
    /// else the top closed. At a place with nothing open, nothing.
    #[must_use]
    pub fn pop(&self) -> Where {
        if self.sheet || self.drawer {
            return Where {
                sheet: false,
                drawer: false,
                ..self.clone()
            };
        }
        let first = self.top().and_then(|top| top.tabs().first().copied());
        if self.tab() != first {
            return Where { tab: None, ..self.clone() };
        }
        let mut stack = self.stack.clone();
        let from_notes = matches!(stack.pop(), Some(Opened::Notes(_)));
        let tab = self.tab.filter(|_| from_notes && !stack.is_empty());
        // Back to a setlist under Notes keeps the song it showed.
        let song = if matches!(stack.last(), Some(Opened::Setlist(_))) {
            self.song
        } else {
            0
        };
        Where {
            place: self.place,
            stack,
            tab,
            song,
            org: self.org.clone(),
            last: self.last.clone(),
            app: self.app,
            ..Where::default()
        }
    }

    /// The top's tab `tab`; More puts the sheet up. A tab the top hasn't
    /// changes nothing.
    #[must_use]
    pub fn show_tab(&self, tab: Tab) -> Where {
        let Some(top) = self.top() else { return self.clone() };
        // Nor one of a set this app hasn't (Ignition's Session, Signal),
        // nor a page it hasn't (Ignition's Chart, Lyrics, Teams).
        if !top.tabs().contains(&tab) || tab.set().is_some_and(|set| !self.app.has(set)) || !self.app.has_tab(tab) {
            return self.clone();
        }
        if tab == Tab::More {
            return Where {
                sheet: true,
                ..self.clone()
            };
        }
        let first = top.tabs().first().copied();
        let mut last: Vec<Tab> = self
            .last
            .iter()
            .copied()
            .filter(|each| each.set().is_none() || each.set() != tab.set())
            .collect();
        if tab.set().is_some() {
            last.push(tab);
        }
        Where {
            tab: (Some(tab) != first).then_some(tab),
            sheet: false,
            last,
            ..self.clone()
        }
    }

    /// The tab last shown in `set`, if the top has it.
    pub fn last_in(&self, set: TabSet) -> Option<Tab> {
        let top = self.top()?;
        self.last
            .iter()
            .copied()
            .find(|tab| tab.set() == Some(set) && top.tabs().contains(tab))
    }

    /// Where a thumb's Session pages lead besides themselves (their foot has
    /// only those): the app's other sets, and More's pages that aren't among
    /// them. The Overview is Back's.
    pub fn beside_session(&self) -> Vec<(&'static str, crate::Press)> {
        let sets = self
            .sets()
            .into_iter()
            .filter(|set| !matches!(set, TabSet::Session | TabSet::Overview));
        let sets = sets.map(|set| (set.name(), crate::Press::Tab(set.main())));
        let more = self.app.more_by_thumb();
        sets.chain(more.map(|more| (more.name(), crate::Press::More(more)))).collect()
    }

    /// The pill's sets: the top's that this app has.
    pub fn sets(&self) -> Vec<TabSet> {
        let sets: Vec<TabSet> = self
            .top()
            .map(|top| top.sets().iter().copied().filter(|set| self.app.has(*set)).collect())
            .unwrap_or_default();
        // A split app shows one set at a time (no swipe, no dots): the
        // tab's, else the first.
        if self.app.view().is_some() {
            let showing = self
                .tab()
                .and_then(Tab::set)
                .filter(|set| sets.contains(set))
                .or_else(|| sets.first().copied());
            return showing.into_iter().collect();
        }
        sets
    }

    /// The pill's set showing: the tab's, else the first set.
    pub fn set(&self) -> Option<TabSet> {
        let sets = self.sets();
        self.tab()
            .and_then(Tab::set)
            .filter(|set| sets.contains(set))
            .or_else(|| sets.first().copied())
    }

    /// The pill on `set`, on the tab last shown in it, else its main tab:
    /// the screen changes with it. A set the top hasn't changes nothing.
    #[must_use]
    pub fn show_set(&self, set: TabSet) -> Where {
        match self.top() {
            Some(_) if self.sets().contains(&set) => self.show_tab(self.last_in(set).unwrap_or(set.main())),
            _ => self.clone(),
        }
    }

    /// The pill swiped `by` sets on (left, 1: the next), held at the first
    /// and the last.
    #[must_use]
    pub fn swipe_set(&self, by: isize) -> Where {
        // A split app's sets aren't swiped between.
        if self.app.view().is_some() {
            return self.clone();
        }
        let sets = self.sets();
        let Some(now) = self.set().and_then(|set| sets.iter().position(|each| *each == set)) else {
            return self.clone();
        };
        let next = now.saturating_add_signed(by).min(sets.len().saturating_sub(1));
        self.show_set(sets[next])
    }

    /// A split app's own view, from a setlist's Overview: its main tab
    /// (Ignition's live page). Studio, or nothing open: nothing changes.
    #[must_use]
    pub fn open_view(&self) -> Where {
        match (self.app.view(), self.top()) {
            (Some(view), Some(top)) if top.sets().contains(&view) => self.show_tab(view.main()),
            _ => self.clone(),
        }
    }

    /// What the pill shows: the set's tabs, and More when the set's round
    /// button isn't More already; for what has no sets, its own tabs.
    pub fn pill(&self, cued: bool) -> Vec<Tab> {
        let Some(top) = self.top() else { return Vec::new() };
        match self.set() {
            // A split app's Overview has Open in the round's place: More in the pill.
            Some(set) if self.app.view().is_some() => {
                let more = (set.has_more() || set == TabSet::Overview) && top.tabs().contains(&Tab::More) && !self.app.more().is_empty();
                self.app.tabs(set).iter().copied().chain(more.then_some(Tab::More)).collect()
            }
            Some(set) => set
                .tabs(cued)
                .iter()
                .copied()
                .chain((set.has_more() && top.tabs().contains(&Tab::More)).then_some(Tab::More))
                .collect(),
            None => top.tabs().to_vec(),
        }
    }

    /// Whether the transport (and the song's progress bar) shows under the
    /// page: a set's Chart and Lyrics, in Ignition each of its own tabs in a
    /// set (not Realtime's busk, which has no song), and in Signal each page
    /// of the rig there, the song played beside it.
    pub fn shows_transport(&self) -> bool {
        match (self.top(), self.tab()) {
            (Some(Opened::Setlist(_)), Some(Tab::Chart | Tab::Lyrics)) => true,
            (Some(Opened::Setlist(_)), Some(tab)) => {
                (self.drives_the_engine() && tab.is_lights()) || (self.app == App::Signal && tab.set() == Some(TabSet::Signal))
            }
            _ => false,
        }
    }

    /// Whether the transport here moves the engine's song (Ignition's
    /// tabs in a set: the lights and the bar follow what the engine has),
    /// not only the song Home shows (Chart and Lyrics).
    pub fn drives_the_engine(&self) -> bool {
        self.app == App::Ignition && matches!(self.top(), Some(Opened::Setlist(_))) && self.tab().is_some_and(Tab::is_lights)
    }

    /// Whether coming here from `was` opens the song here: into the app's
    /// own view (Session's arrangement and mixer, Ignition's lights), which
    /// shows what the engine has; the same song pressed again there too. Its
    /// other tabs, the song unchanged, and Chart and Lyrics, read from the
    /// files, open nothing.
    pub fn opens_from(&self, was: &Where) -> bool {
        let views = |at: &Where| {
            matches!(at.top(), Some(Opened::Setlist(_)))
                && at
                    .tab()
                    .is_some_and(|tab| matches!(tab, Tab::Session | Tab::Mixer | Tab::SessionFx | Tab::Editor) || tab.is_lights())
        };
        views(self) && (was == self || !(views(was) && was.top() == self.top() && was.song == self.song))
    }

    /// The round button beside the pill: the tab's own; for what has none
    /// (a place, Notes, a show), none.
    pub fn round(&self) -> Option<Round> {
        let top = self.top()?;
        let tab = self.tab()?;
        let round = tab.round();
        // A split app's Overview and Teams: Open, into the app's view.
        if round == Round::More && tab.set() == Some(TabSet::Overview) && self.app.view().is_some_and(|view| top.sets().contains(&view)) {
            return Some(Round::Open);
        }
        // More needs a sheet to open: a setlist's (its tabs have More), in
        // an app with something in it (Signal has nothing there).
        (round != Round::More || (top.tabs().contains(&Tab::More) && !self.app.more().is_empty())).then_some(round)
    }

    /// The song `by` songs on, of `songs`, held at the first and the last.
    #[must_use]
    pub fn step_song(&self, by: isize, songs: usize) -> Where {
        let last = songs.saturating_sub(1);
        let song = self.song.saturating_add_signed(by).min(last);
        Where { song, ..self.clone() }
    }

    /// The drawer out or in.
    #[must_use]
    pub fn with_drawer(&self, out: bool) -> Where {
        Where {
            drawer: out,
            ..self.clone()
        }
    }
}
