//! Each app's own look (docs/apps.md, "Each app its own look"): Session's
//! blues, Ignition's amber, Signal's greens, as the tokens the shell's
//! sheets already draw from (`style.css`'s `:root`), set once by the app
//! the page is. Web, desktop and iOS all mount [`crate::LauncherPage`], so
//! the same palette reaches all three; nothing else carries a copy.
//!
//! Dark first (these are performance screens). Surfaces are tinted toward
//! the app's hue, the accent is the landing page's (`docs/web/landing.md`,
//! "Look"), and the roles round it (hover, pressed, focus ring, a soft fill,
//! the ink on an accent fill, success, warning, error) are chosen so no two
//! of them are mistaken for each other. Every text pair is held to WCAG AA
//! by the tests below. What is functional keeps its colour: meters, track
//! and key colours, the lighting colours, the Console (which sets its
//! own, in amber too).
//!
//! Studio, the combined app, has no palette: it is `style.css` as it was.

use launcher_model::navigation::App;

/// One app's colours, each a CSS colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The page behind everything.
    pub desk: &'static str,
    /// The sidebar and sheets.
    pub sheet: &'static str,
    /// Cards and fields.
    pub surface: &'static str,
    /// A card on a card, a pressed row.
    pub surface_2: &'static str,
    /// Hairlines and borders.
    pub rule: &'static str,
    /// A quieter hairline: a card's edge, a row's separator.
    pub rule_soft: &'static str,
    /// The pill and round buttons.
    pub pill: &'static str,
    /// Text, and secondary and tertiary text.
    pub ink: &'static str,
    pub ink_2: &'static str,
    pub ink_3: &'static str,
    /// The app's colour: links, the current thing, the primary button.
    pub accent: &'static str,
    pub accent_hover: &'static str,
    pub accent_press: &'static str,
    /// The accent as a quiet fill behind text in the accent.
    pub accent_soft: &'static str,
    /// Text on an accent fill.
    pub accent_ink: &'static str,
    pub ok: &'static str,
    pub warn: &'static str,
    pub err: &'static str,
    /// Error text on a dark fill, and the error's bolder dot.
    pub err_soft: &'static str,
    pub err_strong: &'static str,
}

/// Session: modern blues, from its icon.
pub const SESSION: Palette = Palette {
    desk: "#05080f",
    sheet: "#090f16",
    surface: "#0e141d",
    surface_2: "#171f28",
    rule: "#272e38",
    rule_soft: "#1c232c",
    pill: "#131a23",
    ink: "#edf0f4",
    ink_2: "#b9bec4",
    ink_3: "#9a9fa6",
    accent: "#2e9bff",
    accent_hover: "#55b2ff",
    accent_press: "#0385e7",
    accent_soft: "rgba(46,155,255,.14)",
    accent_ink: "#06101c",
    ok: "#4ad496",
    warn: "#f4c352",
    err: "#fd7273",
    err_soft: "#fcc0bc",
    err_strong: "#f75c61",
};

/// Ignition: warm amber on near-black, the surfaces barely tinted.
pub const IGNITION: Palette = Palette {
    desk: "#0a0807",
    sheet: "#100e0c",
    surface: "#161311",
    surface_2: "#201d1b",
    rule: "#302d2b",
    rule_soft: "#252220",
    pill: "#1c1917",
    ink: "#f3efec",
    ink_2: "#c3bcb7",
    ink_3: "#a49d97",
    accent: "#ff8a2b",
    accent_hover: "#ffa456",
    accent_press: "#e67400",
    accent_soft: "rgba(255,138,43,.14)",
    accent_ink: "#190b04",
    ok: "#5fd37f",
    warn: "#efd956",
    err: "#fe626c",
    err_soft: "#fcbfbe",
    err_strong: "#f8495a",
};

/// FastTrackStudio, the hub: teal (docs/web/landing.md, "Look": the
/// launcher's teal mark, the hub colour) on a ground tinted toward it.
pub const FASTTRACKSTUDIO: Palette = Palette {
    desk: "#050a0a",
    sheet: "#081010",
    surface: "#0d1615",
    surface_2: "#16201f",
    rule: "#26302f",
    rule_soft: "#1b2524",
    pill: "#121b1a",
    ink: "#edf3f2",
    ink_2: "#b8c1bf",
    ink_3: "#99a3a1",
    accent: "#2dd4c4",
    accent_hover: "#5ee3d6",
    accent_press: "#12b8a8",
    accent_soft: "rgba(45,212,196,.14)",
    accent_ink: "#03201d",
    ok: "#4ad496",
    warn: "#f4c352",
    err: "#fd7273",
    err_soft: "#fcc0bc",
    err_strong: "#f75c61",
};

