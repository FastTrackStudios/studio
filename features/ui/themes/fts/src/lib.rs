//! FastTrackStudio's theme pack, built into the app: the default look.
//!
//! The pack is the folder this crate sits in: `pack.styx` and the Frame
//! documents under `themes/console/`, read by people and by the theme
//! kit's loader alike. This crate only carries their text into the app, so
//! the default look is the pack's data and nothing written in code
//! (`theme::look::Look::read` does the reading).

/// The pack's manifest, `pack.styx`.
pub const MANIFEST: &str = include_str!("../pack.styx");

/// Every Frame document of the pack, by its path in the pack.
pub const FILES: &[(&str, &str)] = &[
    ("themes/console/arrange.frame", include_str!("../themes/console/arrange.frame")),
    ("themes/console/controls.frame", include_str!("../themes/console/controls.frame")),
    ("themes/console/editor.frame", include_str!("../themes/console/editor.frame")),
    ("themes/console/home.frame", include_str!("../themes/console/home.frame")),
    ("themes/console/notation.frame", include_str!("../themes/console/notation.frame")),
    ("themes/console/rack.frame", include_str!("../themes/console/rack.frame")),
    ("themes/console/rails.frame", include_str!("../themes/console/rails.frame")),
    ("themes/console/setlist.frame", include_str!("../themes/console/setlist.frame")),
    ("themes/console/strip.frame", include_str!("../themes/console/strip.frame")),
    ("themes/console/tcp.frame", include_str!("../themes/console/tcp.frame")),
    ("themes/console/tokens.frame", include_str!("../themes/console/tokens.frame")),
];

/// A phone's pages over the look's own: the same parts of the arrangement
/// with less around them.
pub const PHONE: (&str, &str) = ("themes/phone/arrange.frame", include_str!("../themes/phone/arrange.frame"));

/// The pack's folder in the source tree: what a development build reads it
/// from instead (`theme::look::Look::find`), so editing a file here redraws a
/// running window, no rebuild.
pub const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

/// The pack's name, as its manifest says.
pub const NAME: &str = "fts";

/// Its one theme, the default.
pub const THEME: &str = "console";
