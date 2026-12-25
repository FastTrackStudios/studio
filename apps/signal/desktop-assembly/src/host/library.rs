//! The rigs in Signal's home, from Home: listed with when each was last
//! open, copied, renamed, and deleted to a trash they come back from.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use signal_pages::RigCard;
use signal_performance::{Profile, free_name};
use signal_performance_store::{load_profile, profile_path_in, save_profile, starter_named};

use super::Desktop;
use super::open::STARTERS;
use super::working_copy::{OPEN, WorkingCopy, write_whole};

/// What Home knows of the rigs besides their files, in Signal's home.
const RIGS: &str = "rigs.json";
/// Where deleted rigs go, each deletion a folder of its own.
const TRASH: &str = "trash";
/// The changes a deleted rig had and hadn't saved, beside it there.
const CHANGES: &str = "changes";

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Known {
    /// When each was last opened, seconds since 1970.
    opened: BTreeMap<String, u64>,
    /// Starters deleted: not offered again.
    gone: BTreeSet<String>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn known(home: &Path) -> Known {
    std::fs::read(home.join(RIGS))
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

fn know(home: &Path, change: impl FnOnce(&mut Known)) {
    let mut known = known(home);
    change(&mut known);
    if let Err(why) = write_whole(&home.join(RIGS), &known) {
        tracing::warn!(%why, "signal: what Home knows of the rigs wasn't written");
    }
}

/// Rig `name` is open now.
pub(super) fn opened(home: &Path, name: &str) {
    know(home, |known| {
        known.opened.insert(name.to_owned(), now_secs());
    });
}

/// The rigs' names: those saved, then the starters with no file yet.
pub(super) fn names(home: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(home.join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    let gone = known(home).gone;
    for starter in STARTERS {
        if !gone.contains(starter) && !names.iter().any(|name| name == starter) {
            names.push(starter.to_owned());
        }
    }
    names
}

fn read(home: &Path, name: &str) -> Option<Profile> {
    let path = profile_path_in(home, name);
    if path.is_file() {
        load_profile(path).ok()
    } else {
        STARTERS.contains(&name).then(|| starter_named(home, name))
    }
}

/// The rigs, those opened last first, then by name.
pub(super) fn cards(home: &Path) -> Vec<RigCard> {
    let opened = known(home).opened;
    let mut cards: Vec<RigCard> = names(home)
        .into_iter()
        .map(|name| {
            let profile = read(home, &name);
            RigCard {
                opened: opened.get(&name).copied(),
                stacks: profile.map_or_else(Vec::new, |profile| {
                    profile
                        .stacks
                        .iter()
                        .map(|stack| (stack.name.clone(), stack.patches.len()))
                        .collect()
                }),
                name,
            }
        })
        .collect();
    cards.sort_by_key(|card| (std::cmp::Reverse(card.opened), card.name.to_lowercase()));
    cards
}

/// `name` as a new rig's, or why it can't be.
pub(super) fn new_name(home: &Path, name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("A rig needs a name".to_owned());
    }
    if name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return Err("A rig's name has no / \\ or : and doesn't start with a dot".to_owned());
    }
    // As the disk has it too: one that folds case has "école" for "École".
    if names(home).iter().any(|taken| taken.to_lowercase() == name.to_lowercase()) || profile_path_in(home, &name).exists() {
        return Err(format!("There's a rig named {name} already"));
    }
    Ok(name)
}

fn kept_path(home: &Path, name: &str) -> PathBuf {
    home.join(OPEN).join(format!("{name}.json"))
}

fn words(why: impl std::fmt::Display) -> String {
    format!("Not done: {why}")
}

impl Desktop {
    /// A copy of rig `name`, as it's edited now. Its name.
    pub(super) fn copy_rig(&self, name: &str) -> Result<String, String> {
        let open = self.state.borrow().tabs.named(name).map(|open| open.copy.now());
        let mut profile = open
            // Closed with changes not saved: what its tab would show.
            .or_else(|| self.unsaved_copy(name).map(|copy| copy.now()))
            .or_else(|| read(&self.home, name))
            .ok_or_else(|| format!("{name} doesn't read"))?;
        let taken = names(&self.home);
        profile.name = free_name(name, &taken.iter().map(String::as_str).collect::<Vec<_>>());
        save_profile(profile_path_in(&self.home, &profile.name), &profile).map_err(words)?;
        Ok(profile.name)
    }

    /// Rig `name` called `to` from now on: its file, its changes not saved,
    /// its tab, and the songs that name it.
    pub(super) fn move_rig(&self, name: &str, to: &str) -> Result<(), String> {
        let to = if to.trim().to_lowercase() == name.to_lowercase() && to.trim() != name {
            // Only its capitals change: the name is its own.
            to.trim().to_owned()
        } else {
            new_name(&self.home, to)?
        };
        let open = self.state.borrow().tabs.named(name).map(|open| {
            open.copy.flush();
            open.id
        });
        let mut profile = read(&self.home, name).ok_or_else(|| format!("{name} doesn't read"))?;
        let (from, into) = (profile_path_in(&self.home, name), profile_path_in(&self.home, &to));
        if from.is_file() {
            std::fs::rename(&from, &into).map_err(words)?;
        }
        profile.name.clone_from(&to);
        save_profile(&into, &profile).map_err(words)?;
        let kept = kept_path(&self.home, name);
        if kept.is_file() {
            let moved = WorkingCopy::named(&kept, &to).and_then(|copy| write_whole(&kept_path(&self.home, &to), &copy));
            match moved {
                Ok(()) if to.to_lowercase() != name.to_lowercase() => {
                    let _ = std::fs::remove_file(&kept);
                }
                Ok(()) => {}
                Err(why) => tracing::warn!(%why, "signal: a renamed rig's changes stay under its old name"),
            }
        }
        know(&self.home, |known| {
            if let Some(at) = known.opened.remove(name) {
                known.opened.insert(to.clone(), at);
            }
            if STARTERS.contains(&name) {
                known.gone.insert(name.to_owned());
            }
        });
        if super::remembered_rig(&self.home).as_deref() == Some(name) {
            super::remember_rig(&self.home, &to);
        }
        let mut state = self.state.borrow_mut();
        // One that doesn't read names no rig, and is left alone.
        let mut sheet = super::read_sheet(&self.home);
        let mut named = false;
        for overrides in sheet.overrides.values_mut() {
            if overrides
                .profile
                .as_deref()
                .is_some_and(|profile| profile.eq_ignore_ascii_case(name))
            {
                overrides.profile = Some(to.clone());
                named = true;
            }
        }
        if named {
            match super::save_sheet(&self.home, &sheet) {
                Ok(()) => state.sheet = sheet,
                Err(why) => tracing::warn!(%why, "signal: the songs still name the rig as it was"),
            }
        }
        if let Some(id) = open {
            state.tabs.renamed(id, &to);
            self.tabs_changed(&mut state);
        }
        Ok(())
    }

    /// The rigs renamed on their own pages renamed in the library too.
    pub(super) fn follow_renames(&self) {
        let renames = self.state.borrow().tabs.renames();
        for (id, name, to) in renames {
            if let Err(why) = self.move_rig(&name, &to) {
                tracing::warn!(%why, %name, "signal: the rig keeps its name");
                self.state.borrow_mut().tabs.keep_name(id);
            }
        }
    }

    /// Rig `name` to the trash, its tab closed: what [`Self::untrash`]
    /// brings it back by.
    pub(super) fn trash(&self, name: &str) -> Result<String, String> {
        {
            let mut state = self.state.borrow_mut();
            if let Some(id) = state.tabs.named(name).map(|open| {
                open.copy.flush();
                open.id
            }) {
                state.tabs.close(id);
                self.tabs_changed(&mut state);
            }
        }
        let trash = self.home.join(TRASH);
        let at = now_secs();
        let bin = (0..)
            .map(|n| format!("{at}-{n}"))
            .find(|bin| !trash.join(bin).exists())
            .unwrap_or_default();
        let folder = trash.join(&bin);
        std::fs::create_dir_all(folder.join(CHANGES)).map_err(words)?;
        let file = format!("{name}.json");
        let from = profile_path_in(&self.home, name);
        if from.is_file() {
            std::fs::rename(&from, folder.join(&file)).map_err(words)?;
        }
        let kept = kept_path(&self.home, name);
        if kept.is_file() {
            std::fs::rename(&kept, folder.join(CHANGES).join(&file)).map_err(words)?;
        }
        if STARTERS.contains(&name) {
            know(&self.home, |known| {
                known.gone.insert(name.to_owned());
            });
        }
        Ok(format!("{bin}/{name}"))
    }

    /// The rig deleted as `bin` ([`Self::trash`]) back where it was.
    pub(super) fn untrash(&self, bin: &str) -> Result<(), String> {
        let (folder, name) = bin.split_once('/').ok_or_else(|| "It isn't in the trash".to_owned())?;
        let folder = self.home.join(TRASH).join(folder);
        let file = format!("{name}.json");
        for (from, into) in [
            (folder.join(&file), profile_path_in(&self.home, name)),
            (folder.join(CHANGES).join(&file), kept_path(&self.home, name)),
        ] {
            if into.exists() {
                return Err(format!("There's a rig named {name} already"));
            }
            if from.is_file() {
                std::fs::rename(from, into).map_err(words)?;
            }
        }
        know(&self.home, |known| {
            known.gone.remove(name);
        });
        Ok(())
    }
}
