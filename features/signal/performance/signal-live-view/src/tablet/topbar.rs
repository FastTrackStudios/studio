//! The top bar — old Studio's tablet `topbar.rs` `TopBar`, on this rig.
//! Kept: the sidebar toggle with the mode tabs over it, the MIDI and Audio
//! lights, the meters, the rules between. The Audio light is the engine's
//! health (red while an xrun is under 5 s old, as the old one went amber).
//! The engine's details (the interface, its block, the round trip, the
//! xruns) and the Program button are put away behind the View menu (⋯, at
//! the right end, [`ViewMenu`]), as is the progress bar ([`StripToggle`]
//! too); an xrun is said whatever the menu says. `narrow` (a tablet held
//! upright) keeps the details, when shown, to what is wrong.
//! The old "Start audio" badge is here as "Load rig", while the app has no rig
//! playing ([`RigHere`]).
//! Undo and Redo are before Save, where there's room for them.
//! Cut: the practice player, Panic, Mute, the CPU chip (this engine reports
//! no DSP load to the screen).

use dioxus::prelude::*;

use super::menu;
use super::prefs::ViewPrefs;
use super::shell::{Meters, Rule, TopBar as SignalTopBar};
use super::sidebar::{RigHere, RigState};
use super::tokens::*;
use crate::adapter::Rig;

#[component]
pub fn TopBar(
    sidebar: bool,
    on_sidebar: EventHandler<()>,
    status: Element,
    #[props(default)] narrow: bool,
    #[props(default)] engine: Option<super::status::EngineStatus>,
    mode: u32,
    on_mode: EventHandler<u32>,
    /// The app lends a set to list.
    #[props(default)]
    has_setlist: bool,
    /// The player's layout choices, and where a change goes.
    #[props(default)]
    prefs: ViewPrefs,
    #[props(default)] on_prefs: Option<EventHandler<ViewPrefs>>,
    /// The app lends a progress bar (its toggle shows).
    #[props(default)]
    has_strip: bool,
) -> Element {
    let rig = use_context::<Rig>();
    let health = rig.health.read().clone();
    let device = cut(&rig.live.device, if narrow { 12 } else { 28 });
    let (block, rate) = (rig.live.block, rig.live.rate);
    // An unplugged profile has no block size to say.
    let rate_words = if block > 0 {
        format!("{block} @ {} kHz", rate / 1000)
    } else {
        format!("{} kHz", rate / 1000)
    };
    let failed = engine.as_ref().and_then(|engine| engine.failed.as_deref());
    let warnings = super::status::engine_warnings(failed, &super::use_missing(&rig).read(), &health);
    let keys = super::status::keys_line(rig.profile.read().plays_keys(), health.keyboards.as_ref());
    let xruns = health.xruns.unwrap_or(0);
    let round_trip = format!("{:.1} ms", health.round_trip_ms);
    let label = format!(
        "font-size: 13px; font-weight: 650; color: {INK_3}; white-space: nowrap; padding: 0 8px; font-variant-numeric: tabular-nums;"
    );
    // The engine's details, when chosen, and always while an xrun is fresh.
    let details = prefs.details_shown || !health.ok();
    rsx! {
        SignalTopBar {
            sidebar,
            on_sidebar: move |()| on_sidebar.call(()),
            side: rsx! { ModeTabs { mode, has_setlist, on_mode } },
            span { style: "flex: 1;", onmousedown: move |_| super::shell::drag_window() }
            // The app's own switches (Signal: auto patches), at the right.
            {status}
            if let (true, Some(on_prefs)) = (has_strip, on_prefs) {
                StripToggle { shown: prefs.strip_shown, on_toggle: move |shown: bool| on_prefs.call(ViewPrefs { strip_shown: shown, ..prefs }) }
            }
            LoadBadge { narrow }
            if details {
                // Upright, an interface that isn't running has no room to say so.
                if !narrow || block > 0 {
                    span { style: "align-self: center; font-size: 14px; font-weight: 700; color: {INK}; white-space: nowrap; padding: 0 8px;", "{device}" }
                }
                span { style: "align-self: center; {label}", "{rate_words}" }
                // Upright, the round trip and a clean xrun count wait for a wider bar.
                if !narrow {
                    span { style: "align-self: center; {label}", "{round_trip}" }
                }
                if !narrow || xruns > 0 {
                    span { style: "align-self: center; {label} color: {pick(health.ok(), INK_3, VOID)};", "{xruns} xruns" }
                }
            }
            if !narrow {
                UndoRedo {}
            }
            if rig.can_save() {
                {
                    let saving = rig.clone();
                    rsx! {
                        button {
                            "data-save-to-library": "",
                            style: "align-self: center; margin: 0 {pick(narrow, 4, 8)}px; height: {HIT}px; padding: 0 {pick(narrow, 8, 12)}px; border: 1px solid {RULE_STRONG}; border-radius: {R}; background: transparent; color: {INK_2}; font-size: 13px; font-weight: 650; white-space: nowrap; cursor: pointer;",
                            onclick: move |_| saving.save_to_library(),
                            "Save"
                        }
                    }
                }
            }
            Rule {}
            // Old Signal's status icons (its iPad top bar's Panic glyph, MIDI
            // and Audio lights), each a press that says what's wrong; and,
            // the app's, Engine Status (what it follows).
            if prefs.program_shown && super::program_now().is_some() {
                super::status::ProgramToggle {}
            }
            if let Some(engine) = engine.clone() {
                super::status::EngineStatusIcon { status: engine }
            }
            // The warning only while something is wrong (the Audio light
            // says a clean engine); upright, the MIDI light gives its room.
            if !warnings.is_empty() {
                super::status::EngineWarning { warnings }
            }
            if let Some(keys) = keys.filter(|keys| keys.warn || !narrow) {
                span {
                    "data-signal-keys": pick(keys.warn, "warn", "ok"),
                    style: "align-self: center; {label} color: {pick(keys.warn, WARN, INK_3)};",
                    {cut(&keys.words, 28)}
                }
            }
            if !narrow {
                super::status::MidiLight {}
            }
            super::status::AudioLight {
                failed: engine.as_ref().and_then(|engine| engine.failed.clone()),
                interfaces: engine.and_then(|engine| engine.interfaces),
            }
            // Upright, the meters give their room to the View menu (the
            // Audio light still says the engine's health).
            if !narrow {
                Rule {}
                Meters {
                    input: 0.0,
                    output: health.level(),
                    phones_level: 0.0,
                    house: false,
                    phones: false,
                }
            }
            if let Some(on_prefs) = on_prefs {
                ViewMenu { prefs, has_strip, program: super::program_now().is_some(), on_prefs }
            }
        }
    }
}

