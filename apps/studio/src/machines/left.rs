//! The song a Session was at as it ended with somebody at another device in
//! mind: where in it, and whether they were still there.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Left {
    pub song: PathBuf,
    pub seconds: f64,
    /// Ms since 1970.
    pub at_ms: i64,
    /// Somebody was at it: it's to be open for them at once.
    pub goes_on: bool,
}

const LEFT: &str = "left.json";
/// As long as a Session may take to end after it said so.
const AT_ONCE_MS: i64 = 2 * 60 * 1_000;

impl Left {
    /// In `folder`, with the computer's key.
    pub(super) fn keep(&self, folder: &Path) -> std::io::Result<()> {
        let part = folder.join(format!("{LEFT}.{}.part", std::process::id()));
        std::fs::write(&part, serde_json::to_vec(self)?)?;
        std::fs::rename(part, folder.join(LEFT))
    }

    /// One that can't be read is none.
    fn read(folder: &Path) -> Option<Left> {
        serde_json::from_slice(&std::fs::read(folder.join(LEFT)).ok()?).ok()
    }

    /// The song somebody was at just now. Once: one that won't open isn't
    /// tried for ever.
    pub(super) fn to_go_on_with(folder: &Path, now_ms: i64) -> Option<PathBuf> {
        let mut left = Left::read(folder).filter(|left| left.goes_on)?;
        left.goes_on = false;
        if let Err(why) = left.keep(folder) {
            tracing::warn!(%why, "the song a window was closed on is let go of");
            return None;
        }
        (0..=AT_ONCE_MS).contains(&(now_ms - left.at_ms)).then_some(left.song)
    }

    /// Where `song` was left, if it was the last.
    pub(super) fn place_in(folder: &Path, song: &Path) -> Option<f64> {
        let left = Left::read(folder).filter(|left| left.song == song)?;
        (left.seconds.is_finite() && left.seconds >= 0.0).then_some(left.seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_somebody_was_at_goes_on_once_and_its_place_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let (folder, song) = (folder.path(), Path::new("/songs/A song"));
        assert_eq!(Left::to_go_on_with(folder, 5), None);
        assert_eq!(Left::place_in(folder, song), None);
        let left = Left {
            song: song.into(),
            seconds: 61.5,
            at_ms: 1_000,
            goes_on: true,
        };
        left.keep(folder).unwrap();
        assert_eq!(Left::to_go_on_with(folder, 31_000).as_deref(), Some(song));
        assert_eq!(Left::to_go_on_with(folder, 31_000), None, "once");
        assert_eq!(Left::place_in(folder, song), Some(61.5));
        assert_eq!(Left::place_in(folder, Path::new("/songs/Another")), None);

        left.keep(folder).unwrap();
        assert_eq!(Left::to_go_on_with(folder, 600_000), None, "they've given up by now");
        std::fs::write(folder.join(LEFT), "{").unwrap();
        assert_eq!(Left::place_in(folder, song), None);
    }
}
