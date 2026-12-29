//! The song a Session was at as it ended with somebody at another device in
//! mind: where in it, and who has it next.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Left {
    pub song: PathBuf,
    pub seconds: f64,
    /// Ms since 1970.
    pub at_ms: i64,
    pub then: Then,
}

/// Who has the song next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Then {
    /// Whoever opens it.
    Rests,
    /// Somebody was at it from another device: it's open for them at once.
    GoesOn,
    /// A window at the desk, which is about to open it.
    AtTheDesk,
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

    /// The song that was let go of just now and who has it next. Once: one
    /// that won't open isn't tried for ever.
    pub(super) fn just_now(folder: &Path, now_ms: i64) -> Option<(PathBuf, Then)> {
        let mut left = Left::read(folder).filter(|left| left.then != Then::Rests)?;
        let then = std::mem::replace(&mut left.then, Then::Rests);
        if let Err(why) = left.keep(folder) {
            tracing::warn!(%why, "the song that was open just now is let go of");
            return None;
        }
        left.was_at_once(now_ms).then_some((left.song, then))
    }

    fn was_at_once(&self, now_ms: i64) -> bool {
        (0..=AT_ONCE_MS).contains(&(now_ms - self.at_ms))
    }

    /// Where `song` was left just now, for a window at the desk to go on from.
    pub(super) fn place_just_now(folder: &Path, song: &Path, now_ms: i64) -> Option<f64> {
        let left = Left::read(folder).filter(|left| left.was_at_once(now_ms))?;
        left.place_of(song)
    }

    /// Where `song` was left, if it was the last.
    pub(super) fn place_in(folder: &Path, song: &Path) -> Option<f64> {
        Left::read(folder)?.place_of(song)
    }

    fn place_of(&self, song: &Path) -> Option<f64> {
        (self.song == song && self.seconds.is_finite() && self.seconds >= 0.0).then_some(self.seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_somebody_was_at_goes_on_once_and_its_place_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let (folder, song) = (folder.path(), Path::new("/songs/A song"));
        assert_eq!(Left::just_now(folder, 5), None);
        assert_eq!(Left::place_in(folder, song), None);
        for then in [Then::GoesOn, Then::AtTheDesk] {
            let left = Left {
                song: song.into(),
                seconds: 61.5,
                at_ms: 1_000,
                then,
            };
            left.keep(folder).unwrap();
            assert_eq!(Left::just_now(folder, 31_000), Some((song.into(), then)));
            assert_eq!(Left::just_now(folder, 31_000), None, "once");
            assert_eq!(Left::place_in(folder, song), Some(61.5));
            assert_eq!(Left::place_in(folder, Path::new("/songs/Another")), None);
            assert_eq!(Left::place_just_now(folder, song, 31_000), Some(61.5));
            assert_eq!(
                Left::place_just_now(folder, song, 600_000),
                None,
                "a window opens it as it always does"
            );

            left.keep(folder).unwrap();
            assert_eq!(Left::just_now(folder, 600_000), None, "they've given up by now");
        }
        let rests = Left {
            song: song.into(),
            seconds: 2.0,
            at_ms: 1_000,
            then: Then::Rests,
        };
        rests.keep(folder).unwrap();
        assert_eq!(Left::just_now(folder, 1_000), None);
        std::fs::write(folder.join(LEFT), "{").unwrap();
        assert_eq!(Left::place_in(folder, song), None);
    }
}
