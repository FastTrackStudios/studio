//! The effects and instruments added last, by processor id, kept on this
//! computer: a line each, the last one first.

use std::path::Path;

/// How many are kept: what fits over the rest without hiding it.
const MOST: usize = 5;

pub(super) fn kept(file: &Path) -> Vec<String> {
    // None kept yet reads as none.
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter(|line| !line.trim().is_empty()).map(str::to_owned).collect()
}

/// `id` was added: it's the first of them now.
pub(super) fn used(file: &Path, id: &str) {
    let mut all = kept(file);
    all.retain(|each| each != id);
    all.insert(0, id.to_owned());
    all.truncate(MOST);
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, all.join("\n")));
    if let Err(why) = written {
        tracing::warn!(%why, "what was used last wasn't kept");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_used_is_first_once_and_the_oldest_goes() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("studio/recent");
        assert!(kept(&file).is_empty());
        for id in ["a", "b", "c", "a", "d", "e", "f"] {
            used(&file, id);
        }
        assert_eq!(kept(&file), ["f", "e", "d", "a", "c"]);
    }
}
