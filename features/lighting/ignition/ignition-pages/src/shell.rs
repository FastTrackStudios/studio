//! Ignition in the family's window: the live strip (what the room sees and
//! what can stop it), the pages at the foot of a phone or on the control
//! bar of a desktop. The app fills [`Shell`]; the window draws it.

use app_frame::frame::Frame;
use app_frame::look::Grounds;
use app_shell::ui::{Destination, FormFactor, Icon as ShellIcon, IconView};
use app_shell::{Theme, WindowId};
use dioxus::prelude::*;
use launcher_model::busk::Hold;
use launcher_model::console::HOLD_MS;
use launcher_model::navigation::Tab;

use launcher_view::{I, Icon};

use crate::parts::Guarded;
use crate::{AMBER, AMBER_INK, STYLE};

/// A page of the pill, and of the control bar on a wide window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Busking.
    #[default]
    Busk,
    /// The song's show: following the playback, or its cues stepped.
    Show,
    /// Looks, colours and the groups.
    Looks,
    Fx,
    Rig,
}

impl Page {
    pub const ALL: [Page; 5] = [Page::Busk, Page::Show, Page::Looks, Page::Fx, Page::Rig];

    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Page::Busk => "busk",
            Page::Show => "show",
            Page::Looks => "looks",
            Page::Fx => "fx",
            Page::Rig => "rig",
        }
    }

    #[must_use]
    pub fn named(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.id() == id)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Page::Busk => "Busk",
            Page::Show => "Show",
            Page::Looks => "Looks",
            Page::Fx => "FX",
            Page::Rig => "Rig",
        }
    }

    /// The tab a press on it opens.
    #[must_use]
    pub fn tab(self) -> Tab {
        match self {
            Page::Busk => Tab::Ignition,
            Page::Show => Tab::Cues,
            Page::Looks => Tab::Looks,
            Page::Fx => Tab::LightFx,
            Page::Rig => Tab::Rig,
        }
    }

    /// The page `tab` is on.
    #[must_use]
    pub fn of(tab: Tab) -> Page {
        match tab {
            Tab::Cues => Page::Show,
            Tab::Looks | Tab::LightColours | Tab::LightMacros => Page::Looks,
            Tab::LightFx => Page::Fx,
            Tab::Rig => Page::Rig,
            _ => Page::Busk,
        }
    }

    #[must_use]
    pub fn icon(self) -> ShellIcon {
        match self {
            // A bolt.
            Page::Busk => ShellIcon(&["M13 2 4 14h7l-1 8 9-12h-7z"]),
            // A list with a play mark.
            Page::Show => ShellIcon(&["M3 6h18", "M12 12h9", "M12 18h9", "m3 11 6 4-6 4z"]),
            // Three overlapping gels.
            Page::Looks => ShellIcon(&[
                "M12 3a5 5 0 1 0 0 10 5 5 0 0 0 0-10z",
                "M8 10.5a5 5 0 1 0 5 8",
                "M16 10.5a5 5 0 1 1-5 8",
            ]),
            Page::Fx => ShellIcon(&["M2 12c2.5-9 5-9 7.5 0s5 9 7.5 0c1-3.600 2-5.600 3-6.500", "M20 12h2"]),
            // Fixtures on a bar.
            Page::Rig => ShellIcon(&[
                "M3 5h18",
                "M7 5v3",
                "M17 5v3",
                "M4.500 8h5l1 5h-7z",
                "M14.500 8h5l1 5h-7z",
                "M5 17v2",
                "M9 17v2",
                "M15 17v2",
                "M19 17v2",
            ]),
        }
    }
}

/// What the lights are sent now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Output {
    /// What plays goes out.
    #[default]
    Live,
    /// The room holds what it saw when it was pressed.
    Blind,
    /// This device sends nothing (a browser, no output started).
    Off,
    /// An output isn't getting through: why, in words.
    Fault(String),
    /// Another machine sends the lights, this device plays it.
    Linked,
    /// That machine is being reached.
    Linking,
    /// That machine isn't answering: what the link says.
    Lost(String),
}

