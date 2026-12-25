//! [`EffectLibrary`] over the shipped effect library and a user folder.
//!
//! Every action first reads what changed in the folder (a person editing
//! a file by hand is seen at the next action, and by the lights at the
//! next [`FolderLibrary::poll`]). A write is loaded on its own first: a
//! file that doesn't load is refused with its line and never written, so
//! the version playing stays.

/// The library laid over a stage: its own crate, pure, so a library
/// (Ignition's engine) can lay it too.
pub use effect_library_show as show;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use effect_library::{
    Answer, EffectFile, EffectLibrary, EffectLibraryAction as A, EffectLibraryError as E, EffectSummary, EntryKind, Origin,
};
use light_effect_library::folder::{Change, Watch};
use light_effect_library::{Effect, Library, Loaded, file_of};

/// The shipped library with a user folder over it.
pub struct FolderLibrary {
    folder: PathBuf,
    state: Mutex<State>,
    last_good: show::LastGood,
}

struct State {
    library: Library,
    watch: Watch,
    /// What an action's own look at the folder found, kept for the next
    /// [`FolderLibrary::poll`]: the lights are made again from what poll
    /// answers, so a change an action saw first must still reach them.
    unseen: Vec<Change>,
}

impl FolderLibrary {
    /// The shipped library, with `folder`'s files over it.
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        let folder = folder.into();
        let mut library = Library::shipped();
        let mut watch = Watch::new(&folder);
        watch.poll(&mut library);
        Self {
            folder,
            state: Mutex::new(State {
                library,
                watch,
                unseen: Vec::new(),
            }),
            last_good: show::LastGood::default(),
        }
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// What changed in the folder since the last poll, read: including
    /// what an action read first (a `list_effect_files` that saw a new
    /// file before the watcher did).
    pub fn poll(&self) -> Vec<Change> {
        let mut state = self.lock();
        let State { library, watch, unseen } = &mut *state;
        let mut changes = std::mem::take(unseen);
        changes.extend(watch.poll(library));
        changes
    }

    /// Its per-frame effects' last good frames, kept while it is open.
    #[must_use]
    pub fn last_good(&self) -> &show::LastGood {
        &self.last_good
    }

