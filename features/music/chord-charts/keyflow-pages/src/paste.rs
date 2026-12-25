//! Home's Paste: a chord sheet or an iReal Pro link, pasted instead of picked.
//!
//! The button (and Ctrl+V on Home) opens a field to paste in; in a browser
//! Ctrl+V on Home brings the chart in at once, as the browser says what was
//! pasted. Both are [`Keyflow::paste`], which reports as Import does.

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;

use crate::actions::SpaceId;
use crate::arrangement::TOUCH;
use crate::parts::ACCENT;
use crate::state::Keyflow;

/// Tells the window what is pasted outside a field.
#[cfg(target_arch = "wasm32")]
const PASTED: &str = r#"
document.addEventListener('paste', (event) => {
    const at = event.target;
    if (at && at.closest && at.closest('input, textarea, [contenteditable]')) return;
    const text = event.clipboardData && event.clipboardData.getData('text/plain');
    if (text) dioxus.send(text);
});
await new Promise(() => {});
"#;

impl Keyflow {
    /// The field to paste in, opened; where nothing can be kept, Home says why.
    pub fn open_paste(self) {
        if self.naming.peek().is_none() {
            let mut pasting = self.pasting;
            pasting.set(true);
        }
    }

    /// `text` from the system's own paste button, over the dialog: a chart, brought in.
    pub fn brought(self, text: &str) {
        let mut pasting = self.pasting;
        if *pasting.peek() && !text.trim().is_empty() {
            pasting.set(false);
            self.paste(text);
        }
    }

    /// `text` pasted in a browser, outside any field: a chart's on Home, nothing elsewhere.
    pub fn pasted(self, text: &str) {
        if self.space() == SpaceId::Home && self.naming.peek().is_none() && !*self.pasting.peek() {
            self.paste(text);
        }
    }
}

/// Hears what is pasted in a browser; draws nothing.
#[component]
pub fn Listens() -> Element {
    #[cfg(target_arch = "wasm32")]
    {
        let keyflow: Keyflow = use_context();
        use_future(move || async move {
            let mut heard = document::eval(PASTED);
            while let Ok(text) = heard.recv::<String>().await {
                keyflow.pasted(&text);
            }
        });
    }
    rsx! {}
}

/// Paste, beside Import.
#[component]
pub fn PasteButton(
    /// Big enough for a thumb (a phone's Home).
    #[props(default)]
    touch: bool,
) -> Element {
    let keyflow: Keyflow = use_context();
    let size = if touch {
        "height:44px; padding:0 16px; border-radius:22px; font-size:14px; font-weight:600;"
    } else {
        "margin-right:8px; padding:4px 10px; border-radius:6px; font-size:12px;"
    };
    rsx! {
        button {
            "data-action": "chart.paste",
            title: "Paste a chord sheet or an iReal Pro link",
            style: "{size} border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-family:inherit; cursor:pointer;",
            onclick: move |_| keyflow.open_paste(),
            "Paste"
        }
    }
}

/// The field, over the window while it's open.
#[component]
pub fn Paste() -> Element {
    let keyflow: Keyflow = use_context();
    if (keyflow.pasting)() {
        rsx! { Field {} }
    } else {
        rsx! {}
    }
}

/// How wide the system's paste button is, px.
const SYSTEM_PASTE: f64 = 104.0;

/// Where the system's own paste button goes, if this app has one: it's laid
/// over this empty place, and moves when the window turns.
#[component]
fn SystemPaste(height: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let button = keyflow.supply.peek().as_ref().and_then(|supply| supply.paste_button.clone());
    let mut place = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let shown = button.clone();
    use_effect(move || {
        let _turned = (keyflow.viewport)();
        let (Some(at), Some(button)) = (place(), shown.clone()) else {
            return;
        };
        spawn(async move {
            // Measured once the page is laid out as it now is; busy until then.
            for _ in 0..20 {
                futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
                if let Ok(rect) = at.get_client_rect().await {
                    return (button.0)(Some([rect.origin.x, rect.origin.y, rect.size.width, rect.size.height]));
                }
            }
        });
    });
    let gone = button.clone();
    use_drop(move || {
        if let Some(button) = gone {
            (button.0)(None);
        }
    });
    if button.is_none() {
        return rsx! {};
    }
    rsx! {
        div {
            "data-system-paste": "",
            style: "flex:none; width:{SYSTEM_PASTE}px; height:{height}px;",
            onmounted: move |event: MountedEvent| place.set(Some(event.data())),
        }
    }
}