impl Output {
    #[must_use]
    pub fn word(&self) -> &'static str {
        match self {
            Output::Live => "OUTPUT",
            Output::Blind => "HELD",
            Output::Off => "NO OUT",
            Output::Fault(_) => "FAULT",
            Output::Linked => "LINKED",
            Output::Linking => "LINKING",
            Output::Lost(_) => "NO LINK",
        }
    }

    #[must_use]
    pub fn class(&self) -> &'static str {
        match self {
            Output::Live | Output::Linked => "live",
            Output::Blind => "blind",
            Output::Off | Output::Linking => "off",
            Output::Fault(_) | Output::Lost(_) => "fault",
        }
    }
}

/// What the live strip shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    /// The song (or the set, before one is up).
    pub song: String,
    /// The set it's in, or the venue.
    pub under: String,
    pub output: Output,
    /// The grand master, 0 to 1.
    pub master: f32,
    pub bpm: f64,
    pub hold: Option<Hold>,
    /// The stage's picture is showing.
    pub stage: bool,
    /// The set's song playing; none with nothing to play.
    pub playing: Option<bool>,
}

impl Default for Strip {
    fn default() -> Self {
        Strip {
            song: String::new(),
            under: String::new(),
            output: Output::Live,
            master: 1.0,
            bpm: 120.0,
            hold: None,
            stage: true,
            playing: None,
        }
    }
}

/// What the strip says under the song in place of the set, while there's
/// something to say of the lights ("Strobe slowed to 3 Hz").
#[derive(Clone, Copy, PartialEq)]
pub struct StripNote(pub Signal<Option<String>>);

/// A press on the window's own controls, for the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellPress {
    Page(Page),
    /// Home, or back from it.
    Home,
    /// The stage's picture on or off.
    Stage,
    /// The output held, or live again.
    Output,
    /// The masters opened.
    Master,
    /// The tempo tapped.
    Tap,
    /// Black out, or back.
    Black,
    /// Black out and panic opened, each a key to hold.
    Safety,
    /// The song played or paused; songs and sections stepped.
    Play,
    Song(isize),
    Section(isize),
}

/// What the app tells the window: filled from inside it, drawn by its bars.
#[derive(Clone, Copy, PartialEq)]
pub struct Shell {
    /// The window's size, once measured.
    pub size: ReadSignal<Option<(f64, f64)>>,
    pub page: Signal<Page>,
    /// Home is showing over the pages.
    pub home: Signal<bool>,
    pub strip: Signal<Strip>,
    pub on: Signal<Option<Callback<ShellPress>>>,
}

impl Shell {
    fn new(size: ReadSignal<Option<(f64, f64)>>) -> Shell {
        Shell {
            size,
            page: Signal::new(Page::Busk),
            home: Signal::new(false),
            strip: Signal::new(Strip::default()),
            on: Signal::new(None),
        }
    }

    pub fn press(self, press: ShellPress) {
        let on = *self.on.peek();
        if let Some(on) = on {
            on.call(press);
        }
    }
}

/// The window's shell, else one of this component's own (a page alone).
#[must_use]
pub fn use_shell() -> Shell {
    let own = use_hook(|| Shell::new(Signal::new(None).into()));
    try_use_context::<Shell>().unwrap_or(own)
}

/// A window this wide and high is a phone's: narrow, or a phone on its side.
#[must_use]
pub fn form_factor(width: f64, height: f64) -> FormFactor {
    if width < 600.0 || (height < 480.0 && width < 1000.0) {
        FormFactor::Phone
    } else {
        FormFactor::Desktop
    }
}

/// A phone held sideways: one bar and no foot, its height the page's.
#[must_use]
pub fn on_its_side(size: Option<(f64, f64)>) -> bool {
    size.is_some_and(|(width, height)| width > height && form_factor(width, height) == FormFactor::Phone)
}