/// The progress bar's switch in the top bar: a bar with its playhead, lit
/// while the bar shows.
#[component]
fn StripToggle(shown: bool, on_toggle: EventHandler<bool>) -> Element {
    let ink = pick(shown, INK, INK_3);
    rsx! {
        button {
            "data-strip-toggle": if shown { "shown" } else { "hidden" },
            "aria-pressed": "{shown}",
            "aria-label": if shown { "Hide the progress bar" } else { "Show the progress bar" },
            title: super::with_keys(if shown { "Hide the progress bar" } else { "Show the progress bar" }, super::keys::Command::ProgressBar),
            style: "align-self: stretch; min-width: {HIT}px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; border: none; background: transparent; cursor: pointer;",
            onclick: move |_| on_toggle.call(!shown),
            svg { key: "{shown}", width: "22", height: "18", view_box: "0 0 22 18",
                rect { x: "1.5", y: "5", width: "19", height: "8", rx: "2", fill: "none", stroke: ink, stroke_width: "1.5" }
                rect { x: "3.5", y: "7", width: "7", height: "4", rx: "1", fill: ink, opacity: pick(shown, "0.9", "0.5") }
                path { d: "M11 2.5v13", stroke: ink, stroke_width: "1.6", stroke_linecap: "round" }
            }
        }
    }
}

/// The View menu's ids.
const SHOW_STRIP: &str = "view.strip";
const COLLAPSE_SWITCHES: &str = "view.switches";
const SHOW_DETAILS: &str = "view.details";
const SHOW_PROGRAM: &str = "view.program";

