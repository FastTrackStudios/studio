//! Keyflow's look: the family's theme with Keyflow's accent, so what is
//! drawn on the page (the caret, the note about to be entered) is in the
//! same purple as the window around it.

use std::sync::{Arc, OnceLock};

use theme::look::{Look, LookError};

use crate::parts::ACCENT;

/// The family's accent, as its tokens file writes it.
const FAMILY_ACCENT: &str = r##"<Var name="accent" value="#38bdf8" />"##;

/// The family's pack under Keyflow's name, its accent Keyflow's. A pack of
/// another name has its pages compiled from its own files, so the marks
/// that read `$accent` take it too.
fn read() -> Result<Look, LookError> {
    let manifest = fts_theme::MANIFEST.replacen("name fts", "name keyflow", 1);
    let accent = format!(r#"<Var name="accent" value="{ACCENT}" />"#);
    let files: Vec<(&str, String)> = fts_theme::FILES
        .iter()
        .map(|(path, text)| (*path, text.replace(FAMILY_ACCENT, &accent)))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(path, text)| (*path, text.as_str())).collect();
    Look::from_sources(&manifest, &files, Some(fts_theme::THEME), None)
}

/// Keyflow's look, read once. The family's own if it doesn't read (the test
/// below holds that it does).
#[must_use]
pub fn keyflow() -> Arc<Look> {
    // layout:allow(static) the look, read once from the built-in pack: reading it compiles its Frame documents
    static LOOK: OnceLock<Arc<Look>> = OnceLock::new();
    LOOK.get_or_init(|| read().map_or_else(|_| Look::fts(), Arc::new)).clone()
}

#[cfg(test)]
mod tests {
    use theme::look::Color;

    use super::*;

    #[test]
    fn the_page_is_marked_in_keyflows_accent() {
        let look = read().expect("the pack reads with Keyflow's accent");
        assert_eq!(look.pack, "keyflow");
        assert_eq!(Some(look.chrome.accent), Color::hex(ACCENT));
        assert_eq!(look.color("accent"), Color::hex(ACCENT));
    }
}