/// The shell's theme: the family's greys, the accent amber.
#[must_use]
pub fn theme(phone: bool) -> Theme {
    let grounds = Grounds::SESSION;
    let theme = if phone {
        Theme::dark().set("--as-topbar-bg", grounds.seam).set("--as-topbar-border", "none")
    } else {
        app_frame::frame::theme(grounds)
    };
    theme
        .set("--as-bg", grounds.seam)
        .set("--as-surface", grounds.panel)
        .set("--as-raised", grounds.bar)
        .set("--as-border", grounds.rule)
        .set("--as-text", "#e8e9ec")
        .set("--as-muted", "#9a9ea7")
        .set("--as-accent", AMBER)
        .set("--as-accent-text", AMBER_INK)
        .set("--as-selected", "rgba(255, 138, 43, 0.20)")
        .set("--as-selected-text", AMBER)
}

/// Ignition's window. `size`: the window's, once measured; `tabs`: what
/// fills a desktop's title strip (mounted inside the shell, the open
/// shows); `children`: the pages.
#[component]
pub fn IgnitionFrame(
    title: String,
    size: ReadSignal<Option<(f64, f64)>>,
    #[props(default = WindowId::main())] window: WindowId,
    #[props(default)] tabs: Option<Element>,
    #[props(default)] over: Option<Element>,
    /// The app's own faces at the control bar's right end.
    #[props(default)]
    status: Option<Element>,
    children: Element,
) -> Element {
    let shell = use_context_provider(|| Shell::new(size));
    let form = use_memo(move || size().map_or(FormFactor::Phone, |(width, height)| form_factor(width, height)));
    let phone = form() == FormFactor::Phone;
    let side = use_memo(move || on_its_side(size()));
    let page = shell.page;
    let home = shell.home;
    // No room for the song on a narrow window's bar: it's the window's title.
    let song = use_memo(move || {
        let strip = shell.strip.read();
        (form() != FormFactor::Phone && !bar_has_transport(size()) && !strip.song.is_empty()).then(|| {
            if strip.under.is_empty() {
                strip.song.clone()
            } else {
                format!("{} \u{b7} {}", strip.song, strip.under)
            }
        })
    });
    let title = song().unwrap_or(title);
    // On a phone's side the notch is beside the page.
    let sides = match (phone, side()) {
        (true, true) => {
            "left:env(safe-area-inset-left, 0px); right:env(safe-area-inset-right, 0px); bottom:env(safe-area-inset-bottom, 0px);"
        }
        (true, false) => "left:env(safe-area-inset-left, 0px); right:env(safe-area-inset-right, 0px);",
        _ => "",
    };
    rsx! {
        style { {STYLE} }
        div { class: if side() { "gn-window side" } else { "gn-window" }, "data-ignition-window": page().id(), "data-form": if phone { "phone" } else { "desktop" }, style: "{sides}",
            Frame { title, window, phone,
                form: form(),
                theme: theme(phone),
                inside: tabs,
                phone_top_bar: phone.then(|| if side() { rsx! { DeskBar {} } } else { rsx! { LiveStrip {} } }),
                control_bar: (!phone).then(|| rsx! { DeskBar { status } }),
                over,
                destinations: if phone && !side() { Page::ALL.into_iter().map(|page| Destination::new(page.id(), page.label(), page.icon())).collect() } else { Vec::new() },
                destination: (!home()).then(|| page().id().to_owned()),
                on_destination: move |id: String| {
                    if let Some(page) = Page::named(&id) {
                        shell.press(ShellPress::Page(page));
                    }
                },
                {children}
            }
        }
    }
}

/// A desktop's title strip: the set's songs as tabs, the one open lit.
/// Given to [`IgnitionFrame`]'s `tabs` (a window with documents of its own
/// gives its own strip).
#[component]
pub fn SongTabs(songs: ReadSignal<Vec<String>>, open: ReadSignal<Option<usize>>, on_song: EventHandler<usize>) -> Element {
    app_frame::frame::use_strip("ignition/songs", move || {
        rsx! {
            div { class: "gn-song-tabs",
                for (n, title) in songs().into_iter().enumerate() {
                    app_frame::tabs::TabFace { key: "{n}", title, colour: None, open: open() == Some(n), onpress: move |()| on_song.call(n) }
                }
            }
        }
    });
    rsx! {}
}

