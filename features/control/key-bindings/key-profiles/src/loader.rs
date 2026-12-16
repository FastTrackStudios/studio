//! Load a keybind profile from its styx files into the `key-bindings`
//! contract's [`key_bindings::Profile`]: `profile.styx` (a
//! [`ProfileConfig`]) names its section files (each a [`SectionConfig`]),
//! read in order, later files winning.

use std::path::Path;

use crate::proto::{KeybindDef, ProfileConfig, SectionConfig, WhichKeyTreeDef};

/// A profile, loaded: its bindings, and the which-key labels of its
/// prefixes (`z` → "Zoom", in the profile's `labels`).
#[derive(Debug, Clone, Default)]
pub struct Profile {
    pub profile: key_bindings::Profile,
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
    let (config, definitions) = definitions_from(read)?;
    Some(Profile {
        profile: definitions.profile(&config.name),
    })
}

/// A keymap's bindings and which-key trees as its files define them, in
/// file order, before they're read into a [`key_bindings::Profile`]: what
/// another file's are put over ([`Definitions::then`]).
#[derive(Debug, Clone, Default)]
pub struct Definitions {
    pub bindings: Vec<KeybindDef>,
    pub trees: Vec<WhichKeyTreeDef>,
}

impl Definitions {
    /// One section file's.
    ///
    /// # Errors
    ///
    /// Why the file doesn't read as a section.
    pub fn of_section(styx: &str) -> Result<Definitions, String> {
        let section: SectionConfig = facet_styx::from_str(styx).map_err(|e| e.to_string())?;
        Ok(Definitions {
            bindings: section.bindings().to_vec(),
            trees: section.which_key().to_vec(),
        })
    }

    /// These, then `later`'s: the same keys in the same context bound
    /// later win.
    #[must_use]
    pub fn then(mut self, later: Definitions) -> Definitions {
        self.bindings.extend(later.bindings);
        self.trees.extend(later.trees);
        self
    }

    /// Read into the contract's profile, named `name`.
    #[must_use]
    pub fn profile(&self, name: &str) -> key_bindings::Profile {
        crate::bridge::profile(name, &self.bindings, &self.trees)
    }
}

/// A profile's header and its sections' definitions, from any source of
/// its files ([`load_profile_from`]).
pub fn definitions_from(read: impl Fn(&str) -> Option<String>) -> Option<(ProfileConfig, Definitions)> {
    let config = facet_styx::from_str::<ProfileConfig>(&read("profile.styx")?).ok()?;
    let mut out = Definitions::default();
    for filename in &config.sections {
        if let Some(section) = read(filename).and_then(|text| Definitions::of_section(&text).ok()) {
            out = out.then(section);
        }
    }
    Some((config, out))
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
