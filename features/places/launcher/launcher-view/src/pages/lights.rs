//! Ignition's tabs (a setlist's, and Realtime's), laid out as a phone's
//! video page with its comments: the stage's feed across the top (16:9
//! today: [`FEED_ASPECT`]), the panel's whole width, the same on every
//! Ignition tab; and under it, down to the pill, a sheet of that tab's
//! controls. The feed is the app's to draw (the phone's stage in process,
//! the desktop's stage-viz pane), rendered into that rectangle alone. A
//! press on the feed shows the visualizer's settings over it, as a video's
//! controls come up; the sheet's head hides the feed (the sheet takes the
//! whole height) and shows it again.

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress, Energy, Hold};
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_model::ignition::{Ask, Colour, Cue, Fx, Ignition, IgnitionPress, Listen, Look, MASTER_STEPS, Mode, Shows};
use launcher_model::navigation::Tab;

use crate::icons::{I, Icon};

/// The feed's shape: 16:9.
pub const FEED_ASPECT: (u32, u32) = (16, 9);

/// The feed's height for a panel `width` wide (a phone's 402 pt, 226 pt).
#[must_use]
pub fn feed_height(width: f64) -> f64 {
    (width * f64::from(FEED_ASPECT.1) / f64::from(FEED_ASPECT.0)).round()
}

/// The sections of `tab`'s controls: to be designed, none wired yet but
/// Ignition's output, which says where the lights go.
#[must_use]
pub fn sections(tab: Tab) -> &'static [&'static str] {
    match tab {
        Tab::Ignition => &["Output", "Now", "Master", "Blackout and flash", "Tap tempo"],
        Tab::Looks => &["Looks", "Color", "Position", "Beam"],
        Tab::LightFx => &["Chases", "Strobe", "Movement", "Speed"],
        Tab::Rig => &["Groups", "Fixtures"],
        Tab::Cues => &["Cue list"],
        Tab::Overview
        | Tab::Notes
        | Tab::Chart
        | Tab::Lyrics
        | Tab::Session
        | Tab::Mixer
        | Tab::SessionFx
        | Tab::Signal
        | Tab::Switches
        | Tab::Macros
        | Tab::Browser
        | Tab::More
        | Tab::Album
        | Tab::Review => &[],
    }
}

/// Where the lights can go: the stage only (what works today), this phone
/// as the desk, or a desk joined on the network (Studio on a Mac or an
/// iPad). The two last are coming.
pub const OUTPUTS: [(&str, bool); 3] = [("Preview only", true), ("This phone as the desk", false), ("Join a desk", false)];

/// The visualizer's settings, over the feed when it's pressed: the view,
/// the picture's quality, the haze, and the rest. None is wired yet.
pub const SETTINGS: [(&str, I); 4] = [("View", I::Video), ("Quality", I::Layers), ("Haze", I::Moon), ("Settings", I::Settings)];

/// Whether the visualizer's settings show after a press on the feed.
#[must_use]
pub fn settings_after_press(showing: bool) -> bool {
    !showing
}