/// A phone's top: the song (Home), the stage's switch and the live state.
#[component]
pub fn LiveStrip() -> Element {
    let shell = use_shell();
    let strip = shell.strip.read().clone();
    let (song, under, stage) = (
        if strip.song.is_empty() {
            "No song".to_owned()
        } else {
            strip.song.clone()
        },
        strip.under.clone(),
        strip.stage,
    );
    let home = (shell.home)();
    rsx! {
        div { class: "gn-strip", "data-strip": "",
            button { class: if home { "gn-strip-song on" } else { "gn-strip-song" }, "data-strip-press": "home", title: "Home",
                onclick: move |_| shell.press(ShellPress::Home),
                IconView { icon: if home { BACK } else { MENU }, size: 20.0 }
                span { class: "gn-strip-words",
                    b { "{song}" }
                    if !under.is_empty() {
                        i { "{under}" }
                    }
                }
            }
            button { class: "gn-strip-icon", "aria-pressed": "{stage}", title: "Stage picture", "data-strip-press": "stage", onclick: move |_| shell.press(ShellPress::Stage),
                IconView { icon: EYE, size: 20.0 }
            }
            LiveState { strip }
        }
    }
}

/// The live state and what can stop it: the output, the tempo, the master
/// and black out, always in the same order.
#[component]
fn LiveState(strip: Strip) -> Element {
    let shell = use_shell();
    let black = strip.hold == Some(Hold::BlackOut);
    let beat_ms = 60_000.0 / strip.bpm.max(20.0);
    let master = (strip.master * 100.0).round();
    let fault = match &strip.output {
        Output::Fault(why) | Output::Lost(why) => why.clone(),
        _ => String::new(),
    };
    rsx! {
        button { class: "gn-live out o-{strip.output.class()}", title: "{fault}", "data-strip-press": "output", "data-output": strip.output.class(),
            onclick: move |_| shell.press(ShellPress::Output),
            span { class: "gn-live-dot" }
            span { class: "gn-live-k", {strip.output.word()} }
        }
        button { class: "gn-live tempo", title: "Tap the tempo", "data-strip-press": "tap",
            onpointerdown: move |_| shell.press(ShellPress::Tap),
            b { "{strip.bpm.round()}" }
            span { class: "gn-live-k beat", style: "animation-duration:{beat_ms:.0}ms;", "TAP" }
        }
        button { class: if strip.master < 0.995 { "gn-live master down" } else { "gn-live master" }, title: "Masters", "data-strip-press": "master", "data-master": "{master}",
            onclick: move |_| shell.press(ShellPress::Master),
            b { "{master}" }
            span { class: "gn-live-k", "MASTER" }
        }
        Guarded { class: if black { "gn-live black on" } else { "gn-live black" }, ms: HOLD_MS, title: "Hold to black out", "data-strip-press": "black", "data-on": "{black}",
            on_fire: move |()| shell.press(ShellPress::Black),
            on_tap: move |()| shell.press(ShellPress::Safety),
            span { class: "gn-live-k", "BLACK" br {} "OUT" }
        }
    }
}

/// The width a control bar needs for the pages, the transport and what's
/// live side by side; under it the transport is at the page's foot.
const TRANSPORT_IN_THE_BAR: f64 = 1100.0;

/// Whether the window's control bar has the transport: a wide one's does.
#[must_use]
pub fn bar_has_transport(size: Option<(f64, f64)>) -> bool {
    size.is_some_and(|(width, height)| width >= TRANSPORT_IN_THE_BAR && form_factor(width, height) != app_shell::ui::FormFactor::Phone)
}

