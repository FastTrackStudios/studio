//! What a song is called, from a chart's own title or its file's name.

use keyflow_lang::text::chart::parse_chart;

/// A file's name without its folder and extension.
#[must_use]
pub fn stem_of(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.trim().to_owned()
}

/// The longest a song's name is kept.
const LONGEST: usize = 80;

/// `candidate` as a song's name (it becomes a folder's and a file's name on
/// Drive), else `fallback`'s, else "Imported chart": no slashes, no controls,
/// no part that is only dots, spaces squeezed.
#[must_use]
pub(crate) fn song_name(candidate: Option<&str>, fallback: &str) -> String {
    let clean = |text: &str| -> String {
        let kept: String = text
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | '?' | '#' | '%') || c.is_control() {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let squeezed = kept.split_whitespace().collect::<Vec<_>>().join(" ");
        let cut: String = squeezed.chars().take(LONGEST).collect();
        cut.trim().trim_matches('.').trim().to_owned()
    };
    [candidate.map(clean), Some(clean(fallback))]
        .into_iter()
        .flatten()
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "Imported chart".to_owned())
}

/// `title` for a chart's first line, and the line that says it whole (with its
/// line end); `apart`: a dash or a bracket in it would be read as the artist or
/// a subtitle, so the first line has it without them.
pub(crate) fn title_apart(title: &str, apart: bool) -> (String, String) {
    if !apart {
        return (title.to_owned(), String::new());
    }
    let bare: String = title.chars().map(|c| if "-–()[];".contains(c) { ' ' } else { c }).collect();
    let bare = bare.split_whitespace().collect::<Vec<_>>().join(" ");
    // `Interlude`, `Solo`, `C`: a first line that reads as a section or a chord is no title.
    let reads = parse_chart(&format!("{bare}\n#C 120bpm 4/4\n\nVS 1\nC\n")).is_ok_and(|chart| chart.metadata.title.as_ref() == Some(&bare));
    let first = if reads { bare } else { "Imported chart".to_owned() };
    (first, format!("\\title \"{}\"\n", title.replace('"', "'").replace(';', ",")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_what_a_folder_can_be() {
        assert_eq!(song_name(Some("  Harbor / Lights  "), "x"), "Harbor Lights");
        assert_eq!(song_name(Some(".."), "Fallback Song"), "Fallback Song");
        assert_eq!(song_name(None, ""), "Imported chart");
        assert_eq!(song_name(Some(&"a".repeat(300)), "x").chars().count(), 80);
        assert_eq!(stem_of("C:\\charts\\harbor lights.cho"), "harbor lights");
        assert_eq!(stem_of("song.final.kf"), "song.final");
    }
}
