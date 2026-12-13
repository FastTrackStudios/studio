//! Where the audio files of a Logic project are.
//!
//! A project keeps its audio in the bundle's `Media` folder (`Audio Files`
//! by default; a file's record names the folder, relative to `Media`, or an
//! absolute one). A project saved without its media has only the names.

use std::path::{Path, PathBuf};

/// Resolves an audio file name to the path an `.rpp` should name.
#[derive(Debug, Clone)]
pub struct Files {
    bundle: PathBuf,
    audio_base: Option<PathBuf>,
}

impl Files {
    /// Files of the bundle at `bundle`. With an `audio_base`, every file is
    /// named under it instead: for a project converted on one machine and
    /// opened on another, pass the folder as it will be there.
    #[must_use]
    pub fn new(bundle: &Path, audio_base: Option<&Path>) -> Self {
        Self {
            bundle: bundle.to_owned(),
            audio_base: audio_base.map(Path::to_owned),
        }
    }

    /// The path for `name`, which its record says is in `folder`: the audio
    /// base's when there is one; else the first place the file exists
    /// (the folder when absolute, the bundle's `Media/<folder>`, `Media/Audio Files`,
    /// `Media`); else where Logic would have put it.
    #[must_use]
    pub fn resolve(&self, name: &str, folder: Option<&str>) -> String {
        if let Some(base) = &self.audio_base {
            return base.join(name).to_string_lossy().into_owned();
        }
        let media = self.bundle.join("Media");
        let folder = folder.map(str::trim).filter(|f| !f.is_empty());
        let mut candidates: Vec<PathBuf> = Vec::new();
        match folder {
            Some(f) if Path::new(f).is_absolute() => candidates.push(Path::new(f).join(name)),
            Some(f) => candidates.push(media.join(f).join(name)),
            None => {}
        }
        candidates.push(media.join("Audio Files").join(name));
        candidates.push(media.join(name));
        let fallback = candidates[0].clone();
        candidates
            .into_iter()
            .find(|p| p.exists())
            .unwrap_or(fallback)
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_the_bundles_media_folder_is_found_there() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("Media/Audio Files");
        std::fs::create_dir_all(&audio).unwrap();
        std::fs::write(audio.join("kick.wav"), b"").unwrap();
        let files = Files::new(dir.path(), None);
        assert_eq!(
            files.resolve("kick.wav", Some("Audio Files")),
            audio.join("kick.wav").to_string_lossy()
        );
    }

    #[test]
    fn a_file_the_record_puts_in_another_folder_is_found_there_first() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("Media/Bounces");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("mix.wav"), b"").unwrap();
        let files = Files::new(dir.path(), None);
        assert_eq!(files.resolve("mix.wav", Some("Bounces")), other.join("mix.wav").to_string_lossy());
    }

    #[test]
    fn a_missing_file_is_named_where_logic_would_have_kept_it() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path(), None);
        assert_eq!(
            files.resolve("gone.wav", Some("Audio Files")),
            dir.path().join("Media/Audio Files/gone.wav").to_string_lossy()
        );
    }

    #[test]
    fn an_audio_base_wins_whether_or_not_the_file_exists_there() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path(), Some(Path::new("/Volumes/studio/Session")));
        assert_eq!(files.resolve("kick.wav", Some("Audio Files")), "/Volumes/studio/Session/kick.wav");
    }
}
