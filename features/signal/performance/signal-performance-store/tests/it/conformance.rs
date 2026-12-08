//! The files under a fresh folder keep the contract's promises.

use signal_performance::{PresetError, Profile, RigFiles, presets::BlockPreset};
use signal_performance_store::Files;

/// The files in a folder of their own, gone with them.
struct InFolder {
    files: Files,
    _folder: tempfile::TempDir,
}

fn fresh() -> InFolder {
    let folder = tempfile::tempdir().expect("a folder");
    InFolder {
        files: Files::under(folder.path().to_owned(), folder.path().join("profiles/p.json")),
        _folder: folder,
    }
}

impl RigFiles for InFolder {
    fn save_profile(&self, profile: &Profile) {
        self.files.save_profile(profile);
    }
    fn profiles(&self) -> Vec<String> {
        self.files.profiles()
    }
    fn captures(&self) -> Vec<(String, String)> {
        self.files.captures()
    }
    fn captures_beside(&self, capture: &str) -> Vec<String> {
        self.files.captures_beside(capture)
    }
    fn presets(&self, kind: &str) -> Vec<String> {
        self.files.presets(kind)
    }
    fn load_preset(&self, kind: &str, name: &str) -> Result<BlockPreset, PresetError> {
        self.files.load_preset(kind, name)
    }
    fn save_preset(&self, kind: &str, name: &str, preset: &BlockPreset) -> Result<(), PresetError> {
        self.files.save_preset(kind, name, preset)
    }
    fn rename_preset(&self, kind: &str, from: &str, to: &str) -> Result<(), PresetError> {
        self.files.rename_preset(kind, from, to)
    }
    fn delete_preset(&self, kind: &str, name: &str) -> Result<(), PresetError> {
        self.files.delete_preset(kind, name)
    }
}

signal_performance_conformance::suite!(files, fresh);
