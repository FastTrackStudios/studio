//! Transpose to a key: the key, which way to go there, and whether it's the
//! whole chart or the bars selected. Steps of a semitone have their own
//! buttons ([`crate::actions::Action::Transpose`]).

use app_frame::look::{DIM, INK, RIM};
use chart::Way;
use dioxus::prelude::*;

use crate::arrangement::TOUCH;
use crate::naming::Choice;
use crate::parts::ACCENT;
use crate::state::Keyflow;

/// The keys offered, by semitone from C, and the one with two names as good
/// (written with sharps, with flats).
const MAJORS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MINORS: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B"];
const MAJOR_TWINS: (usize, [&str; 2]) = (6, ["F#", "Gb"]);
const MINOR_TWINS: (usize, [&str; 2]) = (3, ["D#", "Eb"]);

/// The twelve keys a chart in `minor` or major goes to, the one with two
/// names called as `flats` asks.
#[must_use]
pub fn keys(minor: bool, flats: bool) -> [&'static str; 12] {
    let (mut keys, (at, names)) = if minor { (MINORS, MINOR_TWINS) } else { (MAJORS, MAJOR_TWINS) };
    keys[at] = names[usize::from(flats)];
    keys
}

/// The sheet, over the window while it's open.
#[component]
pub fn TransposeTo() -> Element {
    let keyflow: Keyflow = use_context();
    if (keyflow.transposing)() {
        rsx! { Asked {} }
    } else {
        rsx! {}
    }
}

