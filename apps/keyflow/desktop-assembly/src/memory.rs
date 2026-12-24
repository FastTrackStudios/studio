//! What a person chose, a small file for each in Keyflow's own folder.

use std::path::PathBuf;

use keyflow_pages::supply::Remembers;

/// The choices kept in this folder.
pub struct Folder(pub PathBuf);

impl Folder {
    /// This person's, on this computer.
    #[must_use]
    pub fn here() -> Folder {
        Folder(dirs::data_dir().unwrap_or_default().join("FastTrackStudio/keyflow"))
    }
}

impl Remembers for Folder {
    fn get(&self, what: &str) -> Option<String> {
        Some(std::fs::read_to_string(self.0.join(what)).ok()?.trim().to_owned())
    }

    fn set(&self, what: &str, value: &str) {
        let kept = std::fs::create_dir_all(&self.0).and_then(|()| std::fs::write(self.0.join(what), value));
        if let Err(why) = kept {
            tracing::warn!(%why, what, "keyflow: a choice wasn't kept");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_there_the_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let here = || Folder(dir.path().join("keyflow"));
        assert_eq!(here().get("shown-for"), None);
        here().set("shown-for", "b-flat");
        here().set("shown-for", "e-flat");
        assert_eq!(here().get("shown-for").as_deref(), Some("e-flat"));
    }
}
