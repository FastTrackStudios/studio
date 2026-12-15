//! Keyflow's screens (docs/apps.md, "Keyflow"): Home (join a playing
//! Session, then the setlists), a set's songs, and the chart with its
//! part and transpose, following the Session joined. No launcher: it opens
//! on Home, or on the chart once a Session is joined.
//!
//! - [`model`]: what the screens show, as values ([`model::Library`],
//!   [`model::Following`], [`model::JoinCode`]), and its rules.
//! - [`screen`]: where a person is, each gesture a pure step.
//! - [`chart`]: [`chart::ChartSheet`], the one chart view (Keyflow's, and
//!   Session's chart pane), and [`chart::ReadingBar`].
//! - [`tokens`]: Keyflow's look.
//!
//! The host ([`KeyflowHost`], an assembly's) reads the library and holds
//! the link; the screens only draw what it says and tell it what's pressed.

pub mod chart;
mod home;
pub mod model;
pub mod screen;
mod sets;
pub mod tokens;

#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;

use crate::chart::{ChartSheet, ReadingBar, key_label};
use crate::home::Home;
use crate::model::{Following, JoinCode, Library, Link, Reading};
use crate::screen::{Screen, Tab};
use crate::sets::{Setlists, SongList};

/// How often the screens ask the host where the show is.
pub const FOLLOW_EVERY: Duration = Duration::from_millis(40);

/// What Keyflow's screens ask of the platform they run on.
pub trait KeyflowHost {
    /// The setlists and their charts.
    fn library(&self) -> Library;
    /// Join the Session `code` names (the link comes up in [`Self::following`]).
    fn join(&self, code: &JoinCode);
    /// Stop following.
    fn leave(&self);
    /// The link, the show as heard now, and the sessions offered.
    fn following(&self) -> Following;
}

/// The host, shared with the screens; equal when it's the same host.
#[derive(Clone)]
pub struct HostRef(pub Rc<dyn KeyflowHost>);