#[component]
fn Field() -> Element {
    let keyflow: Keyflow = use_context();
    let mut pasting = keyflow.pasting;
    // Kept if the sheet closes unasked (a stray key, a press beside it).
    let mut typed = keyflow.paste_draft;
    let mut field = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut bring = move || {
        let text = typed.peek().clone();
        if text.trim().is_empty() {
            // Nothing to bring in yet: it's still typed there.
            if let Some(field) = field.peek().clone() {
                spawn(async move {
                    let _ = field.set_focus(true).await;
                });
            }
            return;
        }
        pasting.set(false);
        typed.set(String::new());
        keyflow.paste(&text);
    };
    // 16 px on a phone, or Safari zooms the page to the field.
    let (height, font) = if keyflow.phone() { (TOUCH, 16) } else { (32.0, 13) };
    let button = format!("height:{height}px; padding:0 18px; border-radius:10px; font-size:14px; font-weight:600; cursor:pointer;");
    rsx! {
        div {
            "data-paste": "",
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:flex-start; justify-content:center; box-sizing:border-box; padding:max(8vh, env(safe-area-inset-top)) 16px 16px; background:rgba(0,0,0,0.55);",
            onclick: move |_| pasting.set(false),
            div {
                role: "dialog",
                aria_label: "Paste a chart",
                style: "width:100%; max-width:560px; max-height:100%; display:flex; flex-direction:column; gap:12px; box-sizing:border-box; padding:18px; border-radius:16px; background:#1D1E22; border:1px solid {RIM}; color:{INK};",
                onclick: move |event| event.stop_propagation(),
                div { style: "flex:none; min-height:{height}px; display:flex; align-items:center; justify-content:space-between; font-size:17px; font-weight:700;",
                    "Paste a chart"
                    SystemPaste { height }
                }
                textarea {
                    "data-paste-input": "",
                    aria_label: "A chord sheet or an iReal Pro link",
                    placeholder: "A chord sheet or an iReal Pro link",
                    spellcheck: "false",
                    autocomplete: "off",
                    value: "{typed}",
                    style: "flex:0 1 auto; width:100%; height:280px; min-height:60px; box-sizing:border-box; padding:10px 12px; border-radius:10px; border:1px solid {ACCENT}; outline:none; resize:none; background:#0D0E10; color:inherit; font:{font}px ui-monospace, monospace; white-space:pre; overflow:auto;",
                    onmounted: move |event: MountedEvent| async move {
                        field.set(Some(event.data()));
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| typed.set(event.value()),
                    // Its keys are its own, never the window's.
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        let held = event.modifiers();
                        match event.key().to_string().as_str() {
                            "Escape" => pasting.set(false),
                            "Enter" if held.ctrl() || held.meta() => bring(),
                            _ => {}
                        }
                    },
                }
                div { style: "flex:none; display:flex; justify-content:flex-end; gap:10px;",
                    button {
                        "data-paste-cancel": "",
                        style: "{button} border:1px solid {RIM}; background:transparent; color:{DIM};",
                        onclick: move |_| {
                            typed.set(String::new());
                            pasting.set(false);
                        },
                        "Cancel"
                    }
                    button {
                        "data-paste-import": "",
                        style: "{button} border:none; background:{ACCENT}; color:#ffffff;",
                        onclick: move |_| bring(),
                        "Import"
                    }
                }
            }
        }
    }
}
