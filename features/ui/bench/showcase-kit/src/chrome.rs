//! What a showcase draws around a window: a title bar (who, which theme,
//! which screenset), the caption of what they're doing, a badge when a step
//! went behind the UI's back (`via action`), and a red line when a step
//! failed. And the look: a theme by name.
//!
//! A [`Look`] names a theme pack and one of its themes: [`load`] reads it
//! as the views' look (`theme::look::Look`), FTS's from the tree, the
//! others from the themes folder ([`themes_folder`]: `just themes` puts
//! them there). Its own colours are the showcase frame's (the title bar
//! and backdrop that tell clients apart), not the views'.

use dioxus::prelude::*;

/// What the frame says now. Set by the runner every frame; only a change re-renders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Caption {
    pub who: String,
    pub theme: String,
    pub screenset: String,
    /// The step under way, in words.
    pub doing: Option<String>,
    pub via_action: bool,
    /// The last step that failed, and why.
    pub failed: Option<String>,
    /// Steps done behind the UI's back so far.
    pub via_count: usize,
    /// The modifier keys held now ("Ctrl+Shift"), shown as a key badge.
    pub held: Option<String>,
}

/// A theme, as far as the showcase can show it today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub name: &'static str,
    pub title: &'static str,
    /// The theme pack (`fts`, `ableton`, `protools`) and its theme.
    pub pack: &'static str,
    pub theme: &'static str,
    /// The title bar and the pointer.
    pub accent: (u8, u8, u8),
    pub bar: &'static str,
    pub backdrop: &'static str,
}

/// Every look by name, each a pack's theme.
pub const LOOKS: &[Look] = &[
    Look {
        name: "studio",
        title: "Studio",
        pack: "fts",
        theme: "console",
        accent: (70, 185, 254),
        bar: "#11202b",
        backdrop: "#09090b",
    },
    Look {
        name: "ableton",
        title: "Ableton dark",
        pack: "ableton",
        theme: "ableton-dark",
        accent: (255, 166, 0),
        bar: "#3a3a3a",
        backdrop: "#2b2b2b",
    },
    Look {
        name: "ableton-light",
        title: "Ableton light",
        pack: "ableton",
        theme: "ableton-light",
        accent: (255, 166, 0),
        bar: "#8d8d8d",
        backdrop: "#7f7f7f",
    },
    Look {
        name: "pro-tools",
        title: "Pro Tools dark",
        pack: "protools",
        theme: "protools-dark",
        accent: (120, 220, 120),
        bar: "#1d2230",
        backdrop: "#151924",
    },
    Look {
        name: "pro-tools-classic",
        title: "Pro Tools classic",
        pack: "protools",
        theme: "protools-classic",
        accent: (120, 220, 120),
        bar: "#505050",
        backdrop: "#464646",
    },
];

/// Where the outside packs are: `STUDIO_THEMES`, else the data folder's
/// `studio/Themes` (where `just themes` puts them).
pub fn themes_folder() -> Option<std::path::PathBuf> {
    if let Some(folder) = std::env::var_os("STUDIO_THEMES") {
        return Some(folder.into());
    }
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/studio/Themes")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home.join(".local/share"), std::path::PathBuf::from)
            .join("studio/Themes")
    })
}

/// `look`'s theme read from its pack, as the views' look; why not, when
/// its pack isn't in `themes` (or won't read). Never another look under
/// its name.
pub fn load(look: &Look, themes: Option<&std::path::Path>) -> Result<std::sync::Arc<theme::Look>, String> {
    theme::Look::find(themes, look.pack, Some(look.theme))
        .map_err(|why| format!("skipped: the {} pack isn't here ({why}); `just themes` fetches it", look.pack))
}

/// The look named `name`, or none.
pub fn look(name: &str) -> Option<Look> {
    LOOKS.iter().copied().find(|look| look.name.eq_ignore_ascii_case(name))
}

/// The title bar's height, pixels.
pub const BAR: f32 = 26.0;

/// A window in its showcase frame. Reads the [`Caption`] signal from context.
#[component]
pub fn Framed(look: Look, children: Element) -> Element {
    let caption: Signal<Caption> = use_context();
    let caption = caption();
    let (r, g, b) = look.accent;
    let accent = format!("rgb({r},{g},{b})");
    let backdrop = look.backdrop;
    rsx! {
        style { ".showcase-body > div {{ background: {backdrop} !important; }}" }
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:{backdrop}; font-family:sans-serif;",
            div {
                "data-showcase": "bar",
                style: "flex:0 0 {BAR}px; display:flex; align-items:center; gap:10px; padding:0 10px; background:{look.bar}; \
                        border-bottom:2px solid {accent}; color:#e4e4e7; font-size:13px; overflow:hidden; white-space:nowrap;",
                span { style: "color:{accent}; font-weight:bold;", "{caption.who}" }
                span { style: "color:#a1a1aa;", "{look.title} · {caption.screenset}" }
                if let Some(doing) = &caption.doing {
                    span { "data-showcase": "doing", style: "color:#fafafa;", "▸ {doing}" }
                }
                if let Some(held) = &caption.held {
                    span {
                        "data-showcase": "held",
                        style: "background:#e4e4e7; color:#18181b; padding:1px 6px; border-radius:3px; font-size:11px; \
                                font-weight:bold; border-bottom:2px solid #71717a;",
                        "{held}"
                    }
                }
                if caption.via_action {
                    span {
                        "data-showcase": "via-action",
                        style: "background:#b45309; color:white; padding:1px 6px; border-radius:3px; font-size:11px;",
                        "via action"
                    }
                }
                if let Some(failed) = &caption.failed {
                    span { "data-showcase": "failed", style: "color:#f87171;", "× {failed}" }
                }
                if caption.via_count > 0 {
                    span { style: "margin-left:auto; color:#fbbf24; font-size:11px;", "{caption.via_count} via action" }
                }
            }
            div { class: "showcase-body", style: "position:relative; flex:1 1 0; min-height:0; overflow:hidden;", {children} }
        }
    }
}