/// An Ignition tab: `feed` (the stage) at the top; `tab`'s controls under
/// it, with `status` (where the lights come from, what a frame takes).
/// `on_feed` is told when the feed is hidden (false) or shown again: a
/// hidden feed's stage needn't draw.
#[component]
pub fn LightsView(
    feed: Element,
    tab: Tab,
    status: String,
    #[props(default)] on_feed: Option<EventHandler<bool>>,
    /// The song's shows (none: Realtime, or nothing programmed).
    #[props(default)]
    shows: Shows,
    /// Where the playback is, seconds into the song.
    #[props(default)]
    at: f64,
    /// Told what a press asks of the app (load a show, go to a cue).
    #[props(default)]
    on_ask: Option<EventHandler<Ask>>,
    /// Ignition's first tab put in this mode (a gallery's page, a link).
    #[props(default)]
    start: Option<Mode>,
    /// The show's desk (Looks, FX and Rig play it); none: not here.
    #[props(default)]
    desk: Option<PhoneDesk>,
    /// Told each press on the desk.
    #[props(default)]
    on_desk: Option<EventHandler<DeskPress>>,
    /// The rig's addresses (Rig's other half); none: not here.
    #[props(default)]
    patch: Option<launcher_model::address::PhonePatch>,
    /// Told each press on the addresses.
    #[props(default)]
    on_address: Option<EventHandler<launcher_model::address::AddressPress>>,
    /// Told the busk's controls each time a press changes them.
    #[props(default)]
    on_busk: Option<EventHandler<Busk>>,
    /// The fixture the Rig tab tests, read by the app; none: not testing.
    #[props(default)]
    tested: Option<fixture_test::TestedFixture>,
    /// Told each press of the fixture tester.
    #[props(default)]
    on_test: Option<EventHandler<playback::PlaybackAction>>,
    /// Whether the visualizer shows, kept by the app so it stays as it was
    /// from one Ignition tab to the next; none: this page's own.
    #[props(default)]
    visualizer: Option<Signal<bool>>,
) -> Element {
    let mut settings = use_signal(|| false);
    let own = use_signal(|| true);
    let mut shown = visualizer.unwrap_or(own);
    let toggle = move |()| {
        let now = !shown();
        shown.set(now);
        settings.set(false);
        if let Some(on_feed) = on_feed {
            on_feed.call(now);
        }
    };
    rsx! {
        div { class: "ln-lights", "data-home-lights": "{tab.name()}", "data-lights-feed-shown": "{shown}",
            if shown() {
                div { class: "ln-lights-feed", "data-lights-feed": "", onclick: move |_| settings.set(settings_after_press(settings())),
                    {feed}
                    if settings() {
                        VisualizerSettings {}
                    }
                }
            }
            LightControls { tab, status, feed_shown: shown(), on_toggle_feed: toggle, shows, at, on_ask, on_busk, start, desk, on_desk, patch, on_address, tested, on_test }
        }
    }
}

/// What the sheet's handle does now.
fn toggle_title_of(feed_shown: bool) -> &'static str {
    if feed_shown { "Hide the visualizer" } else { "Show the visualizer" }
}

/// The visualizer's settings, a row of round buttons across the feed's top.
#[component]
pub fn VisualizerSettings() -> Element {
    rsx! {
        div { class: "ln-viz-settings", "data-lights-settings": "",
            for (name, icon) in SETTINGS {
                button { key: "{name}", class: "ln-viz-set", title: "{name}", "data-lights-setting": "{name}",
                    // Not wired: a press here isn't the feed's.
                    onclick: move |event| event.stop_propagation(),
                    Icon { name: icon, size: 20 }
                }
            }
        }
    }
}

