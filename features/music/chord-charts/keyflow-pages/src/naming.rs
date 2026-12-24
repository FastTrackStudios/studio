//! New chart, and Make a copy, ask what the chart is called before they make
//! it: a chart is filed under its name (on Drive, its song's folder), and
//! what is filed keeps that name, whatever the title on the page is changed
//! to later.

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;

use crate::arrangement::TOUCH;
use crate::parts::ACCENT;
use crate::state::Keyflow;

/// What a chart nobody named is called.
pub const UNNAMED: &str = "Untitled";

/// The chart a name is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// A new one.
    New,
    /// A copy of the open one.
    Copy,
}

/// The name typed as it's used: its spaces trimmed, [`UNNAMED`] for none.
#[must_use]
pub fn named(typed: &str) -> String {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { UNNAMED.to_owned() } else { name }
}

/// `name` as a file or folder can be called: `AC/DC` is `AC-DC`.
#[must_use]
pub fn filed(name: &str) -> String {
    let safe = name.replace(['/', '\\'], "-");
    if safe.trim_matches('.').is_empty() { UNNAMED.to_owned() } else { safe }
}

/// The question, over the window while it's asked.
#[component]
pub fn NameChart() -> Element {
    let keyflow: Keyflow = use_context();
    match (keyflow.naming)() {
        Some(what) => rsx! { Asked { what } },
        None => rsx! {},
    }
}

#[component]
fn Asked(what: Naming) -> Element {
    let keyflow: Keyflow = use_context();
    let mut naming = keyflow.naming;
    let mut typed = use_signal(|| match what {
        Naming::New => String::new(),
        Naming::Copy => format!("{} copy", keyflow.chart.peek().title),
    });
    let (heading, does) = match what {
        Naming::New => ("New chart", "Create"),
        Naming::Copy => ("Make a copy", "Copy"),
    };
    let mut refused = use_signal(|| None::<String>);
    let mut make = move || {
        let name = named(&typed.peek());
        let made = match what {
            Naming::New => keyflow.new_chart(&name),
            Naming::Copy => keyflow.copy_chart(&name),
        };
        match made {
            Ok(()) => naming.set(None),
            Err(why) => refused.set(Some(why)),
        }
    };
    // 16 px on a phone, or Safari zooms the page to the field.
    let (height, font) = if keyflow.phone() { (TOUCH, 16) } else { (32.0, 14) };
    let button = format!("height:{height}px; padding:0 18px; border-radius:10px; font-size:{font}px; font-weight:600; cursor:pointer;");
    rsx! {
        div {
            "data-name-chart": "",
            // Near the top: a phone's keyboard covers the lower half.
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:flex-start; justify-content:center; box-sizing:border-box; padding:max(12vh, env(safe-area-inset-top)) 16px 16px; background:rgba(0,0,0,0.55);",
            onclick: move |_| naming.set(None),
            div {
                role: "dialog",
                aria_label: heading,
                style: "width:100%; max-width:420px; box-sizing:border-box; padding:18px; border-radius:16px; background:#171016; border:1px solid {RIM}; color:{INK};",
                onclick: move |event| event.stop_propagation(),
                div { style: "font-size:17px; font-weight:700; margin-bottom:12px;", "{heading}" }
                input {
                    "data-name-input": "",
                    r#type: "text",
                    aria_label: "What the chart is called",
                    placeholder: "What is it called?",
                    autocomplete: "off",
                    value: "{typed}",
                    style: "width:100%; height:{height}px; box-sizing:border-box; padding:0 12px; border-radius:10px; border:1px solid {ACCENT}; outline:none; background:#0A0609; color:inherit; font-size:{font}px;",
                    onmounted: move |event: MountedEvent| async move {
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| {
                        typed.set(event.value());
                        refused.set(None);
                    },
                    // Its keys are its own, never the window's.
                    onkeydown: move |event| {
                        event.stop_propagation();
                        match event.key().to_string().as_str() {
                            "Enter" => make(),
                            "Escape" => naming.set(None),
                            _ => {}
                        }
                    },
                }
                if let Some(why) = refused() {
                    div { "data-name-refused": "", style: "margin-top:8px; font-size:13px; color:{DIM};", "{why}" }
                }
                div { style: "display:flex; justify-content:flex-end; gap:10px; margin-top:14px;",
                    button {
                        "data-name-cancel": "",
                        style: "{button} border:1px solid {RIM}; background:transparent; color:{INK};",
                        onclick: move |_| naming.set(None),
                        "Cancel"
                    }
                    button {
                        "data-name-make": "",
                        style: "{button} border:none; background:{ACCENT}; color:#ffffff;",
                        onclick: move |_| make(),
                        "{does}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_tidied_and_none_is_untitled() {
        assert_eq!(named("  Harbor   Lights "), "Harbor Lights");
        assert_eq!(named(" "), "Untitled");
    }

    #[test]
    fn a_name_no_folder_can_have_is_filed_as_one_it_can() {
        assert_eq!(filed("North/South"), "North-South");
        assert_eq!(filed(".."), "Untitled");
        assert_eq!(filed("Harbor Lights"), "Harbor Lights");
    }
}