/// The View menu's items for `prefs`, each checked when on. The progress
/// bar's only when the app lends one; Program's only when there's one.
fn view_items(prefs: ViewPrefs, has_strip: bool, program: bool) -> Vec<menu::Item> {
    let mut items = vec![menu::Item::head("View")];
    if has_strip {
        items.push(menu::Item::run(SHOW_STRIP, "Progress bar").checked(prefs.strip_shown));
    }
    items.push(menu::Item::run(COLLAPSE_SWITCHES, "Collapsed switches").checked(prefs.switches_collapsed));
    items.push(menu::Item::run(SHOW_DETAILS, "Engine details").checked(prefs.details_shown));
    if program {
        items.push(menu::Item::run(SHOW_PROGRAM, "Program button").checked(prefs.program_shown));
    }
    items
}

/// `prefs` with the item `id` turned over (unchanged for any other id).
fn view_picked(prefs: ViewPrefs, id: &str) -> ViewPrefs {
    let mut next = prefs;
    match id {
        SHOW_STRIP => next.strip_shown = !prefs.strip_shown,
        COLLAPSE_SWITCHES => next.switches_collapsed = !prefs.switches_collapsed,
        SHOW_DETAILS => next.details_shown = !prefs.details_shown,
        SHOW_PROGRAM => next.program_shown = !prefs.program_shown,
        _ => {}
    }
    next
}

/// The View menu at the top bar's right end: what the screen shows, each
/// a choice the player can turn back (nothing here is gone, only put away).
#[component]
fn ViewMenu(prefs: ViewPrefs, has_strip: bool, program: bool, on_prefs: EventHandler<ViewPrefs>) -> Element {
    let host = signal_widgets::PopupHost::try_use();
    rsx! {
        button {
            "data-view-menu": "",
            "aria-label": "View",
            title: "View",
            style: "align-self: stretch; min-width: {HIT}px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; border: none; background: transparent; color: {INK_2}; font-size: 20px; font-weight: 800; letter-spacing: 1px; cursor: pointer;",
            onclick: move |e: MouseEvent| {
                let at = e.client_coordinates();
                let x = (at.x - menu::MENU_W).max(8.0);
                menu::open_menu(host, x, at.y + 18.0, view_items(prefs, has_strip, program), EventHandler::new(move |picked: menu::Picked| on_prefs.call(view_picked(prefs, &picked.id))));
            },
            "⋯"
        }
    }
}

/// Undo and Redo of what's edited on the rig, dim with nothing to go back
/// to. A narrow bar leaves them to the keys.
#[component]
fn UndoRedo() -> Element {
    let rig = use_context::<Rig>();
    let (can_undo, can_redo) = rig.can_undo_redo();
    let redo = rig.clone();
    rsx! {
        HistoryButton { name: "Undo", hint: super::with_keys("Undo", super::keys::Command::Undo), on: can_undo, path: "M6 2.5 2.5 6 6 9.5M2.5 6h7a4 4 0 0 1 0 8H6", onpress: move |()| { rig.undo(); } }
        HistoryButton { name: "Redo", hint: super::with_keys("Redo", super::keys::Command::Redo), on: can_redo, path: "M10 2.5 13.5 6 10 9.5M13.5 6h-7a4 4 0 0 0 0 8H10", onpress: move |()| { redo.redo(); } }
    }
}