/// `tab`'s controls, a sheet under the feed: its handle, its head (the
/// visualizer hidden or shown), the feed's status line and the tab's
/// sections (empty: to be designed; Ignition's output says where the
/// lights go).
#[component]
pub fn LightControls(
    tab: Tab,
    status: String,
    feed_shown: bool,
    on_toggle_feed: EventHandler<()>,
    #[props(default)] shows: Shows,
    #[props(default)] at: f64,
    #[props(default)] on_ask: Option<EventHandler<Ask>>,
    #[props(default)] on_busk: Option<EventHandler<Busk>>,
    #[props(default)] start: Option<Mode>,
    #[props(default)] desk: Option<PhoneDesk>,
    #[props(default)] on_desk: Option<EventHandler<DeskPress>>,
    #[props(default)] patch: Option<launcher_model::address::PhonePatch>,
    #[props(default)] on_address: Option<EventHandler<launcher_model::address::AddressPress>>,
    #[props(default)] tested: Option<fixture_test::TestedFixture>,
    #[props(default)] on_test: Option<EventHandler<playback::PlaybackAction>>,
) -> Element {
    // The Cues tab (a dedicated show's): the show's cue list, stepped.
    let busking = tab == Tab::Ignition || tab == Tab::Cues;
    let start = if tab == Tab::Cues && shows.loaded.is_some() { Some(Mode::Cues) } else { start };
    let desk_press = use_callback(move |press: DeskPress| {
        if let Some(on_desk) = on_desk {
            on_desk.call(press);
        }
    });
    // The Rig tab has a page when there's a rig, desk or no desk.
    let desk = if tab == Tab::Rig && desk.is_none() && patch.is_some() { Some(PhoneDesk::default()) } else { desk };
    if let (Some(desk), Tab::Looks | Tab::LightFx | Tab::Rig) = (desk, tab) {
        let outputs: Vec<(String, bool)> = OUTPUTS.iter().map(|(name, works)| ((*name).to_owned(), *works)).collect();
        return rsx! {
            section { class: "bk-surface", "data-lights-controls": "{tab.name()}",
                button { class: "bk-handle", title: toggle_title_of(feed_shown), "data-lights-press": "feed", onclick: move |_| on_toggle_feed.call(()),
                    span {}
                }
                div { class: "bk", "data-desk-tab": "{tab.name()}",
                    match tab {
                        Tab::Looks => rsx! { crate::pages::desk::PhoneLooks { desk, press: desk_press } },
                        Tab::LightFx => rsx! { crate::pages::desk::PhoneFx { desk, press: desk_press } },
                        _ => rsx! { crate::pages::desk::PhoneRig { desk, press: desk_press, outputs, patch, on_address, tested, on_test } },
                    }
                }
            }
        };
    }
    let toggle_title = if feed_shown { "Hide the visualizer" } else { "Show the visualizer" };
    if busking {
        // A performance surface: no head, no words about it, the handle
        // alone hiding or showing the stage above.
        return rsx! {
            section { class: "bk-surface", "data-lights-controls": "{tab.name()}",
                button { class: "bk-handle", title: toggle_title, "data-lights-press": "feed", onclick: move |_| on_toggle_feed.call(()),
                    span {}
                }
                IgnitionControls { shows, at, on_ask, on_busk, start }
            }
        };
    }
    rsx! {
        section { class: "ln-controls", "data-lights-controls": "{tab.name()}",
            div { class: "ln-ctl-handle" }
            div { class: "ln-ctl-head",
                h2 { class: "ln-ctl-title", "{tab.name()}" }
                div { class: "ln-ctl-tools",
                    button { class: "ln-ctl-tool", title: toggle_title, "data-lights-press": "feed",
                        onclick: move |_| on_toggle_feed.call(()),
                        Icon { name: if feed_shown { I::ChevDown } else { I::Video }, size: 22 }
                    }
                }
            }
            div { class: "ln-ctl-body",
                if !status.is_empty() {
                    p { class: "ln-ctl-status", "data-lights-status": "{status}", "{status}" }
                }
                for name in sections(tab).iter() {
                    div { key: "{name}", class: "ln-sec", "data-lights-section": "{name}",
                        h3 { class: "ln-h", "{name}" }
                        if *name == "Output" {
                            for (output, works) in OUTPUTS {
                                div { key: "{output}", class: if works { "ln-ctl-row on" } else { "ln-ctl-row" }, "data-lights-output": "{output}",
                                    span { "{output}" }
                                    if !works {
                                        span { class: "ln-ctl-soon", "Coming" }
                                    }
                                }
                            }
                        } else {
                            div { class: "ln-ctl-row", "—" }
                        }
                    }
                }
            }
        }
    }
}

