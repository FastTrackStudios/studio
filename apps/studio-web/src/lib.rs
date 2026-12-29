//! The web shell every app of the family runs in a browser (docs/apps.md,
//! docs/web.md): the Launcher's pages read from Drive (or the made-up
//! library), Chart and Lyrics following where the set is playing, and each
//! tab set's pages behind a feature of its own.
//!
//! [`launch`] starts it as one [`Product`]: Studio (every page, `studio-web`'s
//! own binary), or one of the split apps (`apps/session` built for wasm32,
//! `apps/ignition`, `apps/signal`, built for the web), each a thin binary built with
//! only its own pages. The transition (docs/apps.md, "Where it stands"): the
//! shell moves into ui crates and an assembly per app, and the split apps'
//! dependency on this app goes, as `ignition → studio` does on the desktop.
//!
//! | feature | its pages | what it brings |
//! |---|---|---|
//! | `chart-pages` | Chart, Lyrics | notation-view (the engraver), lyrics-view |
//! | `session-pages` | Session, Mixer, Editor, FX | view-shell, timeline-view, mixer-view, Frame, web-canvas |
//! | `signal-pages` | Signal, Switches, Macros, Browser | signal-live-view, the rig's link |
//! | `lights-pages` | Ignition, Looks, FX, Rig, Realtime | the Lights pages and the stage's frame |
//! | `hub-pages` | FastTrackStudio's Home, a set's songs, lineup and Send, People | setlist-planner |

#![cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "natively only the tests run: the page is the browser's")
)]

mod address;
mod app;
mod browser;
mod demo;
mod device;
#[cfg(feature = "session-pages")]
mod elsewhere;
mod engine;
mod fixture;
mod fixture_show;
#[cfg(feature = "hub-pages")]
mod hub;
#[cfg(feature = "hub-pages")]
mod hub_mine;
#[cfg(feature = "hub-pages")]
mod hub_send;
mod library;
#[cfg(feature = "lights-pages")]
mod lights;
#[cfg(feature = "session-pages")]
mod listen;
mod opening;
mod players;
mod product;
#[cfg(feature = "session-pages")]
mod session_touched;
mod session_view;
mod set_editing;
#[cfg(feature = "chart-pages")]
mod sheet;
mod show;
#[cfg(feature = "signal-pages")]
mod signal;
mod split;
#[cfg(feature = "lights-pages")]
mod stage_link;
#[cfg(feature = "session-pages")]
mod strip;

pub use product::Product;

/// The page, as `product`: in a browser, mounted; natively, only said (the
/// tests run the modules themselves).
pub fn launch(product: Product) {
    product::set(product);
    // In a browser: the page. Spans go to the console (dioxus's logger).
    // A panic says why on the console before the page stops.
    #[cfg(target_arch = "wasm32")]
    {
        let name = product.package;
        let shown = product.name();
        std::panic::set_hook(Box::new(move |info| {
            web_sys::console::error_1(&format!("{name} panicked: {info}").into());
            // A panic leaves the splash up and says nothing on the page: show it.
            browser::show_panic(shown, &info.to_string());
        }));
        // Dioxus's own logger, but as shipped only what's wrong: it writes each
        // span into the browser's timeline, and taking in a long song has
        // hundreds of thousands (half of the time it took).
        if cfg!(not(debug_assertions)) {
            let _ = dioxus::logger::init(dioxus::logger::tracing::Level::WARN);
        }
        #[cfg(feature = "session-pages")]
        if listen::is_asked(&browser::address().0) {
            return dioxus::launch(listen::Page);
        }
        dioxus::launch(app::App);
    }
    // Natively there's no page: only its tests run.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _telemetry = telemetry::setup::init(product.package);
        eprintln!("{} is a page: `dx serve -p {}` (docs/web.md)", product.package, product.package);
    }
}