impl PartialEq for HostRef {
    fn eq(&self, other: &HostRef) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl KeyflowAppProps {
    /// [`KeyflowApp`]'s props, for a window or a test that makes the
    /// virtual DOM itself (they're not built by literal outside this crate).
    #[must_use]
    pub fn new(host: HostRef, width: f64, start: Screen) -> KeyflowAppProps {
        KeyflowAppProps { host, width, start }
    }
}

/// Keyflow at `width` logical px: a phone's tabs below it, else a sidebar.
#[component]
pub fn KeyflowApp(host: HostRef, width: f64, #[props(default)] start: Screen) -> Element {
    let library = use_signal(|| host.0.library());
    let mut following = use_signal(|| host.0.following());
    let mut screen = use_signal(|| start);
    let reading = use_signal(Reading::default);
    let polled = host.clone();
    use_future(move || {
        let host = polled.clone();
        async move {
            loop {
                futures_timer::Delay::new(FOLLOW_EVERY).await;
                let now = host.0.following();
                if *following.peek() != now {
                    let moved = screen.peek().heard(&library.peek(), now.show.as_ref());
                    if *screen.peek() != moved {
                        screen.set(moved);
                    }
                    following.set(now);
                }
            }
        }
    });
    let joining = host.clone();
    let on_join = move |code: JoinCode| {
        joining.0.join(&code);
        following.set(joining.0.following());
        screen.set(screen().joined());
    };
    let leaving = host.clone();
    let on_leave = move |()| {
        leaving.0.leave();
        following.set(leaving.0.following());
        screen.set(Screen {
            following: false,
            ..screen()
        });
    };
    let phone = width < tokens::PHONE_MAX;
    let now = screen();
    let page = match now.tab {
        Tab::Home => rsx! {
            Home {
                library,
                following,
                on_join,
                on_leave,
                on_set: move |at| screen.set(screen().set_shown(at)),
                on_chart: move |()| screen.set(screen().to(Tab::Chart)),
            }
        },
        Tab::Setlists => rsx! {
            Setlists {
                library,
                set: now.set,
                open: now.open,
                on_set: move |at: Option<usize>| screen.set(Screen { set: at, ..screen() }),
                on_song: move |open| screen.set(screen().opened(open)),
            }
        },
        Tab::Chart => rsx! { ChartPage { library, following, screen, reading, width: if phone { width } else { width - 288.0 } } },
    };
    rsx! {
        style { {tokens::sheet()} }
        div { class: if phone { "kf-app kf-phone" } else { "kf-app" }, "data-keyflow": "{now.tab.label()}",
            if !phone { Sidebar { library, screen } }
            div { class: "kf-main", {page} }
            if phone { TabBar { screen } }
        }
    }
}

/// The wide sidebar: Keyflow's places, then the open set's songs.
#[component]
fn Sidebar(library: ReadSignal<Library>, screen: Signal<Screen>) -> Element {
    let mut screen = screen;
    let now = screen();
    let shown = library();
    let set = now.set.and_then(|at| shown.sets.get(at).map(|set| (at, set.clone())));
    rsx! {
        nav { class: "kf-side",
            div { class: "kf-brand", span { class: "kf-mark", "K" } "Keyflow" }
            div { class: "kf-nav",
                for tab in Tab::ALL {
                    button { key: "{tab.label()}", class: "kf-nav-row", "aria-current": if now.tab == tab { "page" } else { "false" }, "data-keyflow-tab": "{tab.label()}",
                        onclick: move |_| screen.set(screen().to(tab)),
                        span { class: "kf-tab-icon", "{tab.glyph()}" }
                        "{tab.label()}"
                    }
                }
            }
            if let Some((at, set)) = set {
                h2 { class: "kf-heading", "{set.name}" }
                div { style: "padding: 0 10px 20px;",
                    SongList { songs: set.songs.iter().map(|song| song.title.clone()).collect::<Vec<_>>(), set: at, open: now.open, on_song: move |open| screen.set(screen().opened(open)) }
                }
            }
        }
    }
}

/// A phone's tabs.
#[component]
fn TabBar(screen: Signal<Screen>) -> Element {
    let mut screen = screen;
    let now = screen().tab;
    rsx! {
        nav { class: "kf-tabs",
            for tab in Tab::ALL {
                button { key: "{tab.label()}", class: "kf-tab", "aria-current": if now == tab { "page" } else { "false" }, "data-keyflow-tab": "{tab.label()}",
                    onclick: move |_| screen.set(screen().to(tab)),
                    span { class: "kf-tab-icon", "{tab.glyph()}" }
                    "{tab.label()}"
                }
            }
        }
    }
}

/// The chart tab: the song open, stepped through its set, its part and
/// transpose the reader's, following the Session joined.
#[component]
fn ChartPage(
    library: ReadSignal<Library>,
    following: ReadSignal<Following>,
    screen: Signal<Screen>,
    reading: Signal<Reading>,
    width: f64,
) -> Element {
    let mut screen = screen;
    let now = screen();
    let shown = library();
    let Some((open, song)) = now.open.and_then(|open| open.song(&shown).map(|song| (open, song.clone()))) else {
        return rsx! {
            div { class: "kf-empty", "data-keyflow-page": "chart",
                span { class: "kf-row-title", "No chart open" }
                span { "Pick a song from a setlist, or join a playing Session from Home." }
                button { class: "kf-button", onclick: move |_| screen.set(screen().to(Tab::Setlists)), "Open a setlist" }
            }
        };
    };
    let held = reading();
    let Some(chart) = held.chart(&song).cloned() else {
        return rsx! { div { class: "kf-empty", "data-keyflow-page": "chart", "{song.title} has no chart yet." } };
    };
    let heard = following();
    let joined = !matches!(heard.link, Link::Off);
    let show = heard.show.filter(|show| now.following && show.entry == Some(song.entry));
    let playhead = show.as_ref().map_or(-1.0, |show| show.seconds);
    let section = show.as_ref().and_then(|show| show.section.clone());
    let count = shown.sets.get(open.set).map_or(0, |set| set.songs.len());
    let meta = section.unwrap_or_else(|| format!("{} of {count}", open.song + 1));
    rsx! {
        div { class: "kf-bar", "data-keyflow-page": "chart",
            button { class: "kf-round", "aria-label": "Previous song", "data-keyflow-step": "back", onclick: move |_| screen.set(screen().stepped(&library.peek(), false)), "‹" }
            div { class: "kf-bar-title",
                span { class: "kf-bar-song", "data-keyflow-song-open": "{song.title}", "{song.title}" }
                span { class: if show.is_some() { "kf-bar-meta kf-section" } else { "kf-bar-meta" }, "data-keyflow-section": "{meta}", "{meta}" }
            }
            button { class: "kf-round", "aria-label": "Next song", "data-keyflow-step": "ahead", onclick: move |_| screen.set(screen().stepped(&library.peek(), true)), "›" }
        }
        ReadingBar { reading, parts: song.charts.iter().map(|chart| chart.label.clone()).collect::<Vec<_>>(), written_in: key_label(&chart.text, held.transpose),
            if joined {
                button { class: "kf-chip", "aria-pressed": "{now.following}", "data-keyflow-follow": "",
                    onclick: move |_| screen.set(screen().follow(&library.peek(), following.peek().show.as_ref())),
                    "Follow"
                }
            }
        }
        div { class: "kf-chart",
            ChartSheet {
                key: "{song.entry}-{held.part}",
                title: song.title.clone(),
                text: chart.text,
                page: chart.page,
                tempo: chart.tempo,
                width: (width as f32 - 8.0).max(200.0),
                transpose: held.transpose,
                playhead,
                quiet: true,
            }
        }
    }
}
