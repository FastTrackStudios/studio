//! What a song is called, from a chart's own title or its file's name.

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