/// A desktop's control bar (and a phone's on its side): the pages, the song and its transport, the
/// live state.
#[component]
fn DeskBar(#[props(default)] status: Option<Element>) -> Element {
    let shell = use_shell();
    let strip = shell.strip.read().clone();
    let (page, home) = ((shell.page)(), (shell.home)());
    rsx! {
        div { class: "gn-bar", "data-strip": "",
            div { class: "gn-bar-side",
                button { class: "gn-bar-home", "aria-pressed": "{home}", title: "Home", "data-strip-press": "home", onclick: move |_| shell.press(ShellPress::Home),
                    IconView { icon: MENU, size: 18.0 }
                }
                div { class: "gn-tabs", role: "tablist",
                    for each in Page::ALL {
                        button { key: "{each.id()}", role: "tab", "aria-selected": if each == page && !home { "true" } else { "false" }, "data-page": each.id(),
                            onclick: move |_| shell.press(ShellPress::Page(each)),
                            IconView { icon: each.icon(), size: 16.0 }
                            "{each.label()}"
                        }
                    }
                }
            }
            if bar_has_transport((shell.size)()) {
                div { class: "gn-bar-middle",
                    if let Some(playing) = strip.playing {
                        Transport { playing, on: move |press| shell.press(press), size: 16 }
                    }
                    div { class: "gn-bar-song",
                        b { "{strip.song}" }
                        if !strip.under.is_empty() {
                            i { "{strip.under}" }
                        }
                    }
                }
            }
            div { class: "gn-bar-side right",
                {status}
                LiveState { strip }
            }
        }
    }
}

/// The song before, the section before, play, the section after, the song
/// after.
#[component]
pub fn Transport(playing: bool, on: EventHandler<ShellPress>, #[props(default = 20)] size: u32) -> Element {
    rsx! {
        div { class: "gn-transport",
            button { "data-home-press": "previous", title: "The song before", onclick: move |_| on.call(ShellPress::Song(-1)), Icon { name: I::SkipBack, size } }
            button { "data-home-press": "section-back", title: "The section before", onclick: move |_| on.call(ShellPress::Section(-1)), Icon { name: I::SectionBack, size } }
            button { class: if playing { "play on" } else { "play" }, "data-home-press": "play-song", title: if playing { "Pause" } else { "Play" }, onclick: move |_| on.call(ShellPress::Play),
                Icon { name: if playing { I::Pause } else { I::Play }, size: size + 2 }
            }
            button { "data-home-press": "section-forward", title: "The section after", onclick: move |_| on.call(ShellPress::Section(1)), Icon { name: I::SectionForward, size } }
            button { "data-home-press": "next", title: "The song after", onclick: move |_| on.call(ShellPress::Song(1)), Icon { name: I::Skip, size } }
        }
    }
}

const MENU: ShellIcon = ShellIcon(&["M4 6h16", "M4 12h16", "M4 18h10"]);
const BACK: ShellIcon = ShellIcon(&["m15 18-6-6 6-6"]);
const EYE: ShellIcon = ShellIcon(&[
    "M2 12s3.500-7 10-7 10 7 10 7-3.500 7-10 7S2 12 2 12z",
    "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z",
]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lighting_tab_is_on_a_page_and_each_page_opens_its_own() {
        for page in Page::ALL {
            assert_eq!(Page::of(page.tab()), page);
            assert_eq!(Page::named(page.id()), Some(page));
        }
        assert_eq!(Page::of(Tab::LightColours), Page::Looks);
        assert_eq!(Page::of(Tab::LightMacros), Page::Looks);
    }

    #[test]
    fn a_phone_is_a_phone_either_way_up() {
        assert_eq!(form_factor(402.0, 874.0), FormFactor::Phone);
        assert_eq!(form_factor(874.0, 402.0), FormFactor::Phone);
        assert_eq!(form_factor(820.0, 1180.0), FormFactor::Desktop);
        assert_eq!(form_factor(1440.0, 900.0), FormFactor::Desktop);
    }
}
