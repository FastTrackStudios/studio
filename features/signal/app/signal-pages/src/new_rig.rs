//! The New Rig window: what the rig is called and what it starts as. A name
//! and Enter is all it takes.

use app_frame::look::{Accent, DIM, INK, RED, RIM};
use dioxus::prelude::*;
use signal_performance::{Template, free_name};

use crate::window::{Answer, use_answers};

const ACCENT: Accent = Accent::SIGNAL;

/// The smallest thing a finger is asked to press, px.
const TOUCH: f64 = 44.0;

/// A rig asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRig {
    pub name: String,
    pub template: Template,
}

/// The name typed as it's used, its spaces trimmed; for none, the
/// template's own ("Guitar"), or the first like it that's free.
#[must_use]
pub fn named(typed: &str, template: Template, taken: &[String]) -> String {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        return free_name(template.name(), &taken);
    }
    name
}

/// The window, over the page while it's asked, on template `from`. `onmake` makes the rig, or
/// says why it can't be.
#[component]
pub fn NewRigWindow(
    #[props(default)] from: Template,
    taken: Vec<String>,
    onmake: Callback<NewRig, Result<(), String>>,
    onclose: EventHandler<()>,
) -> Element {
    let mut typed = use_signal(String::new);
    let mut template = use_signal(|| from);
    let mut refused = use_signal(|| None::<String>);
    let suggested = named("", template(), &taken);
    let make = use_callback(move |()| {
        let template = *template.peek();
        let name = named(&typed.peek(), template, &taken);
        match onmake.call(NewRig { name, template }) {
            Ok(()) => onclose.call(()),
            Err(why) => refused.set(Some(why)),
        }
    });
    use_answers(use_callback(move |answer| match answer {
        Answer::Enter => make.call(()),
        Answer::Escape => onclose.call(()),
        _ => {}
    }));
    let button =
        format!("height:{TOUCH}px; padding:0 20px; border:none; border-radius:10px; font-size:15px; font-weight:600; cursor:pointer;");
    let label = format!("font-size:12px; font-weight:600; color:{DIM}; margin:14px 0 6px;");
    rsx! {
        div {
            "data-new-rig": "",
            // Near the top: a tablet's keyboard covers the lower half.
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:flex-start; justify-content:center; box-sizing:border-box; padding:12vh 16px 16px; background:rgba(0,0,0,0.55);",
            onclick: move |_| onclose.call(()),
            div {
                role: "dialog",
                aria_label: "New rig",
                style: "width:100%; max-width:480px; max-height:100%; overflow-y:auto; box-sizing:border-box; padding:18px; border-radius:16px; background:#1D1E22; border:1px solid {RIM}; color:{INK};",
                onclick: move |event| event.stop_propagation(),
                div { style: "font-size:17px; font-weight:700; margin-bottom:12px;", "New rig" }
                input {
                    "data-new-rig-name": "",
                    r#type: "text",
                    aria_label: "Name",
                    placeholder: "{suggested}",
                    autocomplete: "off",
                    value: "{typed}",
                    // 16 px, or Safari zooms the page to the field.
                    style: "width:100%; height:{TOUCH}px; box-sizing:border-box; padding:0 12px; border-radius:10px; outline:none; background:#0D0E10; color:inherit; font-size:16px; border:1px solid {ACCENT.ink};",
                    onmounted: move |event: MountedEvent| async move {
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| {
                        typed.set(event.value());
                        refused.set(None);
                    },
                }
                div { style: "{label}", "Start from" }
                div { style: "display:flex; gap:8px;",
                    for choice in Template::ALL {
                        {
                            let on = template() == choice;
                            let (ground, rim, ink) = if on { (ACCENT.soft, ACCENT.ink, INK) } else { ("#26292f", "transparent", DIM) };
                            rsx! {
                                button {
                                    key: "{choice.name()}",
                                    "data-template": "{choice.name()}",
                                    "data-on": "{on}",
                                    aria_pressed: "{on}",
                                    style: "flex:1 1 0; min-width:0; height:64px; border-radius:10px; border:1px solid {rim}; background:{ground}; color:{ink}; font-size:15px; font-weight:600; cursor:pointer;",
                                    onclick: move |_| {
                                        template.set(choice);
                                        refused.set(None);
                                    },
                                    onkeydown: move |event| {
                                        if event.key().to_string() == "Enter" {
                                            event.stop_propagation();
                                            template.set(choice);
                                        }
                                    },
                                    "{choice.name()}"
                                }
                            }
                        }
                    }
                }
                if let Some(why) = refused() {
                    div { "data-refused": "", role: "alert", style: "margin-top:12px; font-size:13px; color:{RED};", "{why}" }
                }
                div { style: "display:flex; justify-content:flex-end; gap:8px; margin-top:18px;",
                    button {
                        style: "{button} background:#26292f; color:{INK};",
                        onclick: move |_| onclose.call(()),
                        // Enter is Create everywhere else in the window.
                        onkeydown: move |event| {
                            if event.key().to_string() == "Enter" {
                                event.stop_propagation();
                                onclose.call(());
                            }
                        },
                        "Cancel"
                    }
                    button {
                        "data-new-rig-create": "",
                        style: "{button} background:{ACCENT.fill}; color:{ACCENT.on_fill};",
                        onclick: move |_| make.call(()),
                        "Create"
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
    fn a_name_is_trimmed_and_none_takes_the_templates() {
        assert_eq!(named("  Sunday   lead ", Template::Guitar, &[]), "Sunday lead");
        assert_eq!(named(" ", Template::Bass, &[]), "Bass");
        assert_eq!(named("", Template::Guitar, &["guitar".into()]), "Guitar 2");
    }
}