/// Ignition's first tab: the show bar (the show loaded, which opens the
/// song's shows; taking over from it and going back), then the page of
/// whichever of the four ways it's in ([`Mode`]): by hand, auto, the cue
/// list, or following the playback. The holds sit at the foot of each.
#[component]
pub fn IgnitionControls(
    shows: Shows,
    #[props(default)] at: f64,
    #[props(default)] on_ask: Option<EventHandler<Ask>>,
    #[props(default)] on_busk: Option<EventHandler<Busk>>,
    #[props(default)] start: Option<Mode>,
) -> Element {
    let begun = move |shows: &Shows| {
        let mut ig = Ignition::new(shows.clone());
        if let Some(mode) = start {
            ig.put(mode);
        }
        ig
    };
    let mut ig = use_signal(|| begun(&shows));
    // Another song (its own shows), or another mode asked: the page as it starts.
    let mut was = use_signal(|| (shows.clone(), start));
    if *was.peek() != (shows.clone(), start) {
        was.set((shows.clone(), start));
        ig.set(begun(&shows));
    }
    let mut picking = use_signal(|| false);
    let press = use_callback(move |press: IgnitionPress| {
        let busked = matches!(press, IgnitionPress::Busk(_));
        let ask = ig.write().press(press);
        if let (Some(ask), Some(on_ask)) = (ask, on_ask) {
            on_ask.call(ask);
        }
        if busked && let Some(on_busk) = on_busk {
            on_busk.call(ig.read().busk.clone());
        }
    });
    let now = ig.read().clone();
    let mode = now.mode();
    let loaded = now.shows.loaded.clone();
    rsx! {
        div { class: "bk", "data-lights-busk": "", "data-ignition-mode": "{mode.name()}",
            div { class: "ig-bar",
                button { class: if loaded.is_some() { "ig-show on" } else { "ig-show" }, "data-ignition-press": "shows",
                    onclick: move |_| picking.set(!picking()),
                    Icon { name: I::Cues, size: 18 }
                    span { class: "ig-show-name", {loaded.clone().unwrap_or_else(|| "No show".into())} }
                    Icon { name: I::ChevDown, size: 16 }
                }
                if loaded.is_some() {
                    if now.taken_over {
                        button { class: "ig-take back", "data-ignition-press": "resume", onclick: move |_| press.call(IgnitionPress::Resume), "Back to show" }
                    } else {
                        button { class: "ig-take", "data-ignition-press": "take-over", onclick: move |_| press.call(IgnitionPress::TakeOver), "Take over" }
                    }
                }
            }
            if picking() {
                div { class: "ig-picker", "data-ignition-picker": "",
                    for name in now.shows.names.clone() {
                        button { key: "{name}", class: if loaded.as_deref() == Some(name.as_str()) && !now.taken_over { "ig-pick on" } else { "ig-pick" }, "data-ignition-show": "{name}",
                            onclick: {
                                let name = name.clone();
                                move |_| {
                                    picking.set(false);
                                    press.call(IgnitionPress::Load(name.clone()));
                                }
                            },
                            Icon { name: I::Cues, size: 18 }
                            span { "{name}" }
                        }
                    }
                    button { class: if !now.running_show() { "ig-pick on" } else { "ig-pick" }, "data-ignition-show": "",
                        onclick: move |_| {
                            picking.set(false);
                            press.call(IgnitionPress::TakeOver);
                        },
                        Icon { name: I::Bulb, size: 18 }
                        span { "No show · busk live" }
                    }
                }
            }
            match mode {
                Mode::Synced | Mode::Cues => rsx! {
                    div { class: "ig-seg",
                        button { class: "ig-seg-b", disabled: !now.shows.playback, "aria-pressed": if mode == Mode::Synced { "true" } else { "false" }, "data-ignition-press": "synced",
                            onclick: move |_| press.call(IgnitionPress::Synced(true)),
                            Icon { name: I::Wave, size: 16 } "Synced"
                        }
                        button { class: "ig-seg-b", "aria-pressed": if mode == Mode::Cues { "true" } else { "false" }, "data-ignition-press": "cues",
                            onclick: move |_| press.call(IgnitionPress::Synced(false)),
                            Icon { name: I::Cues, size: 16 } "Cue list"
                        }
                    }
                },
                Mode::Auto | Mode::Manual => rsx! {
                    div { class: "bk-top",
                        button { class: "bk-auto", "aria-pressed": if now.busk.auto { "true" } else { "false" }, "data-busk-press": "auto", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Auto)),
                            span { class: "bk-switch", span { class: "bk-knob" } }
                            span { class: "bk-word", "Auto" }
                        }
                        button { class: "bk-talk", "aria-pressed": if now.busk.talking { "true" } else { "false" }, "data-busk-press": "talking", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Talking)),
                            Icon { name: I::Mic, size: 18 }
                            span { class: "bk-word", "Talking" }
                        }
                    }
                },
            }
            Holds { ig: now.clone(), press }
            match mode {
                Mode::Manual => rsx! { ManualPage { ig: now.clone(), press } },
                Mode::Auto => rsx! { AutoPage { ig: now.clone(), press } },
                Mode::Cues => rsx! { CuesPage { ig: now.clone(), press } },
                Mode::Synced => rsx! { SyncedPage { ig: now.clone(), at, press } },
            }
        }
    }
}

