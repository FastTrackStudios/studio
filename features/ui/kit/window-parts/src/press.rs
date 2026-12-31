//! What a person presses: a button, joined choices, a tick.

use dioxus::prelude::*;

/// What a button is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Plain,
    /// The window's one main action, or a button that's on.
    Main,
    /// Loses something that can't be brought back.
    Danger,
    /// No ground until the pointer is on it: closing, folding.
    Quiet,
}

impl Tone {
    fn class(self) -> &'static str {
        match self {
            Tone::Plain => "",
            Tone::Main => " main",
            Tone::Danger => " danger",
            Tone::Quiet => " quiet",
        }
    }
}

/// Whether the keyboard is on a part: the focus came to it by key, not by
/// a press on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Focus {
    #[default]
    Away,
    /// Pressed with the pointer: no ring, and its keys stay the window's.
    Pressed,
    Keyed,
}

impl Focus {
    pub(crate) fn arrived(self) -> Focus {
        if self == Focus::Pressed { Focus::Pressed } else { Focus::Keyed }
    }
}

/// Whether `key` presses the part the keyboard is on.
pub(crate) fn presses(focus: Focus, key: &str) -> bool {
    focus == Focus::Keyed && matches!(key, "Enter" | " " | "Space")
}

/// The button every part is: pressed by pointer, and by Enter or Space
/// while the keyboard is on it.
#[component]
fn Press(
    class: String,
    disabled: bool,
    onpress: EventHandler<()>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut focus = use_signal(Focus::default);
    let ring = if focus() == Focus::Keyed { " ring" } else { "" };
    let off = if disabled { " off" } else { "" };
    rsx! {
        button {
            r#type: "button",
            class: "{class}{off}{ring}",
            tabindex: if disabled { "-1" } else { "0" },
            disabled,
            onmousedown: move |_| focus.set(Focus::Pressed),
            onfocus: move |_| {
                let now = *focus.peek();
                focus.set(now.arrived());
            },
            onblur: move |_| focus.set(Focus::Away),
            onkeydown: move |event| {
                if !disabled && presses(*focus.peek(), &event.key().to_string()) {
                    event.prevent_default();
                    event.stop_propagation();
                    if !event.is_auto_repeating() {
                        onpress.call(());
                    }
                }
            },
            onclick: move |_| {
                if !disabled {
                    onpress.call(());
                }
            },
            ..attributes,
            {children}
        }
    }
}

/// A button. In a strip or a list's row it's `bar` high (22 px), else 28.
#[component]
pub fn Button(
    #[props(default)] tone: Tone,
    #[props(default)] bar: bool,
    #[props(default)] disabled: bool,
    onpress: EventHandler<()>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let bar = if bar { " bar" } else { "" };
    rsx! {
        Press { class: "fts-w-button{bar}{tone.class()}", disabled, onpress, attributes, {children} }
    }
}

/// A line of a list that's pressed: `lit` while it's chosen.
#[component]
pub fn Item(
    #[props(default)] lit: bool,
    onpress: EventHandler<()>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        Press { class: if lit { "fts-w-item lit" } else { "fts-w-item" }, disabled: false, onpress, attributes, {children} }
    }
}

/// A window's ×, or a row's (`title` says what it takes away).
#[component]
pub fn Close(
    #[props(default)] bar: bool,
    #[props(into, default = "Close".to_owned())] title: String,
    onpress: EventHandler<()>,
) -> Element {
    let bar = if bar { " bar" } else { "" };
    rsx! {
        Press { class: "fts-w-button fts-w-close quiet{bar}", disabled: false, onpress, aria_label: "{title}", title,
            svg { width: "12", height: "12", view_box: "0 0 12 12", style: "width:12px;height:12px;pointer-events:none;",
                path { d: "M2 2l8 8M10 2l-8 8", fill: "none", stroke: "currentColor", stroke_width: "1.5", stroke_linecap: "round" }
            }
        }
    }
}

/// Choices joined in one row, the ones in `lit` lit: one of several (a
/// mode), or any of several (what to include).
#[component]
pub fn Choices(
    names: Vec<String>,
    lit: Vec<usize>,
    #[props(default)] disabled: bool,
    /// Each choice is found by it (`data-choice`), with its name.
    #[props(default)]
    mark: String,
    onpick: EventHandler<usize>,
) -> Element {
    rsx! {
        div { class: "fts-w-choices", role: "group",
            for (n, name) in names.into_iter().enumerate() {
                Press {
                    key: "{n}",
                    class: if lit.contains(&n) { "fts-w-choice lit" } else { "fts-w-choice" },
                    disabled,
                    onpress: move |()| onpick.call(n),
                    aria_pressed: "{lit.contains(&n)}",
                    "data-choice": "{mark}-{name}",
                    "{name}"
                }
            }
        }
    }
}

/// A box to tick, its words beside it.
#[component]
pub fn Tick(
    on: bool,
    #[props(into)] label: String,
    #[props(default)] disabled: bool,
    ontick: EventHandler<bool>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
) -> Element {
    rsx! {
        Press {
            class: if on { "fts-w-tick lit" } else { "fts-w-tick" },
            disabled,
            onpress: move |()| ontick.call(!on),
            role: "checkbox",
            aria_checked: "{on}",
            attributes,
            span { class: "fts-w-tick-box",
                if on {
                    svg { width: "10", height: "10", view_box: "0 0 10 10", style: "width:10px;height:10px;pointer-events:none;",
                        path { d: "M2 5.2l2.1 2.1L8 3.2", fill: "none", stroke: "#ffffff", stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                    }
                }
            }
            "{label}"
        }
    }
}
