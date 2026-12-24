//! The gallery: named shots, as data (`gallery.styx` beside the scripts).
//! A shot is a view (or the whole window), a state, an element to crop to,
//! and a size; it is taken once per theme.
//!
//! A shot's state comes from a **fixture** (a project built in memory: no
//! engine, the fast path, one view's crate and the view kit) or from a
//! **script** at a moment ("the project as it is at 9 s of
//! `three-clients`"), so the gallery shows the same things the clips do.

use facet::Facet;

/// One shot, as written.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Shot {
    /// "Arrangement with comping lanes": the caption, and the file's name.
    pub name: String,
    /// "arrangement", "mixer", "midi editor", "transport", "collaboration";
    /// later "charts", "lighting", "signal".
    pub area: String,
    /// The view mounted alone ("arrangement", "mixer", …), or none for the whole window.
    pub view: Option<String>,
    /// The fixture it's taken on.
    pub fixture: Option<String>,
    /// Or the script it's taken from, and when (seconds).
    pub script: Option<String>,
    pub at: Option<f64>,
    /// Which client of the script (by name; the first when left out).
    pub who: Option<String>,
    /// What to crop to, by name; the whole window when left out.
    pub element: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// The gallery, as written.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Gallery {
    pub shots: Vec<Shot>,
}

impl Gallery {
    pub fn parse(text: &str) -> Result<Gallery, String> {
        facet_styx::from_str(text).map_err(|why| why.to_string())
    }

    pub fn shot(&self, name: &str) -> Option<&Shot> {
        self.shots
            .iter()
            .find(|shot| shot.name.eq_ignore_ascii_case(name) || file_name(&shot.name) == file_name(name))
    }
}

impl Shot {
    /// Taken from a fixture, with no engine.
    pub fn is_fast(&self) -> bool {
        self.fixture.is_some() && self.script.is_none()
    }
}

/// "Arrangement with comping lanes" → "arrangement-with-comping-lanes".
pub fn file_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// The gallery's page: one section per area, a grid per theme, captions.
/// `path` says where each (theme, shot) picture is, relative to the page,
/// or why there is none ("not yet: …"), which the page says in its place.
pub fn page(gallery: &Gallery, themes: &[&str], path: impl Fn(&str, &Shot) -> Result<String, String>) -> String {
    let mut out = String::from(
        "# Studio, in pictures\n\nEvery shot is made by `just gallery` (the shots are `apps/showcase/gallery.styx`); one shot alone: `showcase shot <name> --theme <theme>`.\n",
    );
    let mut areas: Vec<&str> = gallery.shots.iter().map(|s| s.area.as_str()).collect();
    areas.dedup();
    for area in areas {
        out.push_str(&format!("\n## {}\n", title(area)));
        for shot in gallery.shots.iter().filter(|s| s.area == area) {
            out.push_str(&format!(
                "\n### {}\n\n| {} |\n|{}\n|",
                shot.name,
                themes.join(" | "),
                "---|".repeat(themes.len())
            ));
            for theme in themes {
                match path(theme, shot) {
                    Ok(path) => out.push_str(&format!(" ![{} ({theme})]({path}) |", shot.name)),
                    Err(why) => out.push_str(&format!(" *{}* |", why.replace('|', "\\|"))),
                }
            }
            out.push('\n');
        }
    }
    out
}

fn title(area: &str) -> String {
    let mut chars = area.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gallery_reads_and_names_its_files() {
        let gallery = Gallery::parse("shots (\n {name \"Arrangement with comping lanes\", area arrangement, view arrangement, fixture comping}\n {name Mixer, area mixer, script three-clients, at 4.5}\n)").expect("it reads");
        assert_eq!(gallery.shots.len(), 2);
        assert!(gallery.shots[0].is_fast());
        assert!(!gallery.shots[1].is_fast());
        assert_eq!(file_name(&gallery.shots[0].name), "arrangement-with-comping-lanes");
        assert_eq!(
            gallery.shot("arrangement-with-comping-lanes").map(|s| s.area.as_str()),
            Some("arrangement")
        );
        let page = page(&gallery, &["studio", "ableton"], |theme, shot| {
            if shot.is_fast() {
                Ok(format!("{theme}/{}.png", file_name(&shot.name)))
            } else {
                Err("not yet".into())
            }
        });
        assert!(page.contains("## Arrangement"), "{page}");
        assert!(
            page.contains("![Arrangement with comping lanes (ableton)](ableton/arrangement-with-comping-lanes.png)"),
            "{page}"
        );
        assert!(page.contains("*not yet*"), "{page}");
    }
}
