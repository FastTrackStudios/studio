//! Keyflow in a browser (`keyflow.fasttrackstudio.app`): the same window
//! as the desktop's, filling the page.

use dioxus::prelude::*;
use keyflow_pages::state::Opener;
use keyflow_pages::window::KeyflowWindow;

/// The page's `main`.
pub fn main() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("keyflow panicked: {info}").into());
    }));
    dioxus::launch(Page);
}

#[component]
fn Page() -> Element {
    let library = use_hook(keyflow_web_assembly::made_up);
    let opener = use_hook(|| Opener(std::rc::Rc::new(|entry| keyflow_web_assembly::live::live(entry))));
    rsx! {
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" }
        div { style: "position:fixed; inset:0; overflow:hidden; background:#0A0609;",
            KeyflowWindow { title: "Keyflow", library, open: None, saved: None, opener, ready: None }
        }
    }
}