#[component]
fn HistoryButton(name: &'static str, hint: String, on: bool, path: &'static str, onpress: EventHandler<()>) -> Element {
    let ink = pick(on, INK_2, RULE_STRONG);
    rsx! {
        button {
            "data-signal-history": "{name}",
            "aria-label": "{name}",
            title: "{hint}",
            disabled: !on,
            style: "align-self: stretch; min-width: 40px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; border: none; background: {CLEAR}; cursor: pointer;",
            onclick: move |_| onpress.call(()),
            svg { key: "{ink}", width: "16", height: "16", view_box: "0 0 16 16",
                path { d: path, fill: "none", stroke: ink, stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(items: &[menu::Item]) -> Vec<(String, bool)> {
        items
            .iter()
            .filter_map(|item| match item {
                menu::Item::Run { id, checked, .. } => Some((id.clone(), *checked)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_view_menu_checks_what_shows_and_offers_only_what_is_here() {
        let prefs = ViewPrefs::default();
        let all = ids(&view_items(prefs, true, true));
        assert_eq!(
            all,
            [
                (SHOW_STRIP.into(), true),
                (COLLAPSE_SWITCHES.into(), true),
                (SHOW_DETAILS.into(), false),
                (SHOW_PROGRAM.into(), false)
            ]
        );
        let bare = ids(&view_items(prefs, false, false));
        assert_eq!(
            bare,
            [(COLLAPSE_SWITCHES.into(), true), (SHOW_DETAILS.into(), false)],
            "no strip lent, no Program: neither offered"
        );
    }

    #[test]
    fn a_pick_turns_its_choice_over_and_nothing_else() {
        let prefs = ViewPrefs::default();
        assert_eq!(
            view_picked(prefs, SHOW_STRIP),
            ViewPrefs {
                strip_shown: false,
                ..prefs
            }
        );
        assert_eq!(
            view_picked(prefs, SHOW_DETAILS),
            ViewPrefs {
                details_shown: true,
                ..prefs
            }
        );
        assert_eq!(
            view_picked(prefs, SHOW_PROGRAM),
            ViewPrefs {
                program_shown: true,
                ..prefs
            }
        );
        assert_eq!(
            view_picked(prefs, COLLAPSE_SWITCHES),
            ViewPrefs {
                switches_collapsed: false,
                ..prefs
            }
        );
        assert_eq!(view_picked(prefs, "other"), prefs);
    }
}

/// `s` cut to `max` characters with "…" (no `text-overflow` in Blitz).
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut c: String = s.chars().take(max.saturating_sub(1)).collect();
        c.push('…');
        c
    }
}

/// The sidebar's tabs, the rig frame's: the profile, and the set when the app
/// lends one. This build plays the profile only, so there is no Preset tab.
#[component]
fn ModeTabs(mode: u32, has_setlist: bool, on_mode: EventHandler<u32>) -> Element {
    rsx! {
        super::shell::ModeTabs {
            mode,
            tabs: if has_setlist { &[1, 2] } else { &[1] },
            aria: "Sidebar: the %",
            on_pick: move |picked: u32| on_mode.call(picked),
        }
    }
}

/// The old tablet's "Start audio" badge, for this app's Load: an outlined
/// pill in the amber while no rig plays (red after a Load that failed). The
/// app lends it ([`RigHere`]); a panel of Session has none.
#[component]
fn LoadBadge(narrow: bool) -> Element {
    let Some(here) = try_use_context::<RigHere>() else {
        return rsx! {};
    };
    let RigState::Controller { failed } = &here.state else {
        return rsx! {};
    };
    let failed = failed.is_some();
    let label = match (failed, narrow) {
        (true, _) => "Retry load",
        (false, true) => "Load",
        (false, false) => "Load rig",
    };
    let (ink, bg, edge) = if failed {
        (DANGER_INK, VOID, VOID)
    } else {
        (MODIFIED, CLEAR, MODIFIED)
    };
    let on_load = here.on_load;
    rsx! {
        div { style: "align-self: stretch; display: flex; align-items: center; padding: 0 10px; flex-shrink: 0;",
            button {
                "data-signal-load-badge": "",
                style: "height: {HIT}px; padding: 0 12px; display: flex; align-items: center; gap: 8px; border-radius: 999px; border: 1.5px solid {edge}; background: {bg}; color: {ink}; font-family: {FONT}; font-size: 13px; font-weight: 750; white-space: nowrap; cursor: pointer; box-sizing: border-box;",
                onclick: move |_| on_load.call(true),
                svg { key: "{ink}", width: "14", height: "14", view_box: "0 0 16 16",
                    path { d: "M1.5 8h2l1.5-4 2.5 8 2-6 1.5 4 1-2h2.5", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                }
                "{label}"
            }
        }
    }
}
