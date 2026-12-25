//! Keyflow in a browser (`keyflow.fasttrackstudio.app`): the same window
//! as the desktop's, filling the page, over the signed-in account's songs
//! (or the made-up charts, said to be examples, when nobody is signed in).
//! It fills what the visitor can see of the page: a phone's on-screen
//! keyboard covers the foot of the page without resizing it, so the window
//! is made as tall as the *visual* viewport is (and follows it), and the
//! sheet over the chart stays above the keyboard.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use keyflow_pages::actions::SpaceId;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::handout::HandsOut;
use keyflow_pages::playback::Player;
use keyflow_pages::state::{Keyflow, Opener};
use keyflow_pages::supply::{Memory, Supply};
use keyflow_pages::window::KeyflowWindow;
use keyflow_web_assembly::site::{Ready, Start};

/// The page's `main`.
pub fn main() {
    keyflow_web_assembly::stopped::start_again();
    keyflow_web_assembly::place::name_editor();
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("keyflow panicked: {info}").into());
        keyflow_web_assembly::stopped::panicked();
    }));
    dioxus::launch(Page);
}

/// Tells the visual viewport's height and its offset from the page's top,
/// now and as it changes (the keyboard shown or hidden, the page zoomed).
const VISUAL_VIEWPORT: &str = "
    const tell = () => { const v = window.visualViewport; if (v) dioxus.send([v.height, v.offsetTop]); };
    if (window.visualViewport) {
        window.visualViewport.addEventListener('resize', tell);
        window.visualViewport.addEventListener('scroll', tell);
    }
    tell();
";

/// The app is on a domain of its own, at `/editor` (`/` is the landing page): a sign-in comes back to the callback the deploy names.
const SITE_BASE: &str = "";
/// Where a sign-in goes back to when its own address can't be read.
const HOME: &str = keyflow_web_assembly::place::EDITOR;

#[component]
fn Page() -> Element {
    use_hook(keyflow_web_assembly::offline::keep_page);
    let start = use_resource(|| keyflow_web_assembly::site::start(SITE_BASE, HOME));
    let said = |text: &str| {
        rsx! {
            div { "data-opening": "", role: "status", style: "position:fixed; inset:0; display:flex; align-items:center; justify-content:center; background:#0D0E10; color:#9aa0aa; font:15px system-ui, sans-serif;", "{text}" }
        }
    };
    let ready: Option<Ready> = match &*start.read() {
        None => return said("Opening Keyflow…"),
        Some(Start::GoingBack) => return said("Signed in: going back…"),
        Some(Start::Ready(ready)) => Some(Ready::clone(ready)),
    };
    rsx! {
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" }
        // Kept on a phone's Home Screen it opens with no browser round it, under the status bar.
        document::Meta { name: "apple-mobile-web-app-capable", content: "yes" }
        document::Meta { name: "mobile-web-app-capable", content: "yes" }
        document::Meta { name: "apple-mobile-web-app-status-bar-style", content: "black-translucent" }
        // Installed, or on a Home Screen, it opens on the app, with its own icon.
        document::Link { rel: "manifest", href: "/manifest.webmanifest" }
        document::Link { rel: "apple-touch-icon", href: "/icon-192.png" }
        if let Some(ready) = ready {
            Window { ready }
        }
    }
}

/// The window over `ready`'s charts, keeping the open chart's changes as `ready` says.
#[component]
fn Window(ready: Ready) -> Element {
    let mut visible = use_signal(|| None::<(f64, f64)>);
    use_future(move || async move {
        let mut eval = document::eval(VISUAL_VIEWPORT);
        while let Ok([height, top]) = eval.recv::<[f64; 2]>().await {
            if *visible.peek() != Some((height, top)) {
                visible.set(Some((height, top)));
            }
        }
    });
    // What it is before the first measure: the browser's inner size.
    let size = use_hook(|| {
        let window = web_sys::window()?;
        Some((window.inner_width().ok()?.as_f64()?, window.inner_height().ok()?.as_f64()?))
    });
    let place = visible().map_or_else(
        || "top:0; height:100%;".to_owned(),
        |(height, top)| format!("top:{top}px; height:{height}px;"),
    );
    // One of the account's songs is shared with whoever else has it open; any other chart is the page's alone.
    let rooms = ready.rooms.clone();
    let opener = use_hook(|| {
        Opener(Rc::new(move |entry, start| {
            match rooms.as_ref().and_then(|rooms| rooms.live(entry)) {
                Some(shared) => Ok(shared),
                None => keyflow_web_assembly::live::live(entry, start),
            }
        }))
    });
    // The piano: nothing of it is fetched or started until the first press of Play.
    let player = use_hook(|| Player(Rc::new(keyflow_web_assembly::playback::WebPiano::new(ready.media.clone()))));
    // The window's state, once it has told it: what keeping a chart needs.
    let mut state = use_signal(|| None::<Keyflow>);
    // The account's setlists, on Studio's own pages.
    let refused = use_callback(move |why: String| {
        let said = state.peek().as_ref().map(|keyflow| keyflow.said);
        if let Some(mut said) = said {
            said.set(Some(why));
        }
    });
    let looked = use_memo(move || state().is_some_and(|keyflow| keyflow.space() == SpaceId::Setlists));
    let today = use_hook(keyflow_web_assembly::sets::today);
    let sets = keyflow_web_assembly::sets::use_setlists(
        ready.sets.clone(),
        ready.sign_in.clone(),
        ready.own.clone(),
        looked.into(),
        today,
        refused,
    );
    // Printing and saving a file are the browser's.
    let supply = use_hook(|| Supply {
        sets: Some(sets),
        hand_out: Some(HandsOut(Rc::new(keyflow_web_assembly::paper::Browser))),
        memory: Some(Memory(if ready.rooms.as_ref().is_some_and(|rooms| rooms.is_guests()) {
            Rc::new(keyflow_web_assembly::memory::Visiting)
        } else {
            Rc::new(keyflow_web_assembly::memory::Browser)
        })),
        new_first: keyflow_web_assembly::place::takes_new(),
        ..ready.supply.clone()
    });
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
                unsaved.set(keyflow.unsaved());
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
        div { style: "position:fixed; left:0; width:100%; {place} overflow:clip; background:#0D0E10; touch-action:manipulation;",
            KeyflowWindow {
                title: "Keyflow",
                library: ready.library.clone(),
                open: None,
                saved,
                opener,
                player,
                supply: supply.clone(),
                size,
                ready: told,
            }
        }
    }
}
