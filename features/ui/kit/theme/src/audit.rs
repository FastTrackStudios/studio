//! A pack held to what makes it usable, not only valid: every token set,
//! text readable on its ground, track colours told apart, meters in order.
//!
//! [`audit`] reads one compiled theme and returns every [`Finding`], each
//! naming the token at fault. The thresholds are stated here:
//!
//! - **Complete:** every token of the spec is set by the pack's own
//!   documents (a `$reference` to another of its tokens counts), and the
//!   theme reads as a look with nothing to fall back on.
//! - **Readable:** each text in [`INK`] has at least its contrast ratio
//!   (WCAG 2) on the ground it's drawn on: 4.5 for text a person reads
//!   (labels, names, times), 3.0 for secondary text (dim labels, numbers,
//!   beats, a section's name on its colour, a key's name).
//! - **Distinguishable:** every two track colours of the clip palette, and
//!   every two of the kit's pieces ([`RUNS`]), are at least
//!   [`MIN_DISTANCE`] apart in OKLab (about twice the least a person
//!   notices side by side). Pitch classes may share a hue: a pack can
//!   draw every note one colour, as some editors do.
//! - **Ordered:** the meter's zones run from green to red: `meter.safe`'s
//!   hue is greener than `meter.warn`'s, which is greener than
//!   `meter.danger`'s.

use frame::theme::runtime::Theme;

use crate::look::{Color, DRUMS, Look, PALETTE};
use crate::spec;

/// Text on its ground, and the least contrast ratio it must have.
pub const INK: &[(&str, &str, f32)] = &[
    ("text", "surface.raised", 4.5),
    ("text.dim", "surface.raised", 3.0),
    ("tcp.ink", "tcp.tint", 4.5),
    ("tcp.index", "tcp.tint", 3.0),
    ("ruler.ink", "ruler.ground", 4.5),
    ("ruler.ink_dim", "ruler.ground", 3.0),
    ("mixer.ink", "mixer.strip", 4.5),
    ("transport.ink", "transport.ground", 4.5),
    ("transport.time", "transport.ground", 4.5),
    ("progress.ink", "progress.section", 3.0),
    ("editor.text", "editor.panel", 4.5),
    ("editor.key_label", "editor.key_white", 3.0),
];

/// The least OKLab distance between two entries of a hue run.
pub const MIN_DISTANCE: f32 = 0.04;

/// The runs whose entries must be told apart.
pub const RUNS: &[(&str, &[&str])] = &[("the clip palette", &PALETTE), ("the kit's pieces", &DRUMS)];

/// One thing wrong with a theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The token at fault (the first of a pair).
    pub token: String,
    pub what: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}`: {}", self.token, self.what)
    }
}

/// Every finding for `theme`: empty when it passes.
#[must_use]
pub fn audit(theme: &Theme) -> Vec<Finding> {
    let mut found: Vec<Finding> = spec::TOKENS
        .iter()
        .filter(|t| theme.token(t.name).is_none())
        .map(|t| Finding {
            token: t.name.to_owned(),
            what: "not set".into(),
        })
        .collect();
    let look = match Look::read(theme, None) {
        Ok(look) => look,
        Err(why) => {
            found.push(Finding {
                token: why.tokens().first().map_or_else(String::new, |t| (*t).to_owned()),
                what: format!("doesn't read: {why}"),
            });
            return found;
        }
    };
    let color = |token: &str| look.color(token);
    for (ink, ground, least) in INK {
        let (Some(a), Some(b)) = (color(ink), color(ground)) else {
            continue;
        };
        let ratio = a.contrast(b);
        if ratio < *least {
            found.push(Finding {
                token: (*ink).to_owned(),
                what: format!("contrast {ratio:.2} on `{ground}`, at least {least} wanted"),
            });
        }
    }
    for (run, names) in RUNS {
        for (i, a) in names.iter().enumerate() {
            for b in &names[i + 1..] {
                let (Some(ca), Some(cb)) = (color(a), color(b)) else { continue };
                let apart = ca.distance(cb);
                if apart < MIN_DISTANCE {
                    found.push(Finding {
                        token: (*a).to_owned(),
                        what: format!("{apart:.3} from `{b}` in {run}, at least {MIN_DISTANCE} wanted"),
                    });
                }
            }
        }
    }
    let hue = |c: Color| greenness(c);
    let (safe, warn, danger) = (look.meters.safe, look.meters.warn, look.meters.danger);
    if !(hue(safe) > hue(warn) && hue(warn) > hue(danger)) {
        found.push(Finding {
            token: "meter.warn".into(),
            what: format!("the meter's zones aren't green to red: safe {safe}, warn {warn}, danger {danger}"),
        });
    }
    found
}

/// How far round from red toward green a colour's hue is, 0 (red,
/// magenta) to 1 (green): blue-ish hues past green count as green.
fn greenness(c: Color) -> f32 {
    let (r, g, b) = (f32::from(c.r), f32::from(c.g), f32::from(c.b));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 1.0 {
        return 0.5;
    }
    let h = if (max - r).abs() < f32::EPSILON {
        ((g - b) / (max - min)).rem_euclid(6.0)
    } else if (max - g).abs() < f32::EPSILON {
        (b - r) / (max - min) + 2.0
    } else {
        (r - g) / (max - min) + 4.0
    } * 60.0;
    // Red at 0 (and magenta past 300 wraps to red), green at 120 and on.
    let h = if h > 300.0 { 0.0 } else { h };
    (h / 120.0).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fts() -> Theme {
        crate::pack::from_sources(fts_theme::MANIFEST, fts_theme::FILES, None)
            .expect("the built-in pack compiles")
            .1
            .1
    }

    #[test]
    fn the_built_in_pack_passes_every_check() {
        let found = audit(&fts());
        assert!(
            found.is_empty(),
            "{}",
            found.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
        );
    }

    #[test]
    fn a_pack_that_fails_says_which_token() {
        let src = r##"<Document><Variables modes="dark">
            <Var name="text" value="#202020" /><Var name="surface" value="#101010" />
            <Var name="clip.0" value="#ff0000" /><Var name="clip.1" value="#fe0101" />
            <Var name="meter.safe" value="#ff0000" /><Var name="meter.warn" value="#00ff00" /><Var name="meter.danger" value="#ffff00" />
        </Variables></Document>"##;
        let theme = Theme::from_markup(src, spec::schema(), None).expect("compiles");
        let found = audit(&theme);
        assert!(found.iter().any(|f| f.token == "mute" && f.what == "not set"), "incomplete");
        // Complete it from the default and break the same tokens.
        let mut sources: Vec<(&str, &str)> = fts_theme::FILES.to_vec();
        sources.push(("themes/console/zz.frame", src));
        let (_, (_, theme)) = crate::pack::from_sources(fts_theme::MANIFEST, &sources, None).expect("compiles");
        let found = audit(&theme);
        let tokens: Vec<&str> = found.iter().map(|f| f.token.as_str()).collect();
        assert!(tokens.contains(&"text"), "text on surface is unreadable: {found:?}");
        assert!(tokens.contains(&"clip.0"), "clip.0 and clip.1 look the same: {found:?}");
        assert!(tokens.contains(&"meter.warn"), "the meter runs red to green: {found:?}");
    }
}
