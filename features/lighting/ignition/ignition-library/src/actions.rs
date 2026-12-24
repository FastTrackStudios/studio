//! The generic live actions (docs/ignition/README.md, "The generic
//! actions"): Hit, Fill, Build, Stop Groove, Stop and Ending for a look
//! that says nothing of its own for one. Which applies is resolved at
//! lookup time: the look's own palette for the action, else the user
//! layer's generic action, else the factory's (`library/actions/`).

use std::collections::BTreeMap;

use crate::format::{ActionDefault, Band, Look, NamedBand};

/// Generic actions by action: a layer's (`Library::actions`).
pub type Actions = BTreeMap<String, ActionDefault>;

/// The live actions a generic one can stand in for, in the console's order.
pub const ACTIONS: [&str; 6] = ["hit", "fill", "build", "stop-groove", "stop", "ending"];

/// Where an action's definition came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The look's own palette for it.
    Look,
    /// The person's generic action (`<data dir>/studio/lighting/actions/`).
    User,
    /// The factory's generic action (`library/actions/`).
    Factory,
}

impl Source {
    /// What a button says of it: nothing for the look's own.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Source::Look => "",
            Source::User => "Mine",
            Source::Factory => "Generic",
        }
    }
}

/// What an action plays: the look's own palette, or a generic action.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Resolved<'a> {
    Look(&'a [Band]),
    Generic { source: Source, action: &'a ActionDefault },
}

impl Resolved<'_> {
    #[must_use]
    pub const fn source(&self) -> Source {
        match self {
            Resolved::Look(_) => Source::Look,
            Resolved::Generic { source, .. } => *source,
        }
    }
}

/// `action` (one of [`ACTIONS`]) in `look`: its own palette when it has
/// one for it (Stop Groove is never a look's: it freezes what plays),
/// else `user`'s generic action, else `factory`'s.
#[must_use]
pub fn resolve<'a>(look: Option<&'a Look>, user: &'a Actions, factory: &'a Actions, action: &str) -> Option<Resolved<'a>> {
    if let Some(bands) = look.and_then(|l| l.palettes.get(action)).filter(|b| !b.is_empty()) {
        return Some(Resolved::Look(bands));
    }
    generic(user, factory, action)
}

/// The generic `action`: `user`'s, else `factory`'s.
#[must_use]
pub fn generic<'a>(user: &'a Actions, factory: &'a Actions, action: &str) -> Option<Resolved<'a>> {
    if let Some(mine) = user.get(action) {
        return Some(Resolved::Generic {
            source: Source::User,
            action: mine,
        });
    }
    factory.get(action).map(|action| Resolved::Generic {
        source: Source::Factory,
        action,
    })
}

/// The band of `bands` at `energy`: the last whose range holds it (the
/// heavier wins at an overlap), else the nearest.
#[must_use]
pub fn band_at(bands: &[Band], energy: f32) -> Option<&Band> {
    nearest(bands, energy, |b| b.energy)
}

/// The named effects of `action` at `energy`, and their weight.
#[must_use]
pub fn named_at(action: &ActionDefault, energy: f32) -> Option<&NamedBand> {
    nearest(&action.effects, energy, |b| b.energy)
}

fn nearest<T>(bands: &[T], energy: f32, range: impl Fn(&T) -> [f32; 2]) -> Option<&T> {
    let energy = energy.clamp(0.0, 1.0);
    let away = |b: &T| {
        let [from, to] = range(b);
        if energy < from { from - energy } else { (energy - to).max(0.0) }
    };
    bands
        .iter()
        .rev()
        .find(|b| away(b) == 0.0)
        .or_else(|| bands.iter().min_by(|a, b| away(a).total_cmp(&away(b))))
}

/// The user layer's generic actions from its files (`<action>.json`, text):
/// the ones that read, and why each other one didn't.
#[must_use]
pub fn read_user<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> (Actions, Vec<crate::FileError>) {
    let mut out = Actions::new();
    let mut errors = Vec::new();
    for (file, text) in files {
        let path = format!("actions/{file}");
        match crate::Library::read([(path.as_str(), text)]) {
            Ok(read) => out.extend(read.actions),
            Err(mut why) => errors.append(&mut why),
        }
    }
    (out, errors)
}

/// The user layer's folder in `data` (the platform's data folder):
/// `<data>/studio/lighting/actions`, beside the user's effects.
#[must_use]
pub fn user_folder(data: &std::path::Path) -> std::path::PathBuf {
    data.join("studio").join("lighting").join("actions")
}

/// The user layer's generic actions in `folder` (none when it isn't there):
/// [`read_user`] of its `.json` files.
#[must_use]
pub fn read_user_folder(folder: &std::path::Path) -> (Actions, Vec<crate::FileError>) {
    let mut files: Vec<(String, String)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(entry.path()).ok()?;
            name.ends_with(".json").then_some((name, text))
        })
        .collect();
    files.sort();
    read_user(files.iter().map(|(n, t)| (n.as_str(), t.as_str())))
}