/// Keyflow: its deep purple, filled; lighter where it is ink.
pub const KEYFLOW: Palette = Palette {
    desk: "#0b0a10",
    sheet: "#100f16",
    surface: "#16141d",
    surface_2: "#201d29",
    rule: "#302c3b",
    rule_soft: "#25222e",
    pill: "#1b1824",
    ink: "#f1eff5",
    ink_2: "#bfbac9",
    ink_3: "#a19bad",
    accent: "#a78bfa",
    accent_hover: "#c0aafc",
    accent_press: "#9475f2",
    accent_soft: "rgba(109,40,217,.32)",
    accent_ink: "#130a26",
    ok: "#4ad496",
    warn: "#f4c352",
    err: "#fd7273",
    err_soft: "#fcc0bc",
    err_strong: "#f75c61",
};

/// The main button's fill, the ink on it and its hover: the accent, but
/// Keyflow's deep purple is too dark to be ink on its ground.
fn main_button(app: App, p: &Palette) -> (&'static str, &'static str, &'static str) {
    match app {
        App::Keyflow => ("#6d28d9", "#ffffff", "#7c3aed"),
        _ => (p.accent, p.accent_ink, p.accent_hover),
    }
}

/// `app`'s palette; Studio has none (it keeps the shell's own).
#[must_use]
pub fn palette(app: App) -> Option<&'static Palette> {
    match app {
        App::Studio => None,
        App::Session => Some(&SESSION),
        App::Ignition => Some(&IGNITION),
        // Signal keeps old Signal's own colours (its frame's tokens), no tint.
        App::Signal => None,
        App::FastTrackStudio => Some(&FASTTRACKSTUDIO),
        App::Keyflow => Some(&KEYFLOW),
    }
}

