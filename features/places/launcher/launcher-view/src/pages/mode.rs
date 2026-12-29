//! The Session page's mode switch (`docs/devices-and-modes.md`, "Mode"):
//! Control · Synced · Follow · Full, how much engine this device runs, in
//! the page's top-right toolbar; the settings that ride inside a mode
//! (Follow's Remote Ableton, Full's Detached, the references) a tap on the
//! mode shown away. Each device keeps its own; the app does what a mode
//! means ([`DeviceMode`]): this only shows it and says what was picked.

use dioxus::prelude::*;
use launcher_model::device_mode::{DeviceMode, Mode};

const STYLE: &str = "
.ln-mode { position:absolute; top:10px; right:12px; z-index:5; display:flex; flex-direction:column; align-items:flex-end; gap:6px; font:12px system-ui, sans-serif; }
/* Where there is room beside the tabs: over nothing. */
@media (min-width:1200px) { .ln-mode { top:auto; bottom:23px; flex-direction:column-reverse; } }
.ln-mode-row { display:flex; gap:2px; padding:3px; border-radius:999px; background:var(--pill, #16181d); border:1px solid var(--rule, #2a2d34); }
.ln-mode-row button { text-align:center; border:0; border-radius:999px; padding:5px 11px; background:transparent; color:var(--ink-3, #9aa0aa); font:600 12px system-ui, sans-serif; cursor:pointer; }
.ln-mode-row button:hover { color:var(--ink, #dfe2e8); }
.ln-mode-row button[aria-pressed=true] { background:var(--mode-on, #2563eb); color:var(--mode-on-ink, #fff); }
.ln-mode-sheet { min-width:220px; padding:10px 12px; border-radius:12px; background:var(--surface, #1b1d22); border:1px solid var(--rule, #2a2d34); color:var(--ink, #dfe2e8); display:flex; flex-direction:column; gap:8px; }
.ln-mode-sheet .runs { color:var(--ink-3, #9aa0aa); }
.ln-mode-sheet label { display:flex; gap:8px; align-items:center; cursor:pointer; }
.ln-mode-sheet input { accent-color:var(--mode-on, #2563eb); }
";

/// The settings a mode carries, by the names the sheet gives them.
fn settings(mode: Mode) -> &'static [(&'static str, &'static str)] {
    match mode {
        Mode::Control | Mode::Synced => &[],
        Mode::Follow => &[
            ("remote", "Remote Ableton: control it from here too"),
            ("reference", "Hear each song's references"),
        ],
        Mode::Full => &[
            ("detached", "Detached: keep the Ableton link"),
            ("reference", "Hear each song's references"),
        ],
    }
}

/// `mode` with setting `key` turned `on`.
#[must_use]
pub fn with_setting(mode: DeviceMode, key: &str, on: bool) -> DeviceMode {
    match key {
        "remote" => DeviceMode {
            control_ableton: on,
            ..mode
        },
        "detached" => DeviceMode {
            keep_ableton_link: on,
            ..mode
        },
        "reference" => DeviceMode { reference: on, ..mode },
        _ => mode,
    }
}

fn setting_of(mode: DeviceMode, key: &str) -> bool {
    match key {
        "remote" => mode.control_ableton,
        "detached" => mode.keep_ableton_link,
        "reference" => mode.reference,
        _ => false,
    }
}

/// The switch: `mode` shown, each pick handed to `on_mode`.
#[component]
pub fn ModeSwitch(mode: DeviceMode, on_mode: EventHandler<DeviceMode>) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        style { {STYLE} }
        div { class: "ln-mode", "data-mode-switch": mode.mode.name().to_lowercase(),
            div { class: "ln-mode-row", role: "radiogroup", "aria-label": "Engine mode",
                for each in Mode::ALL {
                    button {
                        key: "{each.name()}",
                        "data-mode": each.name().to_lowercase(),
                        "aria-pressed": if each == mode.mode { "true" } else { "false" },
                        title: each.runs(),
                        onclick: move |_| {
                            if each == mode.mode {
                                open.toggle();
                            } else {
                                open.set(false);
                                on_mode.call(DeviceMode { mode: each, ..mode });
                            }
                        },
                        "{each.name()}"
                    }
                }
            }
            if open() {
                div { class: "ln-mode-sheet", "data-mode-sheet": "",
                    div { class: "runs", "{mode.mode.runs()}" }
                    for (key, words) in settings(mode.mode).iter().copied() {
                        label { key: "{key}",
                            input {
                                r#type: "checkbox",
                                "data-mode-setting": key,
                                checked: setting_of(mode, key),
                                onchange: move |event: FormEvent| on_mode.call(with_setting(mode, key, event.checked())),
                            }
                            "{words}"
                        }
                    }
                }
            }
        }
    }
}
