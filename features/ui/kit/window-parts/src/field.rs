//! Where a person types.

use dioxus::prelude::*;

/// A line of text. While it's typed in, no key is the window's; Enter is
/// `onenter`'s, the keyboard going elsewhere `onleave`'s, and Escape goes on to what the field is in.
#[component]
pub fn Field(
    #[props(into)] value: String,
    #[props(into, default)] placeholder: String,
    /// Takes the keyboard as it appears.
    #[props(default)]
    first: bool,
    oninput: EventHandler<String>,
    onenter: Option<EventHandler<()>>,
    onleave: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes, extends = input)] attributes: Vec<Attribute>,
) -> Element {
    let mut typing = use_signal(|| None::<keyboard_focus::Claim>);
    rsx! {
        input {
            class: "fts-w-field",
            r#type: "text",
            value,
            placeholder,
            onmounted: move |event| async move {
                if first {
                    let _ = event.data().set_focus(true).await;
                }
            },
            onfocusin: move |_| typing.set(Some(keyboard_focus::claim())),
            onfocusout: move |_| {
                typing.set(None);
                if let Some(onleave) = onleave {
                    onleave.call(());
                }
            },
            onkeydown: move |event| match event.key().to_string().as_str() {
                "Escape" => {}
                "Enter" => {
                    event.stop_propagation();
                    if let Some(onenter) = onenter {
                        onenter.call(());
                    }
                }
                _ => event.stop_propagation(),
            },
            onkeyup: move |event| event.stop_propagation(),
            oninput: move |event| oninput.call(event.value()),
            ..attributes,
        }
    }
}
