//! Old Studio's tablet Perform screen (`guitar-ui/src/tablet/mod.rs`,
//! `TabletRemote`), on this rig: the frame — top bar, the sidebar (the
//! profile) beside the main area, the foot bar — with Perform's main area:
//! the chain where the routing grid was, and docked at its foot the
//! switches, or the FX row while a block is picked.
//!
//! Cut from the old layout: Build, Edit and Setup (their foot tabs too),
//! the macro bar and its toggle, the browser and its toggle, the sidebar's
//! Preset and Setlist modes and its browser, TONE3000 and captures, the
//! gig's performer screen, the switches' Full / Compact / Hidden menu and
//! its stored mode, the FX row's preset bar.

mod browser;
#[allow(dead_code)]
pub mod colors;
mod fx_row;
mod macros;
mod marks;
#[allow(dead_code)]
pub mod menu;
mod preset_bar;
mod routing;
#[allow(dead_code)]
mod routing_canvas;
#[allow(dead_code)]
mod shell;
pub mod sidebar;
pub mod status;
pub mod song_stacks;
#[allow(dead_code)]
mod switches;
#[allow(dead_code)]
pub mod tokens;
mod topbar;
mod tuner;

use std::{rc::Rc, time::Duration};

use dioxus::prelude::*;

pub use self::shell::{WindowButtons, WindowDrag, drag_window, window_buttons};
use self::shell::{Dock, FootBar, FootButton, Frame, Group, Main, Middle, Rule, Sidebar, ink};
use self::tokens::*;
use crate::adapter::{Live, Rig};

/// Where the routing grid looks for its block faces' manifest
/// (`rig-faces/faces.json`): `SIGNAL_FRAME_DIR`, else nowhere (no faces:
/// every block wears its glyph).
#[cfg(not(target_arch = "wasm32"))]
fn faces_dir() -> std::path::PathBuf {
    std::env::var_os("SIGNAL_FRAME_DIR").map_or_else(std::path::PathBuf::new, Into::into)
}

/// The rig, as a prop (never changes, so always equal).
#[derive(Clone)]
pub struct LiveRef(pub Rc<Live>);

impl PartialEq for LiveRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the app around the screen lends it, for a screen that is the whole
/// window (Signal, the app): the way out and its own status. Without it
/// the screen is the rig's alone, as a panel of Session has it.
#[derive(Clone, PartialEq)]
pub struct Around {
    /// The way out, a button at the foot bar's left: its name and its press.
    pub way_out: Option<(&'static str, EventHandler<()>)>,
    /// The window is narrow (a tablet held upright): the top bar keeps to
    /// what a player reads at a glance.
    pub narrow: bool,
    /// The sidebar's Setlist tab, the app's: the set and where Session is in
    /// it. Without it the sidebar is the profile alone.
    pub setlist: Option<Element>,
    /// The app's status, in the top bar beside the mode tabs: where it runs,
    /// the link, the song Session plays.
    pub status: Element,
    /// The song strip under the top bar, across the screen (old Signal's
    /// gig "progress" slot): the app's.
    pub strip: Option<Element>,
    /// The engine's status, the app's: its mode, link and what it follows,
    /// for the top bar's icons at its right.
    pub engine: Option<status::EngineStatus>,
}

/// Signal Live's whole screen, filling what it's put in: the top bar, the
/// sidebar (the profile) beside the main area (the macro bar, the block
/// view or the browser, the tuner over them), the switches or the FX row
/// docked at its foot, the foot bar.
#[component]
pub fn SignalLive(live: LiveRef, #[props(default)] around: Option<Around>) -> Element {
    rsx! {
        div { "data-signal-live": "screen", style: "position:relative; flex:1; width:100%; height:100%; display:flex;",
            Root { live, around }
        }
    }
}

/// The rig's switches alone, for a phone held upright
/// ([`switches::PhoneSwitches`]), filling what they're put in.
#[component]
pub fn SignalSwitches(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live, switches::PhoneSwitches {} }
    }
}

