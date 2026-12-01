//! Load a keybind profile from its styx files into the `key-bindings`
//! contract's [`key_bindings::Profile`]: `profile.styx` (a
//! [`ProfileConfig`]) names its section files (each a [`SectionConfig`]),
//! read in order, later files winning.

use std::path::Path;

use key_bindings::Keys;

use crate::proto::{KeybindDef, ProfileConfig, SectionConfig, WhichKeyTreeDef};

/// A profile, loaded: its bindings, and the which-key labels of its
/// prefixes (`z` → "Zoom"), which aren't bindings.
#[derive(Debug, Clone, Default)]
pub struct Profile {
    pub profile: key_bindings::Profile,
    pub labels: Vec<(Keys, String)>,
}

/// A single section's styx source as a profile named `name`.
pub fn profile_from_section_str(name: &str, styx: &str) -> Result<key_bindings::Profile, String> {
    let section: SectionConfig = facet_styx::from_str(styx).map_err(|e| e.to_string())?;
    Ok(crate::bridge::profile(name, section.bindings(), section.which_key()))
}

/// The profile in directory `dir`.
pub fn load_profile_dir(dir: &Path) -> Option<Profile> {
    load_profile_from(|name| std::fs::read_to_string(dir.join(name)).ok())
}

/// Load a profile from any source of its files, by file name
/// (`profile.styx`, then each section it lists): a directory, or the copy
/// compiled in ([`crate::embedded`]). `None` if `profile.styx` can't be
/// read; a section that can't be read is skipped.
pub fn load_profile_from(read: impl Fn(&str) -> Option<String>) -> Option<Profile> {
    let config = facet_styx::from_str::<ProfileConfig>(&read("profile.styx")?).ok()?;
    let mut bindings: Vec<KeybindDef> = Vec::new();
    let mut trees: Vec<WhichKeyTreeDef> = Vec::new();
    for filename in &config.sections {
        let section = read(filename).and_then(|text| facet_styx::from_str::<SectionConfig>(&text).ok());
        if let Some(section) = section {
            bindings.extend(section.bindings().iter().cloned());
            trees.extend(section.which_key().iter().cloned());
        }
    }
    Some(Profile {
        profile: crate::bridge::profile(&config.name, &bindings, &trees),
        labels: crate::bridge::labels(&trees),
    })
}

/// Every profile under `root` (one subdirectory each, with its own
/// `profile.styx`), by slug, sorted by name.
pub fn list_profiles(root: &Path) -> Vec<(String, ProfileConfig)> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut profiles: Vec<(String, ProfileConfig)> = entries
        .flatten()
        .filter_map(|entry| {
            let slug = entry.file_name().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(entry.path().join("profile.styx")).ok()?;
            Some((slug, facet_styx::from_str::<ProfileConfig>(&text).ok()?))
        })
        .collect();
    profiles.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    profiles
}