/// By hand: a colour, a look in it, an effect to the tempo, the strobe
/// while held, the master and the tempo.
#[component]
fn ManualPage(ig: Ignition, press: Callback<IgnitionPress>) -> Element {
    let (lit, on_look, on_fx, strobe, hex) = (ig.colour, ig.look, ig.fx, ig.strobe, ig.colour.hex());
    rsx! {
        div { class: "ig-colours",
            for colour in Colour::ALL {
                button { key: "{colour.name()}", class: "ig-colour", title: "{colour.name()}", "aria-pressed": if lit == colour { "true" } else { "false" },
                    "data-ignition-colour": "{colour.name()}",
                    onclick: move |_| press.call(IgnitionPress::Colour(colour)),
                    span { class: "ig-colour-chip", style: "background:{colour.hex()};" }
                }
            }
        }
        div { class: "ig-looks",
            for look in Look::ALL {
                button { key: "{look.name()}", class: "ig-look", "aria-pressed": if on_look == look { "true" } else { "false" }, "data-ignition-look": "{look.name()}",
                    style: "--c:{hex};",
                    onclick: move |_| press.call(IgnitionPress::Look(look)),
                    span { class: "ig-look-lamp" }
                    "{look.name()}"
                }
            }
        }
        div { class: "ig-fx-row",
            div { class: "ig-fx",
                for fx in Fx::ALL {
                    button { key: "{fx.name()}", class: "ig-fx-b", "aria-pressed": if on_fx == Some(fx) { "true" } else { "false" }, "data-ignition-fx": "{fx.name()}",
                        onclick: move |_| press.call(IgnitionPress::Fx(fx)),
                        "{fx.name()}"
                    }
                }
            }
            button { class: "ig-strobe", "aria-pressed": if strobe { "true" } else { "false" }, "data-ignition-press": "strobe",
                onpointerdown: move |_| press.call(IgnitionPress::Strobe(true)),
                onpointerup: move |_| press.call(IgnitionPress::Strobe(false)),
                onpointerleave: move |_| press.call(IgnitionPress::Strobe(false)),
                "Strobe"
            }
        }
        Master { ig: ig.clone(), press }
        Tempo { ig, press }
    }
}

/// Auto: what it listens to, the energy lever, the sections stepped, the tempo.
#[component]
fn AutoPage(ig: Ignition, press: Callback<IgnitionPress>) -> Element {
    let stop = Energy::ALL.iter().position(|energy| *energy == ig.busk.energy).unwrap_or(1);
    // The thumb's centre: each stop the middle of its quarter.
    let thumb = 12.5 + 25.0 * stop as f64;
    let (heard, energy_name) = (ig.listen, ig.busk.energy.name());
    rsx! {
        div { class: "ig-listen",
            span { class: "ig-label", "Listening to" }
            for listen in Listen::ALL {
                button { key: "{listen.name()}", class: "ig-chip", "aria-pressed": if heard == listen { "true" } else { "false" }, "data-ignition-listen": "{listen.name()}",
                    onclick: move |_| press.call(IgnitionPress::Listen(listen)),
                    "{listen.name()}"
                }
            }
        }
        div { class: "bk-lever", "data-busk-lever": "{energy_name}",
            div { class: "bk-track",
                div { class: "bk-fill e{stop}", style: "width:{thumb}%;" }
                div { class: "bk-thumb e{stop}", style: "left:{thumb}%;" }
                for energy in Energy::ALL {
                    button { key: "{energy.name()}", class: "bk-stop", title: "{energy.name()}", "data-busk-energy": "{energy.name()}",
                        onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Energy(energy))),
                    }
                }
            }
            div { class: "bk-ticks",
                for (n , energy) in Energy::ALL.into_iter().enumerate() {
                    span { key: "{energy.name()}", class: if n == stop { "bk-tick on e{n}" } else { "bk-tick" }, "{energy.name()}" }
                }
            }
        }
        div { class: "bk-pads",
            button { class: "bk-pad bk-step", "data-busk-press": "section-back", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Section(-1))),
                Icon { name: I::SectionBack, size: 30 }
                span { class: "bk-pad-word", "Previous" }
            }
            button { class: "bk-pad bk-step", "data-busk-press": "section-forward", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Section(1))),
                Icon { name: I::SectionForward, size: 30 }
                span { class: "bk-pad-word", "Next" }
            }
        }
        Tempo { ig, press }
    }
}