/// The macros for a phone held upright ([`macros::PhoneMacros`]), the
/// switches cut down under them (both rows, in reach while turning).
#[component]
pub fn SignalMacros(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live,
            div { style: "flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; gap: 10px;",
                macros::PhoneMacros {}
                switches::MiniSwitches {}
            }
        }
    }
}

/// The sidebar for a phone held upright: the profile loaded, every stack
/// and the patch it plays, a tap to play one ([`sidebar::ProfileView`],
/// Perform's sidebar), filling what it's put in.
#[component]
pub fn SignalProfile(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live,
            div { "data-signal-live": "profile", style: "flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; border-radius: 12px; overflow: hidden;",
                sidebar::ProfileView {}
            }
        }
    }
}

/// The browser for a phone: patches, profiles and captures, searched
/// across ([`browser::Browser`], Perform's), filling what it's put in.
#[component]
pub fn SignalBrowser(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live,
            div { "data-signal-live": "browser", style: "flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; border-radius: 12px; overflow: hidden;",
                browser::Browser { on_close: None }
            }
        }
    }
}

/// A phone page's rig: the rig as Signal Live's screen has it (its context,
/// ticking) and the macros' drags forwarded from here.
#[component]
fn PhoneRig(live: LiveRef, children: Element) -> Element {
    let rig = use_context_provider(|| Rig::new(live.0.clone()));
    use_future(move || {
        let rig = rig.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(100)).await;
                rig.tick();
            }
        }
    });
    let bus = signal_widgets::drag_bus::DragBus::provide();
    rsx! {
        div { style: "flex: 1; min-width: 0; min-height: 0; display: flex;",
            onpointermove: move |e| bus.root_move(&e),
            onpointerup: move |_| bus.root_up(),
            onpointercancel: move |_| bus.root_up(),
            {children}
        }
    }
}

#[component]
fn Root(live: LiveRef, around: Option<Around>) -> Element {
    let rig = use_context_provider(|| Rig::new(live.0.clone()));
    let ticking = rig.clone();
    use_future(move || {
        let rig = ticking.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(100)).await;
                rig.tick();
            }
        }
    });
    // The drags the macro bar starts, forwarded from the root.
    let bus = signal_widgets::drag_bus::DragBus::provide();
    // The menus' popup layer (the preset bar's ⋯, the setlist's menus).
    signal_widgets::PopupHost::provide();
    // The window's size, which menus keep inside (old Signal's host gave
    // it): the screen's own, measured when it's laid out and on a resize.
    let mut size = use_signal(|| (0.0_f64, 0.0_f64));
    use_context_provider(|| shell::WindowSize(size));
    rsx! {
        div { style: "position: relative; flex: 1; width: 100%; height: 100%; display: flex;",
            onmounted: move |e| {
                let el = e.data();
                spawn(async move {
                    if let Ok(rect) = el.get_client_rect().await {
                        size.set((rect.max_x(), rect.max_y()));
                    }
                });
            },
            onresize: move |e| {
                if let Ok(rect) = e.get_border_box_size() {
                    size.set((rect.width, rect.height));
                }
            },
            onpointermove: move |e| bus.root_move(&e),
            onpointerup: move |_| bus.root_up(),
            onpointercancel: move |_| bus.root_up(),
            TabletRemote { around }
        }
    }
}