    /// Runs `with` on the library as it plays now.
    pub fn with<T>(&self, with: impl FnOnce(&mut Library) -> T) -> T {
        with(&mut self.lock().library)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn origin(&self, name: &str) -> Origin {
        if self.folder.join(file_of(name)).exists() {
            Origin::User
        } else {
            Origin::Shipped
        }
    }

    fn summary(&self, library: &Library, effect: &Effect) -> EffectSummary {
        EffectSummary {
            name: effect.name.clone(),
            kind: kind_of(effect),
            origin: self.origin(&effect.name),
            family: effect.family.clone(),
            about: effect.about.clone(),
            params: effect.params.keys().cloned().collect(),
            tags: effect.selectable_tags(),
            not_portable: effect.not_portable.clone(),
            alias: effect.alias.clone(),
            error: library.errors().find(|e| e.effect == effect.name).map(ToString::to_string),
            plays: true,
        }
    }

    /// Every entry of the kind asked for and, with the effects, each file
    /// that has never loaded (`plays: false`, with its error).
    fn list(&self, library: &Library, presets: bool) -> Answer {
        let good = library.entries().filter(|e| e.preset == presets).map(|e| self.summary(library, e));
        let broken = library
            .errors()
            .filter(|e| !presets && library.effect(&e.effect).is_none())
            .map(|e| EffectSummary {
                name: e.effect.clone(),
                kind: EntryKind::Recipe,
                origin: self.origin(&e.effect),
                family: String::new(),
                about: String::new(),
                params: Vec::new(),
                tags: Vec::new(),
                not_portable: None,
                alias: None,
                error: Some(e.to_string()),
                plays: false,
            });
        Answer::List(good.chain(broken).collect())
    }

    fn read(&self, library: &Library, name: &str, presets: bool) -> Result<Answer, E> {
        let effect = entry(library, name, presets)?;
        Ok(Answer::File(EffectFile {
            name: name.to_string(),
            kind: kind_of(effect),
            origin: self.origin(name),
            source: library.source(name).unwrap_or_default().to_string(),
        }))
    }

    fn write(&self, library: &mut Library, name: &str, source: &str, presets: bool, create: bool) -> Result<Answer, E> {
        match (library.effect(name), create) {
            (Some(_), true) => return Err(E::Taken { name: name.into() }),
            (Some(_), false) => {
                entry(library, name, presets)?;
            }
            (None, false) => return Err(E::NotFound { name: name.into() }),
            (None, true) => {}
        }
        // Loaded on its own first, against the same modules.
        let mut trial = Library::default();
        for module in library.modules() {
            trial.set_module(module, library.module(module).unwrap_or_default());
        }
        if let Loaded::Kept(why) = trial.load(name, source) {
            return Err(E::DoesNotLoad {
                name: name.into(),
                line: why.line,
                message: why.message,
            });
        }
        let is = trial.effect(name).map_or(EntryKind::Recipe, kind_of);
        if (is == EntryKind::Matricks) != presets {
            let asked = if presets { EntryKind::Matricks } else { EntryKind::Recipe };
            return Err(E::WrongKind {
                name: name.into(),
                is,
                asked,
            });
        }
        std::fs::create_dir_all(&self.folder).map_err(storage)?;
        // Beside it first: a full disk must not leave the effect empty.
        let file = self.folder.join(file_of(name));
        // One here that doesn't load, edited by hand, is someone's work: kept beside.
        let is_loaded = |there: &[u8]| Some(there) == library.source(name).map(str::as_bytes);
        match std::fs::read(&file) {
            Ok(there) if !is_loaded(&there) => {
                let aside = (1..)
                    .map(|n| self.folder.join(format!("{}.unread-{n}", file_of(name))))
                    .find(|aside| !aside.exists())
                    .expect("a free name");
                std::fs::write(aside, there).map_err(storage)?;
            }
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => return Err(storage(why)),
            _ => {}
        }
        let part = file.with_extension("part");
        std::fs::write(&part, source)
            .and_then(|()| std::fs::rename(&part, &file))
            .inspect_err(|_| _ = std::fs::remove_file(&part))
            .map_err(storage)?;
        library.load(name, source);
        self.read(library, name, presets)
    }
}

impl EffectLibrary for FolderLibrary {
    fn execute(&self, action: &A) -> Result<Answer, E> {
        action.check()?;
        let mut state = self.lock();
        let State { library, watch, unseen } = &mut *state;
        unseen.extend(watch.poll(library));
        match action {
            A::ListEffectFiles => Ok(self.list(library, false)),
            A::ListMatricksPresets => Ok(self.list(library, true)),
            A::ReadEffectFile { name } => self.read(library, name, false),
            A::ReadMatricksPreset { name } => self.read(library, name, true),
            A::CreateEffectFile { name, source } => self.write(library, name, source, false, true),
            A::UpdateEffectFile { name, source } => self.write(library, name, source, false, false),
            A::CreateMatricksPreset { name, source } => self.write(library, name, source, true, true),
            A::UpdateMatricksPreset { name, source } => self.write(library, name, source, true, false),
        }
    }
}

/// The entry `name`, if it is the kind asked for.
fn entry<'a>(library: &'a Library, name: &str, presets: bool) -> Result<&'a Effect, E> {
    let effect = library.effect(name).ok_or_else(|| E::NotFound { name: name.into() })?;
    if effect.preset != presets {
        let asked = if presets { EntryKind::Matricks } else { EntryKind::Recipe };
        return Err(E::WrongKind {
            name: name.into(),
            is: kind_of(effect),
            asked,
        });
    }
    Ok(effect)
}

fn kind_of(effect: &Effect) -> EntryKind {
    if effect.preset {
        EntryKind::Matricks
    } else if effect.phaser.is_some() {
        EntryKind::Phaser
    } else if effect.per_frame {
        EntryKind::Frame
    } else {
        EntryKind::Recipe
    }
}

fn storage(why: std::io::Error) -> E {
    E::Storage { why: why.to_string() }
}

#[cfg(test)]
mod tests;
