//! Keyflow in a browser (`keyflow.fasttrackstudio.app`): the same window
//! as the desktop's, filling the page: what the visitor can see of it. A
//! phone's on-screen keyboard covers the foot of the page without resizing
//! it, so the window is made as tall as the *visual* viewport is (and
//! follows it), and the sheet over the chart stays above the keyboard.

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

#[component]
fn Page() -> Element {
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
    let place = visible().map_or_else(|| "top:0; height:100%;".to_owned(), |(height, top)| format!("top:{top}px; height:{height}px;"));
    let library = use_hook(keyflow_web_assembly::made_up);
    let opener = use_hook(|| Opener(std::rc::Rc::new(|entry| keyflow_web_assembly::live::live(entry))));
    rsx! {
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" }
        div { style: "position:fixed; left:0; width:100%; {place} overflow:clip; background:#0A0609; touch-action:manipulation;",
            KeyflowWindow { title: "Keyflow", library, open: None, saved: None, opener, size, ready: None }
        }
    }
}