#[component]
fn TabletRemote(around: Option<Around>) -> Element {
    let rig = use_context::<Rig>();
    let mut sidebar = use_signal(|| true);
    let mut docked = use_signal(|| true);
    // The FX row: the picked block's controls, in the switches' place — a
    // block picked brings it up, nothing picked puts the switches back.
    let mut fx_on = use_signal(|| false);
    let selected = rig.selected;
    let mut was_picked = use_signal(|| false);
    use_effect(move || {
        let picked = selected().is_some();
        if picked == *was_picked.peek() {
            return;
        }
        was_picked.set(picked);
        fx_on.set(picked);
        docked.set(!picked);
    });
    // The middle holds one at a time: the routing grid or the browser.
    let mut browser = use_signal(|| false);
    // The macro bar along the top of the main area.
    let mut macros = use_signal(|| true);
    let toast = rig.toast.read().clone();
    let letting_go = rig.clone();
    let (status, way_out, narrow, setlist, strip, engine) = match around {
        Some(Around { way_out, narrow, setlist, status, strip, engine }) => (status, way_out, narrow, setlist, strip, engine),
        None => (rsx! {}, None, false, None, None, None),
    };
    // The sidebar's tab: the profile (the switches' own), or the set.
    // On the set when there is one: a show is played from it.
    let has_setlist = setlist.is_some();
    let mut side_mode = use_signal(|| if has_setlist { 2_u32 } else { 1 });
    let setlist_shown = has_setlist && side_mode() == 2;
    rsx! {
        Frame {
            topbar::TopBar {
                sidebar: sidebar(),
                on_sidebar: move |()| sidebar.toggle(),
                status,
                narrow,
                engine,
                mode: if setlist_shown { 2 } else { 1 },
                on_mode: move |mode: u32| {
                    if mode == 1 || (mode == 2 && has_setlist) {
                        side_mode.set(mode);
                    }
                },
            }
            if let Some(strip) = strip {
                {strip}
            }
            Middle {
                if sidebar() {
                    Sidebar {
                        div { style: "flex: 1; min-height: 0; display: flex; flex-direction: column;",
                            if let (true, Some(setlist)) = (setlist_shown, setlist.clone()) {
                                {setlist}
                            } else {
                                sidebar::ProfileView {}
                            }
                        }
                    }
                }
                Main {
                    // The macros along the top: what you turn while playing.
                    if macros() {
                        div { style: "flex-shrink: 0; position: relative; z-index: 4; border-bottom: 1px solid #000;",
                            macros::TouchMacroBar {}
                        }
                    }
                    div { style: "position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column;",
                        if browser() {
                            div { style: "flex: 1; min-height: 0;", browser::Browser { on_close: move |()| browser.set(false) } }
                        } else {
                            div { style: "flex: 1; min-height: 0;", routing::Routing {} }
                        }
                        if rig.tuner.read().shown {
                            tuner::TunerOverlay {}
                        }
                    }
                    if fx_on() {
                        Dock { fx_row::FxRow {} }
                    } else if docked() {
                        // Condensed, as old Signal's iPad had them under the
                        // chart (its `TouchSwitches` Compact: both rows, 38
                        // + 58), the owner's reference (2026-12-12).
                        Dock { switches::TouchSwitches { compact: true } }
                    }
                }
            }
            TabletFoot {
                way_out,
                browser: browser(),
                on_routing: move |()| browser.set(false),
                on_browser: move |()| browser.toggle(),
                macros: macros(),
                on_macros: move |()| macros.toggle(),
                switches: docked(),
                on_switches: move |()| {
                    docked.toggle();
                    if docked() {
                        fx_on.set(false);
                        letting_go.select(None);
                    }
                },
                fx: fx_on(),
                on_fx: move |()| {
                    fx_on.toggle();
                    if fx_on() {
                        docked.set(false);
                    }
                },
            }
            signal_widgets::PopupLayer {}
            if let Some((text, _)) = toast {
                div { style: "position: absolute; left: 0; right: 0; top: 64px; z-index: 70; display: flex; justify-content: center; pointer-events: none;",
                    div { style: "padding: 14px 24px; border-radius: {R_MD}; background: {SHEET_2}; border: 1px solid {RULE_STRONG}; color: {INK}; font-size: 17px; font-weight: 700; box-shadow: 0 8px 24px rgba(0,0,0,0.5);", "{text}" }
                }
            }
        }
    }
}

// ── Foot bar ───────────────────────────────────────────────────────────────

