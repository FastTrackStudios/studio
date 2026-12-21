//! Keyflow in a browser (`keyflow.fasttrackstudio.app`): the same window
//! as the desktop's, filling the page, over the signed-in account's songs
//! (or the made-up charts, said to be examples, when nobody is signed in).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Keyflow, Opener};
use keyflow_pages::window::KeyflowWindow;
use keyflow_web_assembly::site::{Ready, Start};

/// The page's `main`.
pub fn main() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("keyflow panicked: {info}").into());
    }));
    dioxus::launch(Page);
}

/// The app is the site's `/`: a sign-in comes back to the callback the deploy names.
const SITE_BASE: &str = "";
/// Where a sign-in goes back to when its own address can't be read.
const HOME: &str = "/";

#[component]
fn Page() -> Element {
    let start = use_resource(|| keyflow_web_assembly::site::start(SITE_BASE, HOME));
    let said = |text: &str| {
        rsx! {
            div { "data-opening": "", role: "status", style: "position:fixed; inset:0; display:flex; align-items:center; justify-content:center; background:#0A0609; color:#9aa0aa; font:15px system-ui, sans-serif;", "{text}" }
        }
    };
    let ready: Option<Ready> = match &*start.read() {
        None => return said("Opening Keyflow…"),
        Some(Start::GoingBack) => return said("Signed in: going back…"),
        Some(Start::Ready(ready)) => Some(ready.clone()),
    };
    rsx! {
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" }
        if let Some(ready) = ready {
            Window { ready }
        }
    }
}

/// The window over `ready`'s charts, keeping the open chart's changes as `ready` says.
#[component]
fn Window(ready: Ready) -> Element {
    let opener = use_hook(|| Opener(Rc::new(|entry| keyflow_web_assembly::live::live(entry))));
    // The window's state, once it has told it: what keeping a chart needs.
    let mut state = use_signal(|| None::<Keyflow>);
    let keep: Rc<RefCell<Option<Rc<dyn Fn(OpenChart)>>>> = use_hook(Rc::default);
    let saved = use_callback({
        let keep = keep.clone();
        move |chart: OpenChart| {
            // Cloned out: keeping a chart may change the window's state, which tells us again.
            let keeping = keep.borrow().clone();
            if let Some(keeping) = keeping {
                keeping(chart);
            }
        }
    });
    // Leaving with changes not kept asks the browser to warn.
    let unsaved = use_hook(|| Rc::new(Cell::new(false)));
    use_hook({
        let unsaved = unsaved.clone();
        move || keyflow_web_assembly::leaving::warn_while(&unsaved)
    });
    use_effect({
        let unsaved = unsaved.clone();
        move || {
            if let Some(keyflow) = state() {
                unsaved.set(keyflow.saving.read().unsaved());
            }
        }
    });
    let told = {
        let keeps = ready.keeps.clone();
        move |keyflow: Keyflow| {
            *keep.borrow_mut() = Some((keeps.0)(keyflow));
            state.set(Some(keyflow));
        }
    };
    rsx! {
        div { style: "position:fixed; inset:0; overflow:hidden; background:#0A0609;",
            KeyflowWindow {
                title: "Keyflow",
                library: ready.library.clone(),
                open: None,
                saved,
                opener,
                supply: ready.supply.clone(),
                ready: told,
            }
        }
    }
}
