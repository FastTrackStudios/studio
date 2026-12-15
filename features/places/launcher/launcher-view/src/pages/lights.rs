//! Ignition's tabs (a setlist's, and Realtime's), laid out as a phone's
//! video page with its comments: the stage's feed across the top (16:9
//! today: [`FEED_ASPECT`]), the panel's whole width, the same on every
//! Ignition tab; and under it, down to the pill, a sheet of that tab's
//! controls. The feed is the app's to draw (the phone's stage in process,
//! the desktop's visualizer-3d pane), rendered into that rectangle alone. A
//! press on the feed shows the visualizer's settings over it, as a video's
//! controls come up; the sheet's head hides the feed (the sheet takes the
//! whole height) and shows it again.

use dioxus::prelude::*;
use launcher_model::busk::{BuskPress, Hold};
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_model::ignition::{Ask, Cue, Ignition, IgnitionPress, MASTER_STEPS, Mode, Shows};
use launcher_model::live_fx::LightAsk;
use launcher_model::navigation::Tab;

use crate::icons::{I, Icon};

/// The feed's shape: 16:9.
pub const FEED_ASPECT: (u32, u32) = (16, 9);

/// A laptop's layout of an Ignition tab ([`LightsView`]'s `arrangement`):
/// the controls a column on the left, the stage 16:9 over the arrangement
/// on the right.
const WIDE_STYLE: &str = "
.ln-lights-wide { position:absolute; inset:0; display:flex; flex-direction:row; gap:10px; padding:10px; box-sizing:border-box; background:#0b0b0c; --sa-ground:#121213; --sa-button:#1c1c1e; --sa-line:#2c2c2f; --sa-ink:#ece6da; --sa-dim:#9b958a; --sa-accent:#ffb02e; --sa-on-accent:#161208; }
.ln-lw-controls { position:relative; flex:1 1 0px; min-width:380px; min-height:0; overflow:hidden; border-radius:8px; }
.ln-lw-controls > .cn, .ln-lw-controls > .bk-surface { position:absolute; inset:0; }
.ln-lw-controls.busk { flex:0 0 460px; min-width:404px; overflow:visible; }
.ln-lw-right { flex:1.45 1 0px; min-width:0; min-height:0; display:flex; flex-direction:column; gap:10px; }
.ln-lw-feed { position:relative; width:100%; aspect-ratio:16 / 9; flex:none; border-radius:8px; overflow:hidden; background:#000; }
.ln-lw-arrangement { position:relative; flex:1 1 0px; min-height:140px; }
/* A short window (a phone held sideways, 844x390): the same sides, the
   Console scrolling in its column at its own height, the arrangement down
   to its tool bar (the transport, the nudge) under the 16:9 stage. */
@media (max-height: 559px) {
  .ln-lights-wide { gap:6px; padding:6px; }
  .ln-lw-controls.busk { flex:0 0 420px; min-width:360px; overflow-x:hidden; overflow-y:auto; }
  .ln-lights-wide .ln-lw-controls.busk > .lw-busk { position:relative; inset:auto; height:720px; }
  .ln-lw-right { gap:6px; }
  .ln-lw-arrangement { min-height:44px; }
}
";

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
        Tab::LightMacros => &["Groups", "Colour", "FX", "Dimmer", "Position", "Beam"],
        Tab::LightColours => &["Colour Presets"],
        Tab::LightFx => &["Chases", "Strobe", "Movement", "Speed"],
        Tab::Rig => &["Groups", "Fixtures"],
        Tab::Cues => &["Cue list"],
        Tab::Overview
        | Tab::Notes
        | Tab::Teams
        | Tab::Chart
        | Tab::Lyrics
        | Tab::Session
        | Tab::Mixer
        | Tab::SessionFx
        | Tab::Editor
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
    /// Told what Ignition's live pages ask: the busk's drives, a look
    /// recorded, effects run, tags, a page opened.
    #[props(default)]
    on_light: Option<EventHandler<LightAsk>>,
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
    /// The venue the stage is (the Console's venue button).
    #[props(default)]
    venue: Option<String>,
    /// A laptop's layout (a window past a phone's width): the controls
    /// down the left, the stage (16:9) at the top right and this, the
    /// song's arrangement, under it. None: the phone's page.
    #[props(default)]
    arrangement: Option<Element>,
) -> Element {
    let mut settings = use_signal(|| false);
    // Ignition's first tab: its way of running the lights, kept here so the
    // Console (busking) can have the whole page, the stage included.
    let ig = use_ignition(shows.clone(), start);
    let own = use_signal(|| true);
    let light = use_callback(move |ask: LightAsk| {
        if let Some(on_light) = on_light {
            on_light.call(ask);
        }
    });
    let lit = on_light.is_some();
    let mut shown = visualizer.unwrap_or(own);
    let toggle = move |()| {
        let now = !shown();
        shown.set(now);
        settings.set(false);
        if let Some(on_feed) = on_feed {
            on_feed.call(now);
        }
    };
    let press = use_callback(move |press: IgnitionPress| {
        let mut ig = ig;
        let ask = ig.write().press(press);
        if let (Some(ask), Some(on_ask)) = (ask, on_ask) {
            on_ask.call(ask);
        }
    });
    // Queued and Blind outline the screen (the Console draws its own).
    let view = crate::pages::live::use_busk().read().view;
    let busking = tab == Tab::Ignition && matches!(ig.read().mode(), Mode::Manual | Mode::Auto);
    if let Some(arrangement) = arrangement {
        // The stage always shows on the right: nothing to hide it with.
        // Ignition's tab: the busking controls alone, whatever the mode (the
        // top bar and the arrangement say where the song is).
        let busk_side = tab == Tab::Ignition && lit;
        let controls = if busk_side {
            rsx! { crate::pages::busk_side::BuskSide { desk: desk.clone().unwrap_or_default(), on_light: light, venue, shows, on_press: press } }
        } else {
            rsx! { LightControls { tab, status, feed_shown: false, on_toggle_feed: move |()| {}, shows, at, on_ask, on_light, start, desk, on_desk, patch, on_address, tested, on_test, ig: Some(ig) } }
        };
        return rsx! {
            style { {WIDE_STYLE} }
            div { class: "ln-lights-wide", "data-home-lights": "{tab.name()}", "data-lights-layout": "laptop",
                if view != launcher_model::busk::View::Live && !busk_side {
                    div { class: "lv-edge v{view.name().to_lowercase()}", "data-lights-edge": "{view.name()}" }
                }
                div { class: if busk_side { "ln-lw-controls busk" } else { "ln-lw-controls" }, "data-lights-controls-side": "", {controls} }
                div { class: "ln-lw-right",
                    div { class: "ln-lw-feed", "data-lights-feed": "",
                        // No badge over the stage here: every tab's controls
                        // beside it have Live · Queued · Blind (not twice).
                        {feed}
                    }
                    div { class: "ln-lw-arrangement", "data-lights-arrangement": "", {arrangement} }
                }
            }
        };
    }
    if busking && lit {
        return rsx! {
            div { class: "ln-lights", "data-home-lights": "{tab.name()}", "data-lights-feed-shown": "{shown}",
                crate::pages::console::Console { desk: desk.clone().unwrap_or_default(), on_light: light, feed, feed_shown: shown(), on_toggle_feed: toggle, venue, shows, on_show: Some(press) }
            }
        };
    }
    rsx! {
        div { class: "ln-lights", "data-home-lights": "{tab.name()}", "data-lights-feed-shown": "{shown}",
            if view != launcher_model::busk::View::Live {
                div { class: "lv-edge v{view.name().to_lowercase()}", "data-lights-edge": "{view.name()}" }
            }
            if shown() {
                div { class: "ln-lights-feed", "data-lights-feed": "", onclick: move |_| settings.set(settings_after_press(settings())),
                    {feed}
                    if lit {
                        div { class: "lv-badge-at", crate::pages::live::ViewBadge { on_light: light } }
                    }
                    if settings() {
                        VisualizerSettings {}
                    }
                }
            }
            LightControls { tab, status, feed_shown: shown(), on_toggle_feed: toggle, shows, at, on_ask, on_light, start, desk, on_desk, patch, on_address, tested, on_test, ig: Some(ig) }
        }
    }
}

/// Where a laptop's arrangement goes when the host has none to draw (the
/// web): the transport (the song and section before and after, play) over
/// the song's progress bar, pressing what the foot's transport presses.
#[component]
pub fn ArrangementBar(playing: bool, #[props(default)] progress: Option<Element>, on_press: EventHandler<launcher_model::Press>) -> Element {
    use launcher_model::Press;
    let button = |name: &'static str, title: &'static str, icon: I, press: Press| {
        rsx! {
            button { class: "ln-arrbar-b", "data-home-press": name, title, onclick: move |_| on_press.call(press.clone()),
                Icon { name: icon, size: 20 }
            }
        }
    };
    rsx! {
        div { class: "ln-arrbar", "data-lights-arrangement-bar": "",
            div { class: "ln-arrbar-tr",
                {button("previous", "The song before", I::SkipBack, Press::Step(-1))}
                {button("section-back", "The section before", I::SectionBack, Press::Section(-1))}
                button { class: "ln-arrbar-b play", "data-home-press": "play-song", title: if playing { "Pause" } else { "Play" }, onclick: move |_| on_press.call(Press::PlaySong),
                    Icon { name: if playing { I::Pause } else { I::Play }, size: 22 }
                }
                {button("section-forward", "The section after", I::SectionForward, Press::Section(1))}
                {button("next", "The song after", I::Skip, Press::Step(1))}
            }
            if let Some(progress) = progress {
                div { class: "ln-arrbar-progress", {progress} }
            }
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
    #[props(default)] on_light: Option<EventHandler<LightAsk>>,
    #[props(default)] start: Option<Mode>,
    #[props(default)] desk: Option<PhoneDesk>,
    #[props(default)] on_desk: Option<EventHandler<DeskPress>>,
    #[props(default)] patch: Option<launcher_model::address::PhonePatch>,
    #[props(default)] on_address: Option<EventHandler<launcher_model::address::AddressPress>>,
    #[props(default)] tested: Option<fixture_test::TestedFixture>,
    #[props(default)] on_test: Option<EventHandler<playback::PlaybackAction>>,
    #[props(default)] ig: Option<Signal<Ignition>>,
) -> Element {
    // The Cues tab (a dedicated show's): the show's cue list, stepped.
    let busking = tab == Tab::Ignition || tab == Tab::Cues;
    let start = if tab == Tab::Cues && shows.loaded.is_some() { Some(Mode::Cues) } else { start };
    let desk_press = use_callback(move |press: DeskPress| {
        if let Some(on_desk) = on_desk {
            on_desk.call(press);
        }
    });
    let light = use_callback(move |ask: LightAsk| {
        if let Some(on_light) = on_light {
            on_light.call(ask);
        }
    });
    // The Rig tab has a page when there's a rig, desk or no desk.
    let desk = if tab == Tab::Rig && desk.is_none() && patch.is_some() { Some(PhoneDesk::default()) } else { desk };
    if let (Some(desk), Tab::Looks | Tab::LightFx | Tab::Rig | Tab::LightMacros | Tab::LightColours) = (desk.clone(), tab) {
        let outputs: Vec<(String, bool)> = OUTPUTS.iter().map(|(name, works)| ((*name).to_owned(), *works)).collect();
        return rsx! {
            section { class: "bk-surface", "data-lights-controls": "{tab.name()}",
                button { class: "bk-handle", title: toggle_title_of(feed_shown), "data-lights-press": "feed", onclick: move |_| on_toggle_feed.call(()),
                    span {}
                }
                crate::pages::live::StatusBar { on_light: light, badge: !feed_shown }
                div { class: "bk", "data-desk-tab": "{tab.name()}",
                    match tab {
                        Tab::Looks => rsx! { crate::pages::looks::PhoneLooks { desk, on_light: light } },
                        Tab::LightFx => rsx! { crate::pages::desk::PhoneFx { desk, press: desk_press, on_light: light } },
                        Tab::LightMacros => rsx! { crate::pages::macros::PhoneMacros { desk, press: desk_press, on_light: light } },
                        Tab::LightColours => rsx! { crate::pages::colours::PhoneColours { desk, on_light: light } },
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
                crate::pages::live::StatusBar { on_light: light, badge: !feed_shown }
                IgnitionControls { shows, at, on_ask, on_light: light, start, desk: desk.clone().unwrap_or_default(), ig: if tab == Tab::Ignition { ig } else { None }, busk_on_console: tab == Tab::Cues }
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
                            // What works only: an output not built yet is no row.
                            for (output, _) in OUTPUTS.into_iter().filter(|(_, works)| *works) {
                                div { key: "{output}", class: "ln-ctl-row on", "data-lights-output": "{output}",
                                    span { "{output}" }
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
    on_light: Callback<LightAsk>,
    #[props(default)] start: Option<Mode>,
    /// The show's desk, the busk plays it.
    #[props(default)]
    desk: PhoneDesk,
    /// The page's way of running the lights, when the page above keeps it.
    #[props(default)]
    ig: Option<Signal<Ignition>>,
    /// Busking is the Console's, on Ignition's tab (the Cues tab's: no show,
    /// or one taken over): this page says so and opens it, not a second busk.
    #[props(default)]
    busk_on_console: bool,
) -> Element {
    let own = use_ignition(shows.clone(), start);
    let mut ig = ig.unwrap_or(own);
    let mut picking = use_signal(|| false);
    let press = use_callback(move |press: IgnitionPress| {
        let ask = ig.write().press(press);
        if let (Some(ask), Some(on_ask)) = (ask, on_ask) {
            on_ask.call(ask);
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
                // Busking: the main page, everything a full show needs.
                Mode::Auto | Mode::Manual => rsx! {},
            }
            match mode {
                Mode::Manual | Mode::Auto if busk_on_console => rsx! { BuskOnConsole { on_light } },
                Mode::Manual | Mode::Auto => rsx! { crate::pages::live::MainBusk { desk, on_light } },
                Mode::Cues => rsx! {
                    Holds { on_light }
                    CuesPage { ig: now.clone(), press }
                },
                Mode::Synced => rsx! {
                    Holds { on_light }
                    SyncedPage { ig: now.clone(), at, press }
                },
            }
        }
    }
}

/// Where a cue list would be with none to step (no show, or one taken
/// over): busking is the Console's, on Ignition's tab, a press away.
#[component]
fn BuskOnConsole(on_light: Callback<LightAsk>) -> Element {
    rsx! {
        div { class: "ln-noset compact", "data-lights-busk-on-console": "",
            div { class: "ln-noset-words",
                b { "No cue list" }
                span { "Load a show above to step its cues, or busk on the Console." }
            }
            button {
                class: "ln-noset-load",
                "data-lights-press": "open-console",
                onclick: move |_| on_light.call(LightAsk::Open(Tab::Ignition)),
                Icon { name: I::Bulb, size: 18 }
                span { "Busk on the Console" }
            }
        }
    }
}

/// Ignition's way of running the lights as it starts for `shows` (and
/// `start`, a mode asked), started again for another song's shows.
fn use_ignition(shows: Shows, start: Option<Mode>) -> Signal<Ignition> {
    let begun = move |shows: &Shows| {
        let mut ig = Ignition::new(shows.clone());
        if let Some(mode) = start {
            ig.put(mode);
        }
        ig
    };
    let mut ig = use_signal(|| begun(&shows));
    let mut was = use_signal(|| (shows.clone(), start));
    if *was.peek() != (shows.clone(), start) {
        was.set((shows.clone(), start));
        ig.set(begun(&shows));
    }
    ig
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

/// The stage held (walk-in, blue or black out) over a show: rare, so slim
/// chips, lit when on.
#[component]
fn Holds(on_light: Callback<LightAsk>) -> Element {
    let busk = crate::pages::live::use_busk();
    let send = crate::pages::live::use_send(on_light);
    let held = busk.read().hold;
    rsx! {
        div { class: "bk-outs",
            for (n , hold) in Hold::ALL.into_iter().enumerate() {
                button { key: "{hold.name()}", class: "bk-out h{n}", "aria-pressed": if held == Some(hold) { "true" } else { "false" }, "data-busk-hold": "{hold.name()}",
                    onclick: move |_| send.call(BuskPress::Hold(hold)),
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