/// A show's cue list, stepped: the cue on, GO (saying what it goes to),
/// back, the list.
#[component]
fn CuesPage(ig: Ignition, press: Callback<IgnitionPress>) -> Element {
    let cues = ig.shows.cues.clone();
    let on = ig.cue;
    let next = on.map_or(0, |n| n + 1);
    let now_name = on.and_then(|n| cues.get(n)).map_or_else(|| "Standing by".to_owned(), |cue| cue.name.clone());
    let next_cue = cues.get(next).map(|cue| (next + 1, cue.name.clone()));
    let ended = next_cue.is_none();
    rsx! {
        div { class: "ig-now",
            span { class: "ig-num", {on.map_or_else(|| "0".to_owned(), |n| (n + 1).to_string())} }
            div { class: "ig-now-words",
                span { class: "ig-now-name", "{now_name}" }
                span { class: "ig-now-of", "of {cues.len()} cues" }
            }
        }
        div { class: "ig-go-row",
            button { class: "ig-back", title: "Back a cue", "data-ignition-press": "back", disabled: on.is_none(), onclick: move |_| press.call(IgnitionPress::Back),
                Icon { name: I::SkipBack, size: 26 }
            }
            button { class: "ig-go", "data-ignition-press": "go", disabled: ended, onclick: move |_| press.call(IgnitionPress::Go),
                span { class: "ig-go-word", "GO" }
                span { class: "ig-go-next",
                    match next_cue {
                        Some((n, name)) => rsx! { "{n}  {name}" },
                        None => rsx! { "End of the list" },
                    }
                }
            }
        }
        CueList { cues, on, press }
    }
}

/// A show following the playback: the cue it's in and how far through, the
/// whole show as a strip with the playhead on it, the master, the cues (a
/// press seeks there).
#[component]
fn SyncedPage(ig: Ignition, at: f64, press: Callback<IgnitionPress>) -> Element {
    let on = ig.cue_at(at);
    let cues = ig.shows.cues.clone();
    let now_name = on.and_then(|n| cues.get(n)).map_or_else(|| "Before the first cue".to_owned(), |cue| cue.name.clone());
    let next = on.map_or(0, |n| n + 1);
    let next_words = cues.get(next).map_or_else(|| "Last cue".to_owned(), |cue| format!("{}  {} in {}", next + 1, cue.name, clock(cue.at - at)));
    // The show's length: its last cue plus as long again as the cue before it ran.
    let end = match cues.as_slice() {
        [] => 1.0,
        [.., before, last] => last.at + (last.at - before.at).max(1.0),
        [only] => only.at + 30.0,
    }
    .max(at)
    .max(1.0);
    let head = (at / end * 100.0).clamp(0.0, 100.0);
    let spans: Vec<(f64, f64, bool)> = cues
        .iter()
        .enumerate()
        .map(|(n, cue)| {
            let until = cues.get(n + 1).map_or(end, |after| after.at);
            (cue.at / end * 100.0, ((until - cue.at) / end * 100.0).max(0.0), on == Some(n))
        })
        .collect();
    let count = spans.len();
    rsx! {
        div { class: "ig-follow",
            div { class: "ig-follow-top",
                span { class: "ig-live", span { class: "ig-live-dot" } "Following playback" }
                span { class: "ig-clock", {clock(at)} }
            }
            div { class: "ig-follow-now",
                span { class: "ig-num", {on.map_or_else(|| "0".to_owned(), |n| (n + 1).to_string())} }
                span { class: "ig-now-name", "{now_name}" }
            }
            div { class: "ig-strip", "data-ignition-strip": "{count}",
                for (n , (left , width , lit)) in spans.into_iter().enumerate() {
                    span { key: "{n}", class: if lit { "ig-strip-cue on" } else { "ig-strip-cue" }, style: "left:{left:.2}%; width:{width:.2}%;" }
                }
                span { class: "ig-strip-head", style: "left:{head:.2}%;" }
            }
            span { class: "ig-next", "Next  {next_words}" }
        }
        Master { ig, press }
        CueList { cues, on, press }
    }
}