/// The old foot bar, Perform's part of it: the Perform tab; what the
/// middle holds, the routing or the browser; and the dock's two toggles
/// (the switches or the FX row, one at a time).
#[component]
fn TabletFoot(way_out: Option<(&'static str, EventHandler<()>)>, browser: bool, on_routing: EventHandler<()>, on_browser: EventHandler<()>, macros: bool, on_macros: EventHandler<()>, switches: bool, on_switches: EventHandler<()>, fx: bool, on_fx: EventHandler<()>) -> Element {
    let perform = true;
    rsx! {
        FootBar {
            // The app's way out (Signal's Overview), a view's tab to the left
            // of Perform: a press leaves the stage.
            if let Some((label, on_out)) = way_out {
                FootButton { label, on: false, pin: false, mark: "way-out", onclick: move |_| on_out.call(()),
                    path { d: "M11 3.5 5.5 9l5.5 5.5", fill: "none", stroke: ink(false), stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                }
                Rule {}
            }
            FootButton { label: "Perform", on: perform, pin: false, onclick: move |_| {},
                path { d: "M5 3.5v11l9-5.5Z", fill: ink(perform) }
            }
            Rule {}
            Group {
                FootButton { label: "Routing", on: !browser, pin: true, grouped: true, onclick: move |_| on_routing.call(()),
                    circle { cx: "3.5", cy: "9", r: "1.8", fill: "none", stroke: ink(!browser), stroke_width: "1.4" }
                    circle { cx: "14.5", cy: "4.5", r: "1.8", fill: "none", stroke: ink(!browser), stroke_width: "1.4" }
                    circle { cx: "14.5", cy: "13.5", r: "1.8", fill: "none", stroke: ink(!browser), stroke_width: "1.4" }
                    path { d: "M5.3 9H8m0 0c2 0 2-4.5 4.7-4.5M8 9c2 0 2 4.5 4.7 4.5", fill: "none", stroke: ink(!browser), stroke_width: "1.4", stroke_linecap: "round" }
                }
                FootButton { label: "Browser", on: browser, pin: true, grouped: true, onclick: move |_| on_browser.call(()),
                    path { d: "M3 3.5h3v11H3ZM7.5 3.5h3v11h-3ZM12 4l2.8-.8 2 10.6-2.8.8Z", fill: "none", stroke: ink(browser), stroke_width: "1.4", stroke_linejoin: "round" }
                }
            }
            FootButton { label: "Macros", on: macros, pin: true, onclick: move |_| on_macros.call(()),
                circle { cx: "4.5", cy: "9", r: "2.6", fill: "none", stroke: ink(macros), stroke_width: "1.4" }
                circle { cx: "13.5", cy: "9", r: "2.6", fill: "none", stroke: ink(macros), stroke_width: "1.4" }
                path { d: "M4.5 9 6 7.4M13.5 9l1.5-1.6", stroke: ink(macros), stroke_width: "1.4", stroke_linecap: "round" }
                path { d: "M8 4.5h2M8 13.5h2", stroke: ink(macros), stroke_width: "1.4", stroke_linecap: "round" }
            }
            // The FX row's block and its preset, while the row is up.
            if fx {
                preset_bar::FxPresetBar {}
            } else {
                span { style: "flex: 1;" }
            }
            Group {
                FootButton { label: "Switches", on: switches, pin: true, grouped: true,
                    onclick: move |_| on_switches.call(()),
                    rect { x: "2", y: "5", width: "4", height: "8", rx: "1", fill: "none", stroke: ink(switches), stroke_width: "1.4" }
                    rect { x: "7", y: "5", width: "4", height: "8", rx: "1", fill: "none", stroke: ink(switches), stroke_width: "1.4" }
                    rect { x: "12", y: "5", width: "4", height: "8", rx: "1", fill: "none", stroke: ink(switches), stroke_width: "1.4" }
                }
                FootButton { label: "FX", on: fx, pin: true, grouped: true, onclick: move |_| on_fx.call(()),
                    circle { cx: "5", cy: "6", r: "2.2", fill: "none", stroke: ink(fx), stroke_width: "1.4" }
                    circle { cx: "13", cy: "12", r: "2.2", fill: "none", stroke: ink(fx), stroke_width: "1.4" }
                    path { d: "M2 6h0.8M7.2 6H16M2 12h8.8M15.2 12H16", stroke: ink(fx), stroke_width: "1.4", stroke_linecap: "round" }
                }
            }
        }
    }
}
