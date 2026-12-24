//! Ignition's factory library as data: the functional looks, the colour
//! presets with role slots, the role vocabulary, example venue role maps,
//! per-song plans and song intent cues. The effects are the effect
//! library's (`light-effect-library/library`). The guide is
//! `docs/ignition/README.md`; `docs/ignition/REFERENCE.md` is generated
//! from these files (`UPDATE_REFERENCE=1 cargo test -p ignition-library
//! --test reference`).
//!
//! Pure code: the files are in the binary ([`FILES`]), so an installed
//! Studio has them, and an update replaces them ([`layers`]). Which parts
//! the engine reads today, and which are documented but not yet wired, is
//! the guide's "Status" table.

pub mod actions;
pub mod format;
pub mod layers;

mod files;

use std::collections::BTreeMap;

pub use files::FILES;
pub use format::{ActionDefault, ActionTiming, Band, Cue, Cues, Look, Manifest, NamedBand, Plan, Preset, Role, Roles, Target, Venue};

/// The library, read: each kind by id (the file stem).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Library {
    pub manifest: Option<Manifest>,
    pub roles: Vec<Role>,
    pub looks: BTreeMap<String, Look>,
    pub presets: BTreeMap<String, Preset>,
    pub venues: BTreeMap<String, Venue>,
    pub plans: BTreeMap<String, Plan>,
    pub cues: BTreeMap<String, Cues>,
    /// The generic live actions, by action (`hit`, `stop-groove`…).
    pub actions: BTreeMap<String, ActionDefault>,
}

/// A file that didn't read: its path and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileError {
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

impl Library {
    /// The factory library Studio ships.
    ///
    /// # Errors
    ///
    /// Every file that doesn't read (the tests hold this to none).
    pub fn factory() -> Result<Library, Vec<FileError>> {
        Library::read(FILES.iter().copied())
    }

