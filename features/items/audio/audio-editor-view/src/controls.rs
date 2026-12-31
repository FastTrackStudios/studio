//! The toolbar's buttons.

use dioxus::prelude::*;
use theme::Look;

/// The keys given back to the editor, once what held them is gone.
#[derive(Clone, Copy)]
pub struct Refocus(pub Callback<()>);

/// How tall what a finger presses is.
pub const FINGER: f64 = 44.0;

/// A button of the toolbar: an icon's path, or a word.
#[component]
pub fn Press(
    name: String,
    #[props(default)] icon: Option<&'static str>,
    #[props(default)] word: Option<String>,
    #[props(default)] on: bool,
    #[props(default)] off: bool,
    /// A finger's size.
    #[props(default)]
    tall: bool,
    onpress: EventHandler<()>,
) -> Element {
    let look: std::sync::Arc<Look> = theme::current::use_look();
    let chrome = &look.chrome;
    let (ground, ink) = if on {
        (chrome.accent.css(), chrome.text_bright.css())
    } else {
        ("transparent".to_owned(), chrome.text.css())
    };
    let faded = if off { "0.35" } else { "1" };
    let wide = if word.is_some() { "0 10px" } else { "0 7px" };
    // Its sides are padded: an icon's is as wide as it's tall.
    let (high, least) = if tall { (FINGER, FINGER - 14.0) } else { (28.0, 28.0) };
    rsx! {
        div {
            "data-press": "{name}",
            "data-on": "{on}",
            role: "button",
            "aria-label": "{name}",
            title: "{name}",
            style: "flex:none; height:{high}px; min-width:{least}px; padding:{wide}; display:flex; align-items:center; justify-content:center; border-radius:6px; \
                    background:{ground}; color:{ink}; opacity:{faded}; font-size:12px; white-space:nowrap; cursor:pointer;",
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                if !off {
                    onpress.call(());
                }
            },
            if let Some(path) = icon {
                svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;",
                    path { d: path, fill: "none", stroke: "{ink}", stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
            if let Some(word) = word { "{word}" }
        }
    }
}

/// A number: dragged across (Shift ten times finer), double-clicked back to
/// its own, Alt-double-clicked to type it. Told once, when it's let go.
#[component]
pub fn Number(
    name: String,
    value: f64,
    /// What it goes back to.
    home: f64,
    range: (f64, f64),
    /// How much a pixel is worth.
    per_px: f64,
    /// Rounded to this.
    step: f64,
    /// Written after it.
    unit: &'static str,
    /// A plus sign before one over nothing.
    #[props(default)]
    signed: bool,
    #[props(default)] off: bool,
    onset: EventHandler<f64>,
) -> Element {
    use value_drag::{Does, Place, ValueMap, moved};
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let map = try_use_context::<ValueMap>().unwrap_or_default();
    let held = |keys: Modifiers| value_drag::Held {
        ctrl: keys.ctrl() || keys.meta(),
        shift: keys.shift(),
        alt: keys.alt(),
    };
    // What the drag does and where it began, and what it says now.
    let mut dragging = use_signal(|| None::<(Does, f64)>);
    let mut now = use_signal(|| value);
    let mut typing = use_signal(|| None::<String>);
    let shown = if dragging.read().is_some() { now() } else { value };
    let set = move |to: f64| {
        let to = ((to / step).round() * step).clamp(range.0, range.1);
        if (to - value).abs() > step / 10.0 {
            onset.call(to);
        }
    };
    let refocus = try_use_context::<Refocus>();
    let mut typed = move || {
        if let Some(words) = typing.take() {
            if let Some(Refocus(back)) = refocus {
                back.call(());
            }
            let number: String = words.chars().filter(|c| c.is_ascii_digit() || ".-".contains(*c)).collect();
            if let Ok(to) = number.parse::<f64>() {
                set(to);
            }
        }
    };
    let ink = if (shown - home).abs() > step / 10.0 {
        chrome.text_bright.css()
    } else {
        chrome.text_dim.css()
    };
    let faded = if off { "0.35" } else { "1" };
    let (pressing, double) = (map.clone(), map);
    if typing.read().is_some() {
        return rsx! {
            input {
                "data-number-typed": "{name}",
                r#type: "text",
                autofocus: true,
                value: "{shown}",
                style: "flex:none; width:52px; height:18px; padding:0 4px; box-sizing:border-box; border:1px solid {chrome.accent.css()}; border-radius:4px; background:{chrome.surface_deep.css()}; color:{chrome.text_bright.css()}; font-size:11px;",
                oninput: move |event| typing.set(Some(event.value())),
                onkeydown: move |event| {
                    event.stop_propagation();
                    match event.key() {
                        Key::Named(NamedKey::Enter) => typed(),
                        Key::Named(NamedKey::Escape) => {
                            typing.set(None);
                            if let Some(Refocus(back)) = refocus {
                                back.call(());
                            }
                        }
                        _ => {}
                    }
                },
                onblur: move |_| typed(),
            }
        };
    }
    rsx! {
        div {
            "data-number": "{name}",
            "data-mouse-place": "{Place::AudioNumber.name()}",
            "data-pointer-capture": "",
            role: "slider",
            "aria-label": "{name}",
            title: "{name}",
            style: "flex:none; min-width:44px; height:18px; padding:0 5px; box-sizing:border-box; display:flex; align-items:center; justify-content:flex-end; border-radius:4px; \
                    background:{chrome.surface_deep.css()}; color:{ink}; opacity:{faded}; font-size:11px; font-variant-numeric:tabular-nums; white-space:nowrap; cursor:ew-resize;",
            onmousedown: move |event| {
                event.prevent_default();
                event.stop_propagation();
                if let Some(does) = pressing.0.borrow().1.drag(Place::AudioNumber, held(event.modifiers())).filter(|_| !off) {
                    now.set(value);
                    dragging.set(Some((does, event.client_coordinates().x)));
                }
            },
            onmousemove: move |event| {
                if let Some((does, from)) = *dragging.peek() {
                    let to = moved(value, event.client_coordinates().x - from, per_px, does, range);
                    now.set((to / step).round() * step);
                }
            },
            onmouseup: move |_| {
                if dragging.take().is_some() {
                    set(*now.peek());
                }
            },
            ondoubleclick: move |event| {
                event.stop_propagation();
                dragging.set(None);
                match double.0.borrow().1.double_click(Place::AudioNumber, held(event.modifiers())).filter(|_| !off) {
                    Some(Does::Reset) => set(home),
                    Some(Does::TypeValue) => typing.set(Some(String::new())),
                    _ => {}
                }
            },
            "{written(shown, unit, signed, step)}"
        }
    }
}

fn written(value: f64, unit: &str, signed: bool, step: f64) -> String {
    // No minus sign on nothing.
    let places = if step < 0.01 {
        3
    } else if step < 0.1 {
        2
    } else {
        1
    };
    let number = format!("{value:.places$}");
    let number = number.trim_end_matches('0').trim_end_matches('.');
    let number = if number == "-0" { "0" } else { number };
    let sign = if signed && value > 0.0 && number != "0" { "+" } else { "" };
    format!("{sign}{number}{unit}")
}

/// A line between two runs of buttons.
#[component]
pub fn Gap() -> Element {
    let look = theme::current::use_look();
    rsx! {
        div { style: "flex:none; width:1px; height:18px; margin:0 5px; background:{look.chrome.border.css()};" }
    }
}

/// The icons, 16 by 16.
pub mod icon {
    pub const LESS_TIME: &str = "M2 8h4M4.5 5.5 7 8l-2.5 2.5M14 8h-4M11.5 5.5 9 8l2.5 2.5";
    pub const MORE_TIME: &str = "M7 8H2M4.5 5.5 2 8l2.5 2.5M9 8h5M11.5 5.5 14 8l-2.5 2.5";
    pub const SHORTER: &str = "M8 2v4M5.5 3.5 8 6l2.5-2.5M8 14v-4M5.5 12.5 8 10l2.5 2.5";
    pub const TALLER: &str = "M8 7V2M5.5 4.5 8 2l2.5 2.5M8 9v5M5.5 11.5 8 14l2.5-2.5";
    pub const QUIET: &str = "M2 8h2l1.5-2 2 4 2-4L11 8h3";
    pub const LOUD: &str = "M2 8h1.5L5.5 2.5l3 11 2.5-8L12.5 8H14";
    pub const SELECTION: &str = "M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3M5 8h6";
    pub const ALL: &str = "M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3";
    pub const LINKED: &str = "M7 9a3 3 0 0 0 4.2 0l2-2A3 3 0 0 0 9 2.8l-1 1M9 7a3 3 0 0 0-4.2 0l-2 2A3 3 0 0 0 7 13.2l1-1";
    pub const APART: &str = "M6.5 11.5 5.6 12.4A2.6 2.6 0 0 1 2 8.8L4 6.8M9.5 4.5l.9-.9A2.6 2.6 0 0 1 14 7.2L12 9.2M3 3l10 10";
    pub const POINTER: &str = "M4 2l8.5 6.5-4 .6L11 13.5l-1.8.9-2.3-4.5L4 12.5z";
    pub const SLICE: &str = "M8 1.5v13M2 5h3.5v6H2M14 5h-3.5v6H14";
    pub const SLIP: &str = "M2 3v10M14 3v10M4.5 8h7M6.5 6l-2 2 2 2M9.5 6l2 2-2 2";
    pub const TRIM: &str = "M9 2.5v11M9 2.5h3.5M9 13.5h3.5M2 8h4.5M4.5 6l2 2-2 2";
    pub const FADE: &str = "M2 13C7 13 9 3 14 3M2 3c5 0 7 10 12 10";
    pub const LEVEL: &str = "M1.5 11 5 5l4 4 5.5-6M5 3.5a1.5 1.5 0 1 0 .01 0M9 7.5a1.5 1.5 0 1 0 .01 0";
    pub const DRAW: &str = "M3 13l.8-3L11 2.8l2.2 2.2L6 12.2zM9.5 4.3l2.2 2.2";
    pub const PIN: &str = "M8 6.5v8M8 1.5 10.5 4 8 6.5 5.5 4zM1.5 10.5h3M3 9l-1.5 1.5L3 12M14.5 10.5h-3M13 9l1.5 1.5L13 12";
    pub const FILL: &str = "M2 4h3.5v8H2M14 4h-3.5v8H14M7 8h2";
    pub const LOOP: &str = "M11 2.5 13.5 5 11 7.5M13 5H5a2.5 2.5 0 0 0-2.5 2.5V8M5 13.5 2.5 11 5 8.5M3 11h8a2.5 2.5 0 0 0 2.5-2.5V8";
    pub const PREVIOUS: &str = "M10 3 5 8l5 5";
    pub const NEXT: &str = "M6 3l5 5-5 5";
    pub const ACCEPT: &str = "M3 8.5 6.5 12 13 4.5";
    pub const PUT_BACK: &str = "M5.5 2.5 2.5 5.5l3 3M3 5.5h6.5a4 4 0 0 1 0 8H5";
    pub const CLOSE: &str = "M4 4l8 8M12 4l-8 8";
    pub const FOLLOW: &str = "M4 2v12M7 5l4 3-4 3M13 2v12";
}

#[cfg(test)]
mod tests {
    use super::written;

    #[test]
    fn a_number_is_written_with_the_digits_it_needs_and_no_sign_on_nothing() {
        assert_eq!(written(1.251, " s", false, 0.001), "1.251 s");
        assert_eq!(written(-0.01, "", true, 0.01), "-0.01");
        assert_eq!(written(-0.01, " dB", true, 0.1), "0 dB");
        assert_eq!(written(3.0, " dB", true, 0.1), "+3 dB");
        assert_eq!(written(-6.0, " dB", true, 0.1), "-6 dB");
        assert_eq!(written(2.5, " ms", false, 0.5), "2.5 ms");
    }
}