/// A show's cues: those played dimmed, the one on lit, the next marked; a
/// press goes there.
#[component]
fn CueList(cues: Vec<Cue>, on: Option<usize>, press: Callback<IgnitionPress>) -> Element {
    let count = cues.len();
    let next = on.map_or(0, |n| n + 1);
    rsx! {
        div { class: "ig-cues", "data-ignition-cues": "{count}",
            if count == 0 {
                p { class: "ig-empty", "This show has no cues." }
            }
            for (n , cue) in cues.into_iter().enumerate() {
                button { key: "{n}",
                    class: if on == Some(n) { "ig-cue on" } else if on.is_some_and(|on| n < on) { "ig-cue done" } else { "ig-cue" },
                    "data-ignition-cue": "{n}",
                    onclick: move |_| press.call(IgnitionPress::Cue(n)),
                    span { class: "ig-cue-n", "{n + 1}" }
                    span { class: "ig-cue-name", "{cue.name}" }
                    if n == next {
                        span { class: "ig-cue-next", "Next" }
                    }
                    span { class: "ig-cue-at", {clock(cue.at)} }
                }
            }
        }
    }
}

/// `seconds` as m:ss.
fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// The master, ten steps: a press sets it.
#[component]
fn Master(ig: Ignition, press: Callback<IgnitionPress>) -> Element {
    let master = ig.master;
    let percent = u32::from(master) * 100 / u32::from(MASTER_STEPS);
    rsx! {
        div { class: "ig-master", "data-ignition-master": "{master}",
            span { class: "ig-master-label", "Master" }
            div { class: "ig-steps",
                for step in 1..=MASTER_STEPS {
                    button { key: "{step}", class: if step <= master { "ig-step on" } else { "ig-step" },
                        onclick: move |_| press.call(IgnitionPress::Master(if step == 1 && master == 1 { 0 } else { step })),
                    }
                }
            }
            span { class: "ig-pct", "{percent}%" }
        }
    }
}

/// The tapped tempo, halved and doubled.
#[component]
fn Tempo(ig: Ignition, press: Callback<IgnitionPress>) -> Element {
    let started = use_hook(std::time::Instant::now);
    rsx! {
        div { class: "bk-tempo",
            button { class: "bk-x", title: "Half the tempo", "data-busk-press": "half", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Half)), "½" }
            button { class: "bk-tap", "data-busk-press": "tap", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Tap(started.elapsed().as_secs_f64() * 1000.0))),
                span { class: "bk-bpm", "{ig.busk.bpm.round()}" }
                span { class: "bk-unit", "Tap · BPM" }
            }
            button { class: "bk-x", title: "Double the tempo", "data-busk-press": "double", onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Double)), "×2" }
        }
    }
}

/// The stage held (walk-in, blue or black out), over any of the four:
/// rare, so slim chips, lit when on.
#[component]
fn Holds(ig: Ignition, press: Callback<IgnitionPress>) -> Element {
    rsx! {
        div { class: "bk-outs",
            for (n , hold) in Hold::ALL.into_iter().enumerate() {
                button { key: "{hold.name()}", class: "bk-out h{n}", "aria-pressed": if ig.busk.hold == Some(hold) { "true" } else { "false" }, "data-busk-hold": "{hold.name()}",
                    onclick: move |_| press.call(IgnitionPress::Busk(BuskPress::Hold(hold))),
                    span { class: "bk-dot" }
                    "{hold.name()}"
                }
            }
        }
    }
}

/// A Session or Signal tab, its page to be designed: its name and what it
/// will hold.
#[component]
pub fn PartView(tab: Tab) -> Element {
    let what = match tab {
        Tab::Session => "The song's arrangement, its tracks and sections.",
        Tab::Mixer => "The session's mix.",
        Tab::SessionFx => "The session's effects.",
        Tab::Signal => "The rig the song plays through.",
        Tab::Switches => "The rig's switches, by song and section.",
        Tab::Macros => "The rig's macros.",
        _ => "",
    };
    rsx! {
        div { class: "ln-part", "data-home-part": "{tab.name()}",
            h2 { class: "ln-ctl-title", "{tab.name()}" }
            p { class: "ln-none", "{what}" }
        }
    }
}
