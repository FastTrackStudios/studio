//! The page's chunks: what a listener never opens is not in the page's
//! first download. With the `split` feature (`just bundle-web`, `dx bundle
//! --wasm-split`) each tab set below is its own `.wasm`, fetched the first
//! time one of its tabs opens:
//!
//! | Chunk | Its tabs | What it holds |
//! |---|---|---|
//! | `session` | Session, Mixer, Editor, FX | the desktop's arrangement and mixer (view-shell, timeline-view, mixer-view, Frame, web-canvas) |
//! | `signal` | Signal, Switches, Macros, Browser | Signal's pages (signal-live-view) and the rig's link |
//! | `ignition` | Ignition, Looks, Macros, … (`Tab::is_lights`) | the Lights pages, the desk and busk, the stage |
//!
//! The first download keeps the shell, Home, Overview, Teams, Chart,
//! Lyrics and Drive's client. The audio engine (`engine/`) and Signal's
//! rig (`signal/signal_web.wasm`) were already their own files, fetched
//! only in a mode that hears and on Load.
//!
//! **A boundary** is a component reached only through [`Chunk`]: wasm-split
//! moves into a chunk every function reachable from that chunk's entry and
//! from nowhere else. Code a chunk shares with the first download stays in
//! it; code two chunks share goes to a shared chunk fetched with either.
//! So the rule for a tab set's code: render it only from its chunk's entry
//! here (never name its components from `app.rs`), and keep its crates out
//! of what Home, Chart and Lyrics call.
//!
//! Without `split` (`dx serve`, the native tests) each entry is a plain
//! call: the same page in one file.

use dioxus::prelude::*;

/// A tab set's page, from its own chunk.
#[derive(Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Chunk {
    #[cfg(feature = "session-pages")]
    Session(crate::session_view::SessionViewsProps),
    #[cfg(feature = "signal-pages")]
    Signal(crate::signal::SignalTabProps),
    #[cfg(feature = "lights-pages")]
    Ignition(crate::lights::LightsTabProps),
}

#[cfg(feature = "split")]
impl Chunk {
    /// The chunk's name, as the page's root says it once loaded (`data-chunk-<name>`).
    pub fn name(&self) -> &'static str {
        match self {
            #[cfg(feature = "session-pages")]
            Chunk::Session(_) => "session",
            #[cfg(feature = "signal-pages")]
            Chunk::Signal(_) => "signal",
            #[cfg(feature = "lights-pages")]
            Chunk::Ignition(_) => "ignition",
        }
    }
}

// Each entry: the chunk's page, as an element (its component mounted, its
// hooks its own). These are what wasm-split moves out. Each marks its
// chunk first, which also keeps the three bodies unlike any other function:
// LLVM merges identical functions, and an entry merged with a closure the
// first download calls would pull its whole chunk back in.
#[cfg(feature = "session-pages")]
fn session_entry(props: crate::session_view::SessionViewsProps) -> Element {
    mark("session");
    let crate::session_view::SessionViewsProps {
        tab,
        project,
        song,
        played,
        touch,
        there,
        line,
    } = props;
    rsx! { crate::session_view::SessionViews { tab, project, song, played, touch, there, line } }
}

#[cfg(feature = "signal-pages")]
fn signal_entry(props: crate::signal::SignalTabProps) -> Element {
    mark("signal");
    let crate::signal::SignalTabProps {
        tab,
        library,
        door,
        whole,
        of_song,
    } = props;
    rsx! { crate::signal::SignalTab { tab, library, door, whole, of_song } }
}

#[cfg(feature = "lights-pages")]
fn ignition_entry(props: crate::lights::LightsTabProps) -> Element {
    mark("ignition");
    let crate::lights::LightsTabProps {
        tab,
        library,
        seconds,
        at,
        playing,
        progress,
        folder,
        project,
        on_seek,
        arranged,
        on_open,
    } = props;
    rsx! { crate::lights::LightsTab { tab, library, seconds, at, playing, progress, folder, project, on_seek, arranged, on_open } }
}

/// `chunk`'s page: fetched first when it's split and not yet here.
#[component]
pub fn Split(chunk: Chunk) -> Element {
    #[cfg(feature = "split")]
    {
        split::show(chunk)
    }
    #[cfg(not(feature = "split"))]
    {
        match chunk {
            #[cfg(feature = "session-pages")]
            Chunk::Session(props) => session_entry(props),
            #[cfg(feature = "signal-pages")]
            Chunk::Signal(props) => signal_entry(props),
            #[cfg(feature = "lights-pages")]
            Chunk::Ignition(props) => ignition_entry(props),
        }
    }
}

/// `data-chunk-<name>` on the page's root once a chunk is here, for whoever looks.
fn mark(name: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(root) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
    {
        let _ = root.set_attribute(&format!("data-chunk-{name}"), "");
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = name;
}

#[cfg(feature = "split")]
mod split {
    //! The loaders: one per chunk, its module named for the chunk.

    use dioxus::prelude::*;
    use dioxus::wasm_split;

    use super::{Chunk, ignition_entry, session_entry, signal_entry};
    use crate::lights::LightsTabProps;
    use crate::session_view::SessionViewsProps;
    use crate::signal::SignalTabProps;

    static SESSION: wasm_split::LazyLoader<SessionViewsProps, Element> =
        wasm_split::lazy_loader!(extern "session" fn session_entry(props: SessionViewsProps) -> Element);
    static SIGNAL: wasm_split::LazyLoader<SignalTabProps, Element> =
        wasm_split::lazy_loader!(extern "signal" fn signal_entry(props: SignalTabProps) -> Element);
    static IGNITION: wasm_split::LazyLoader<LightsTabProps, Element> =
        wasm_split::lazy_loader!(extern "ignition" fn ignition_entry(props: LightsTabProps) -> Element);

    pub fn show(chunk: Chunk) -> Element {
        let name = chunk.name();
        let loaded = use_resource(move || async move {
            match name {
                "session" => SESSION.load().await,
                "signal" => SIGNAL.load().await,
                _ => IGNITION.load().await,
            }
        });
        let state = *loaded.read();
        match state {
            None => rsx! {
                div { "data-chunk-loading": name, style: "position:absolute; inset:0; display:flex; align-items:center; justify-content:center; color:#9aa0aa; font:14px system-ui, sans-serif;", "Loading…" }
            },
            Some(false) => rsx! {
                div { "data-chunk-failed": name, style: "position:absolute; inset:0; display:flex; align-items:center; justify-content:center; color:#dfe2e8; font:14px system-ui, sans-serif;", "This page didn't load: check the connection and open it again." }
            },
            Some(true) => {
                let shown = match chunk {
                    Chunk::Session(props) => SESSION.call(props),
                    Chunk::Signal(props) => SIGNAL.call(props),
                    Chunk::Ignition(props) => IGNITION.call(props),
                };
                shown.unwrap_or_else(|_| rsx! { div { "data-chunk-failed": name } })
            }
        }
    }
}
