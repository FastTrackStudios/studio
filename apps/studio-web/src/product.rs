//! Which app of the family this page is (docs/apps.md): its pill's sets
//! (`launcher_model::navigation::App`), its name, and where it is served.

use std::sync::OnceLock;

use launcher_model::device_mode::Mode;
use launcher_model::navigation::App;

use crate::engine::Hears;

/// One app of the family on the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Product {
    /// Its pill's sets, its Overview, its view.
    pub app: App,
    /// Where it's served: its `Dioxus.toml`'s `base_path`, with its `/` (`/studio`),
    /// or empty when it has a domain to itself (Session, Ignition, Signal).
    pub base: &'static str,
    /// Its package, as panics and telemetry name it.
    pub package: &'static str,
}

impl Product {
    /// Studio: every set, served at `/studio/`.
    pub const STUDIO: Product = Product {
        app: App::Studio,
        base: "/studio",
        package: "studio-web",
    };

    /// Its name, as its brand shows it ("Opening Ignition…").
    pub fn name(self) -> &'static str {
        self.app.name()
    }

    /// Its own look: the tokens the shell draws from, as a stylesheet (empty
    /// for Studio, which keeps the shell's). The same palette the desktop and
    /// iOS apps get from the Launcher (`launcher_view::theme`).
    pub fn theme_css(self) -> String {
        launcher_view::theme::css(self.app)
    }

    /// Whether it may play the set's tracks (Synced, Follow, Full): Studio
    /// and Session (docs/apps.md).
    pub fn plays_tracks(self) -> bool {
        matches!(self.app, App::Studio | App::Session)
    }

    /// What of a set's songs it plays: every track in Session, the song as its
    /// set has it beside Signal's rig, and each song's reference in
    /// FastTrackStudio (gig prep: with the chart and lyrics) and Ignition,
    /// which plays its show to it (docs/apps.md).
    pub fn hears(self) -> Hears {
        match self.app {
            App::Signal => Hears::AsTheSetSays,
            _ if self.plays_tracks() => Hears::Tracks,
            _ => Hears::References,
        }
    }

    /// The mode the page opens in, when `asked` for one or not. Ignition and
    /// Signal are heard from the first Play, as on a computer; elsewhere a
    /// page opens hearing nothing: listening is a choice.
    pub fn mode(self, asked: Option<Mode>) -> Mode {
        let mode = asked.unwrap_or(match self.app {
            App::Ignition | App::Signal => Mode::Synced,
            _ => Mode::Control,
        });
        match mode {
            Mode::Synced => mode,
            _ if self.plays_tracks() => mode,
            _ => Mode::Control,
        }
    }
}

// layout:allow(static) which app this page is, set once by its `main` before the page mounts
static PRODUCT: OnceLock<Product> = OnceLock::new();

/// This page is `product` from now on. Set once: a later call keeps the first.
pub fn set(product: Product) {
    let _ = PRODUCT.set(product); // Once, from `main`: nothing has read it yet.
}

/// Which app this page is; Studio unless told.
pub fn get() -> Product {
    PRODUCT.get().copied().unwrap_or(Product::STUDIO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_and_ignition_have_their_own_themes_and_studio_and_signal_keep_the_shells() {
        let as_app = |app| Product { app, ..Product::STUDIO };
        assert!(as_app(App::Studio).theme_css().is_empty());
        // Signal keeps old Signal's own colours: no tint (owner, 2026-12-12).
        assert!(as_app(App::Signal).theme_css().is_empty());
        let themes = [App::Session, App::Ignition].map(|app| as_app(app).theme_css());
        assert!(themes.iter().all(|css| css.contains("--accent:")));
        assert!(themes[0] != themes[1]);
    }

    #[test]
    fn only_studio_and_session_play_tracks() {
        let as_app = |app| Product { app, ..Product::STUDIO };
        assert!(as_app(App::Studio).plays_tracks() && as_app(App::Session).plays_tracks());
        assert!(!as_app(App::Ignition).plays_tracks() && !as_app(App::Signal).plays_tracks());
        assert!(!as_app(App::FastTrackStudio).plays_tracks());
    }

    #[test]
    fn signal_and_ignition_open_heard_and_each_plays_its_part_of_the_song() {
        let as_app = |app| Product { app, ..Product::STUDIO };
        assert_eq!(as_app(App::Signal).hears(), Hears::AsTheSetSays);
        assert_eq!([App::Studio, App::Session].map(|app| as_app(app).hears()), [Hears::Tracks; 2]);
        assert_eq!(
            [App::Ignition, App::FastTrackStudio].map(|app| as_app(app).hears()),
            [Hears::References; 2]
        );
        for app in [App::Ignition, App::Signal] {
            assert_eq!(as_app(app).mode(None), Mode::Synced);
            assert_eq!(as_app(app).mode(Some(Mode::Control)), Mode::Control, "asked for silence");
            assert_eq!(as_app(app).mode(Some(Mode::Full)), Mode::Control, "Session's only");
        }
        assert_eq!(
            [App::Session, App::FastTrackStudio].map(|app| as_app(app).mode(None)),
            [Mode::Control; 2]
        );
        assert_eq!(as_app(App::Session).mode(Some(Mode::Full)), Mode::Full);
    }
}
