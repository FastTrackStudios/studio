//! `keyflow`: the charts (`app.rs` says what it does on a desktop). In a
//! browser (`keyflow.fasttrackstudio.app`, `just web-app-keyflow`) the same
//! screens over the web assembly's host.

#[cfg(not(target_arch = "wasm32"))]
mod app;
#[cfg(target_os = "ios")]
mod ios_scene;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    dioxus::launch(web::Page);
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::rc::Rc;

    use dioxus::prelude::*;
    use keyflow_pages::{HostRef, KeyflowApp};

    /// The page's width before it's measured: a desktop's.
    const FIRST_WIDTH: f64 = 1280.0;

    /// Keyflow filling the page, at the page's width.
    #[component]
    pub fn Page() -> Element {
        let host = use_hook(|| HostRef(Rc::new(keyflow_web_assembly::Web::default())));
        let mut width = use_signal(|| FIRST_WIDTH);
        rsx! {
            div {
                style: "position: fixed; inset: 0;",
                onresize: move |event| {
                    if let Ok(size) = event.get_content_box_size() {
                        width.set(size.width);
                    }
                },
                KeyflowApp { host, width: width() }
            }
        }
    }
}