    /// The factory library, read once and shared: its files are in the
    /// binary and never change (a file that doesn't read leaves it out;
    /// the tests hold that to none).
    #[must_use]
    pub fn shared() -> &'static Library {
        // layout:allow(static) the factory files are in the binary and never change: read once, like an include_str!
        static SHARED: std::sync::OnceLock<Library> = std::sync::OnceLock::new();
        SHARED.get_or_init(|| Library::factory().unwrap_or_default())
    }

    /// The look of this name (its `name`, not its id), and its id.
    #[must_use]
    pub fn look_named(&self, name: &str) -> Option<(&str, &Look)> {
        self.looks
            .iter()
            .find(|(_, look)| look.name == name)
            .map(|(id, look)| (id.as_str(), look))
    }

    /// The factory library's version.
    #[must_use]
    pub fn version(&self) -> &str {
        self.manifest.as_ref().map_or("", |m| m.version.as_str())
    }

    /// Read files (path in the library, text). A later file of the same
    /// id replaces an earlier one, so the user layer is read after the
    /// factory's: `Library::read(factory.chain(user))`.
    ///
    /// # Errors
    ///
    /// Every file that doesn't read; the rest are still read.
    pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Library, Vec<FileError>> {
        let mut library = Library::default();
        let mut errors = Vec::new();
        for (path, text) in files {
            if let Err(message) = library.add(path, text) {
                errors.push(FileError {
                    path: path.to_owned(),
                    message,
                });
            }
        }
        if errors.is_empty() { Ok(library) } else { Err(errors) }
    }

    fn add(&mut self, path: &str, text: &str) -> Result<(), String> {
        fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
            serde_json::from_str(text).map_err(|e| e.to_string())
        }
        let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
        let id = file.strip_suffix(".json").ok_or("not a .json file")?.to_owned();
        match folder {
            "" if id == "library" => self.manifest = Some(parse(text)?),
            "" if id == "roles" => self.roles = parse::<Roles>(text)?.roles,
            "looks" => drop(self.looks.insert(id, parse(text)?)),
            "presets" => drop(self.presets.insert(id, parse(text)?)),
            "venues" => drop(self.venues.insert(id, parse(text)?)),
            "plans" => drop(self.plans.insert(id, parse(text)?)),
            "cues" => drop(self.cues.insert(id, parse(text)?)),
            "actions" => {
                let action: ActionDefault = parse(text)?;
                if action.action != id {
                    return Err(format!("its action is {:?}, its file {id:?}", action.action));
                }
                if !actions::ACTIONS.contains(&id.as_str()) {
                    return Err(format!("{id:?} is no live action (one of {:?})", actions::ACTIONS));
                }
                drop(self.actions.insert(id, action));
            }
            _ => return Err(format!("no kind of library file lives in {folder:?}")),
        }
        Ok(())
    }

    /// A role of the vocabulary.
    #[must_use]
    pub fn role(&self, id: &str) -> Option<&Role> {
        self.roles.iter().find(|r| r.id == id)
    }

    /// Every library item a plan or a cue file names, as `(id, used_by)`:
    /// looks, presets and effects by name (`effect/<name>`).
    #[must_use]
    pub fn references(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let fx = |out: &mut Vec<(String, String)>, choice: Option<&format::FxChoice>, by: &str| {
            if let Some(name) = choice.and_then(|c| c.name.as_ref()) {
                out.push((format!("effect/{name}"), by.to_owned()));
            }
        };
        for (id, plan) in &self.plans {
            out.push((format!("preset/{}", plan.preset), format!("plan/{id}")));
            for section in &plan.sections {
                let by = format!("plan/{id}: {}", section_name(section));
                out.push((format!("look/{}", section.look), by.clone()));
                if let Some(preset) = &section.preset {
                    out.push((format!("preset/{preset}"), by.clone()));
                }
                for choice in section.fx.values() {
                    fx(&mut out, Some(choice), &by);
                }
                for timed in &section.timed {
                    fx(&mut out, timed.fx.as_ref(), &by);
                }
            }
        }
        for (id, cues) in &self.cues {
            for cue in &cues.cues {
                fx(&mut out, cue.fx.as_ref(), &format!("cues/{id}: {}", cue.id));
            }
        }
        for (id, look) in &self.looks {
            out.push((format!("preset/{}", look.default_preset), format!("look/{id}")));
        }
        out
    }
}

/// A plan section's name: its section, else its bars.
#[must_use]
pub fn section_name(section: &format::PlanSection) -> String {
    match (&section.section, section.bars) {
        (Some(name), _) => name.clone(),
        (None, Some([from, to])) => format!("bars {from}–{to}"),
        (None, None) => "a section".to_owned(),
    }
}

/// How a venue plays a role: its own groups, or a fallback's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// The venue's groups for the role.
    Groups(Vec<String>),
    /// The venue lacks it; it plays as this fallback role's groups.
    Fallback { via: String, groups: Vec<String> },
    /// Nothing in the chain exists here: a typed `unmapped` finding.
    Unmapped,
}

/// How `venue` plays `role`, following the vocabulary's fallback chains
/// (breadth first, each role once).
#[must_use]
pub fn resolve(library: &Library, venue: &Venue, role: &str) -> Resolved {
    if let Some(groups) = venue.roles.get(role) {
        return Resolved::Groups(groups.clone());
    }
    let mut queue: std::collections::VecDeque<String> = library.role(role).map(|r| r.fallback.clone()).unwrap_or_default().into();
    let mut seen = vec![role.to_owned()];
    while let Some(next) = queue.pop_front() {
        if seen.contains(&next) {
            continue;
        }
        if let Some(groups) = venue.roles.get(&next) {
            return Resolved::Fallback {
                via: next,
                groups: groups.clone(),
            };
        }
        queue.extend(library.role(&next).map(|r| r.fallback.clone()).unwrap_or_default());
        seen.push(next);
    }
    Resolved::Unmapped
}

#[cfg(test)]
mod tests;