#[component]
fn Asked() -> Element {
    let keyflow: Keyflow = use_context();
    let mut open = keyflow.transposing;
    let bars = use_hook(|| keyflow.bars_to_transpose());
    let mut only_bars = use_signal(|| bars.is_some());
    // The key they start in, as it's written: `G`, `F#m`.
    let of = move |only: bool| {
        let first = bars.filter(|_| only).map_or(1, |bars| bars.from);
        chart_editing::key_at(&keyflow.chart.peek().text, first)
    };
    let from = use_memo(move || of(only_bars()));
    let minor = from().is_some_and(|key| key.ends_with('m'));
    let mut flats = use_signal(|| of(bars.is_some()).is_none_or(|key| key.contains('b')));
    let mut key = use_signal(|| {
        let from = of(bars.is_some()).unwrap_or_else(|| "C".to_owned());
        let at = crate::theory::Key::read(&from).map_or(0, crate::theory::Key::semitone);
        usize::from(at)
    });
    let mut way = use_signal(Way::default);
    let mut refused = use_signal(|| None::<String>);
    let offered = keys(minor, flats());
    let (twin, names) = if minor { MINOR_TWINS } else { MAJOR_TWINS };
    let called = move |name: &str| crate::theory::shown(&format!("{name}{}", if minor { "m" } else { "" }));
    let mut go = move || {
        let key = keys(minor, *flats.peek())[*key.peek()];
        match keyflow.transpose_to(key, *way.peek(), bars.filter(|_| *only_bars.peek())) {
            Ok(()) => open.set(false),
            Err(why) => refused.set(Some(why)),
        }
    };
    let (height, font) = if keyflow.phone() { (TOUCH, 16) } else { (32.0, 14) };
    let label = format!("font-size:12px; font-weight:600; color:{DIM}; margin:12px 0 5px;");
    let button = format!("height:{height}px; padding:0 18px; border-radius:10px; font-size:{font}px; font-weight:600; cursor:pointer;");
    let selected = bars.map(|bars| {
        if bars.from == bars.to {
            format!("Bar {}", bars.from)
        } else {
            format!("Bars {}–{}", bars.from, bars.to)
        }
    });
    rsx! {
        div {
            "data-transpose-to": "",
            tabindex: "0",
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:flex-start; justify-content:center; box-sizing:border-box; outline:none; padding:max(8px, env(safe-area-inset-top)) 16px 8px; background:rgba(0,0,0,0.55);",
            onclick: move |_| open.set(false),
            onmounted: move |event: MountedEvent| async move {
                let _ = event.set_focus(true).await; // not focused: it's still pressed
            },
            onkeydown: move |event: KeyboardEvent| {
                event.stop_propagation();
                match event.key().to_string().as_str() {
                    "Enter" => go(),
                    "Escape" => open.set(false),
                    _ => {}
                }
            },
            div {
                role: "dialog",
                aria_label: "Transpose",
                style: "width:100%; max-width:440px; max-height:100%; display:flex; flex-direction:column; overflow:hidden; box-sizing:border-box; border-radius:16px; background:#1D1E22; border:1px solid {RIM}; color:{INK};",
                onclick: move |event| event.stop_propagation(),
                div { style: "flex:none; padding:14px 18px 0; font-size:17px; font-weight:700;", "Transpose" }
                div { style: "flex:0 1 auto; min-height:0; overflow-y:scroll; padding:0 18px 2px;",
                    if let Some(selected) = selected {
                        div { style: "display:grid; grid-template-columns:repeat(2, minmax(0, 1fr)); gap:5px; margin-top:12px;",
                            Choice { hook: "whole", words: "Whole chart", on: !only_bars(), height, onpress: move |()| only_bars.set(false) }
                            Choice { hook: "bars", words: selected, on: only_bars(), height, onpress: move |()| only_bars.set(true) }
                        }
                    }
                    div { style: "{label}",
                        if let Some(from) = from() {
                            "From {crate::theory::shown(&from)} to"
                        } else {
                            "To"
                        }
                    }
                    div { style: "display:grid; grid-template-columns:repeat(6, minmax(0, 1fr)); gap:5px;",
                        for (n , name) in offered.into_iter().enumerate() {
                            Choice {
                                key: "{n}",
                                hook: "to-{n}",
                                words: called(name),
                                on: key() == n,
                                height,
                                onpress: move |()| {
                                    key.set(n);
                                    refused.set(None);
                                },
                            }
                        }
                    }
                    div { style: "{label}", "Written with" }
                    div { style: "display:grid; grid-template-columns:repeat(2, minmax(0, 1fr)); gap:5px;",
                        for (n , name) in names.into_iter().enumerate() {
                            Choice {
                                key: "{name}",
                                hook: if n == 0 { "sharps" } else { "flats" },
                                words: format!("{}: {}", if n == 0 { "Sharps" } else { "Flats" }, called(name)),
                                on: flats() == (n == 1),
                                height,
                                onpress: move |()| {
                                    flats.set(n == 1);
                                    key.set(twin);
                                    refused.set(None);
                                },
                            }
                        }
                    }
                    div { style: "{label}", "Notes go" }
                    div { style: "display:grid; grid-template-columns:repeat(3, minmax(0, 1fr)); gap:5px;",
                        for (each , hook , words) in [(Way::Closest, "closest", "The closest way"), (Way::Up, "up", "Up"), (Way::Down, "down", "Down")] {
                            Choice { key: "{hook}", hook, words, on: way() == each, height, onpress: move |()| way.set(each) }
                        }
                    }
                }
                if let Some(why) = refused() {
                    div { "data-transpose-refused": "", style: "flex:none; padding:8px 18px 0; font-size:13px; color:{DIM};", "{why}" }
                }
                div { style: "flex:none; display:flex; justify-content:flex-end; gap:10px; padding:12px 18px 14px;",
                    button {
                        style: "{button} border:1px solid {RIM}; background:transparent; color:{INK};",
                        onclick: move |_| open.set(false),
                        "Cancel"
                    }
                    button {
                        "data-transpose-go": "",
                        style: "{button} border:none; background:{ACCENT}; color:#ffffff;",
                        onclick: move |_| go(),
                        "Transpose"
                    }
                }
            }
        }
    }
}