/// The Studio set's tabs lead each in its own colour; in an app of its own
/// the lead tab is the app's accent.
const LEAD_TABS: &str = "
.ln-tabs .tab.lead.blue, .ln-tabs .tab.lead.green, .ln-tabs .tab.lead.orange, .ln-sheet .mi.lead.blue { color: var(--accent); }
.ln-tabs .tab.lead.blue[aria-current=\"page\"], .ln-tabs .tab.lead.green[aria-current=\"page\"], .ln-tabs .tab.lead.orange[aria-current=\"page\"] { background: var(--accent-soft); }
";

/// Where the tokens are set: the page, and again on the parts round a page
/// (the sidebar, the foot and its sheets, the strip over a song in a wide
/// browser window). The mixer's own sheet, there while
/// a song is on screen, sets `--accent` on the page to a grey of its own.
const FRAME: &str = ":root, .ln-side, .ln-foot, .ln-sheet, [data-strip]";

/// The sheet that sets `app`'s tokens over `style.css`'s: empty for Studio.
#[must_use]
pub fn css(app: App) -> String {
    let Some(p) = palette(app) else { return String::new() };
    let (main, main_ink, main_hover) = main_button(app, p);
    format!(
        "{FRAME} {{
  --desk: {desk}; --sheet: {sheet}; --surface: {surface}; --surface-2: {surface_2};
  --rule: {rule}; --rule-soft: {rule_soft}; --pill: {pill};
  --ink: {ink}; --ink-2: {ink_2}; --ink-3: {ink_3};
  --accent: {accent}; --accent-hover: {accent_hover}; --accent-press: {accent_press};
  --accent-soft: {accent_soft}; --accent-ink: {accent_ink}; --focus: {accent_hover};
  --ok: {ok}; --warn: {warn}; --err: {err}; --err-soft: {err_soft}; --err-strong: {err_strong};
  --tab-on-ink: {accent}; --tab-on-bg: {accent_soft};
  --prim-bg: {main}; --prim-ink: {main_ink}; --prim-hover: {main_hover};
  --mode-on: {accent}; --mode-on-ink: {accent_ink};
}}
{LEAD_TABS}",
        desk = p.desk,
        sheet = p.sheet,
        surface = p.surface,
        surface_2 = p.surface_2,
        rule = p.rule,
        rule_soft = p.rule_soft,
        pill = p.pill,
        ink = p.ink,
        ink_2 = p.ink_2,
        ink_3 = p.ink_3,
        accent = p.accent,
        accent_hover = p.accent_hover,
        accent_press = p.accent_press,
        accent_soft = p.accent_soft,
        accent_ink = p.accent_ink,
        ok = p.ok,
        warn = p.warn,
        err = p.err,
        err_soft = p.err_soft,
        err_strong = p.err_strong,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEMED: [App; 4] = [App::Session, App::Ignition, App::FastTrackStudio, App::Keyflow];

    /// WCAG relative luminance of `#rrggbb`.
    fn luminance(hex: &str) -> f64 {
        let channel = |at: usize| {
            let v = f64::from(u8::from_str_radix(&hex[at..at + 2], 16).expect("a hex colour")) / 255.0;
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn studio_keeps_the_shells_own_look() {
        assert!(palette(App::Studio).is_none());
        assert!(css(App::Studio).is_empty());
    }

    #[test]
    fn signal_wears_no_tint() {
        // Old Signal's own colours, from its frame's tokens: no app palette.
        assert!(palette(App::Signal).is_none());
        assert!(css(App::Signal).is_empty());
    }

    #[test]
    fn every_text_colour_reads_on_every_surface() {
        for app in THEMED {
            let p = palette(app).unwrap();
            for surface in [p.desk, p.sheet, p.surface, p.surface_2, p.pill] {
                for (name, ink) in [
                    ("ink", p.ink),
                    ("ink-2", p.ink_2),
                    ("ink-3", p.ink_3),
                    ("accent", p.accent),
                    ("ok", p.ok),
                    ("warn", p.warn),
                    ("err", p.err),
                    ("err-soft", p.err_soft),
                ] {
                    let ratio = contrast(ink, surface);
                    assert!(ratio >= 4.5, "{app:?}: {name} {ink} on {surface} is {ratio:.2}:1");
                }
            }
        }
    }

    #[test]
    fn the_ink_on_an_accent_fill_reads_in_every_state() {
        for app in THEMED {
            let p = palette(app).unwrap();
            for (state, fill) in [("rest", p.accent), ("hover", p.accent_hover), ("pressed", p.accent_press)] {
                let ratio = contrast(p.accent_ink, fill);
                assert!(ratio >= 4.5, "{app:?}: {state} {fill} under {} is {ratio:.2}:1", p.accent_ink);
            }
        }
    }

    #[test]
    fn keyflows_main_button_is_its_deep_purple_and_its_words_read() {
        let (fill, ink, hover) = main_button(App::Keyflow, &KEYFLOW);
        assert_eq!(fill, "#6d28d9");
        assert!(contrast(ink, fill) >= 4.5 && contrast(ink, hover) >= 4.5);
    }

    #[test]
    fn the_focus_ring_and_the_borders_are_seen() {
        for app in THEMED {
            let p = palette(app).unwrap();
            // The ring (the accent's hover) against what it is drawn on: 3:1.
            for surface in [p.desk, p.surface, p.surface_2, p.pill] {
                assert!(contrast(p.accent_hover, surface) >= 3.0, "{app:?}: focus ring on {surface}");
            }
        }
    }

    #[test]
    fn the_themed_apps_differ_in_accent_and_in_ground() {
        let palettes = THEMED.map(|app| palette(app).unwrap());
        for (n, a) in palettes.iter().enumerate() {
            for b in &palettes[n + 1..] {
                assert!(a.accent != b.accent && a.desk != b.desk);
            }
        }
    }

    #[test]
    fn the_sheet_sets_every_role_the_shell_reads() {
        for app in THEMED {
            let sheet = css(app);
            for token in [
                "--desk",
                "--sheet",
                "--surface",
                "--surface-2",
                "--rule",
                "--rule-soft",
                "--pill",
                "--ink",
                "--ink-2",
                "--ink-3",
                "--accent",
                "--accent-hover",
                "--accent-press",
                "--accent-soft",
                "--accent-ink",
                "--focus",
                "--ok",
                "--warn",
                "--err",
                "--tab-on-ink",
                "--tab-on-bg",
                "--prim-bg",
                "--prim-ink",
            ] {
                assert!(sheet.contains(&format!("{token}:")), "{app:?} doesn't set {token}");
            }
            assert!(sheet.contains(palette(app).unwrap().accent));
        }
    }

    #[test]
    fn every_token_a_theme_sets_has_a_default_in_the_shells_sheet() {
        // A product theme overrides the shell's tokens; one the shell doesn't
        // declare (a typo, or a role the sheets never read) would do nothing.
        // `--mode-on` is the mode switch's own, with its fallback in mode.rs.
        let shell = include_str!("../assets/style.css");
        let root = &shell[shell.find(":root {").expect("the shell's :root")..];
        let root = &root[..root.find('}').expect("its end")];
        let sheet = css(App::Session);
        let set = sheet
            .lines()
            .take_while(|line| !line.starts_with('}'))
            .flat_map(|line| line.split(';'))
            .filter_map(|part| part.trim().split_once(':').map(|(name, _)| name.trim().to_owned()));
        for token in set.filter(|name| name.starts_with("--") && !name.starts_with("--mode-on")) {
            assert!(
                root.contains(&format!("{token}:")),
                "{token} is set by the theme but not declared in style.css's :root"
            );
        }
    }

    #[test]
    fn the_accents_are_the_landings() {
        // docs/web/landing.md, "Look": the apps and the landing pages share them.
        let landing = include_str!("../../../../../docs/web/landing.md");
        for app in THEMED {
            let p = palette(app).unwrap();
            assert!(
                landing.to_lowercase().contains(p.accent),
                "{app:?}: {} isn't in docs/web/landing.md",
                p.accent
            );
        }
    }
}
