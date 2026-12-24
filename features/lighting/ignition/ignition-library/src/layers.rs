//! Factory and user: how the library is installed, overridden and updated
//! (docs/ignition/README.md, "Where the library lives and how it updates").
//!
//! The factory library is in the binary ([`crate::FILES`], and the effects'
//! `light_effect_library::shipped::FILES`), so installing or updating Studio
//! replaces it wholesale and nobody can edit it. The user's items are files
//! in `<data dir>/studio/lighting/{effects,looks,presets}` that shadow a
//! factory item of the same id. These are the pure parts: an item's
//! fingerprint, the inventory of a library, what an update changed, an
//! item's origin, and the findings for references an update removed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// A stable fingerprint of a file's text (FNV-1a, 64 bits, hex): the same
/// on every machine and build, so a stored one can be compared later.
#[must_use]
pub fn fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// An item's id across kinds: `look/cinematic-hang`, `preset/night`,
/// `effect/glimmer`, from its path in the library (`looks/x.json`,
/// `x.luau` for an effect).
#[must_use]
pub fn item_id(path: &str) -> Option<String> {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    if let Some(effect) = file.strip_suffix(".luau") {
        return (!effect.starts_with('_')).then(|| format!("effect/{}", effect.replace('-', " ")));
    }
    let stem = file.strip_suffix(".json")?;
    let kind = match folder {
        "looks" => "look",
        "presets" => "preset",
        "venues" => "venue",
        "plans" => "plan",
        "cues" => "cues",
        "actions" => "action",
        "" if stem == "roles" => return Some("roles".to_owned()),
        _ => return None,
    };
    Some(format!("{kind}/{stem}"))
}

/// What a library holds: its version and every item's fingerprint. Studio
/// keeps the factory's as it last saw it (`lighting/factory-seen.json`) to
/// say what an update changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Inventory {
    pub version: String,
    pub items: BTreeMap<String, String>,
}

impl Inventory {
    /// The inventory of these files (path, text), at `version`.
    #[must_use]
    pub fn of<'a>(version: &str, files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Inventory {
        let items = files
            .into_iter()
            .filter_map(|(path, text)| Some((item_id(path)?, fingerprint(text))))
            .collect();
        Inventory {
            version: version.to_owned(),
            items,
        }
    }
}

/// What an update did to the factory library.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Update {
    pub from: String,
    pub to: String,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl Update {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// From the factory last seen to the factory installed now.
#[must_use]
pub fn update(seen: &Inventory, now: &Inventory) -> Update {
    let mut out = Update {
        from: seen.version.clone(),
        to: now.version.clone(),
        ..Update::default()
    };
    for (id, print) in &now.items {
        match seen.items.get(id) {
            None => out.added.push(id.clone()),
            Some(old) if old != print => out.changed.push(id.clone()),
            Some(_) => {}
        }
    }
    out.removed = seen.items.keys().filter(|id| !now.items.contains_key(*id)).cloned().collect();
    out
}

/// Where an item comes from, as the pages and the reference show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Shipped, untouched.
    Factory,
    /// The user's own: no factory item has its id.
    User,
    /// The user's copy shadows the factory item it was made from.
    Override,
    /// The user's copy shadows a factory item that has changed since the
    /// copy was made: worth a look (keep mine, take theirs, or merge).
    OverrideStale,
}

/// An item's origin: `factory` is the factory item's fingerprint now,
/// `user` whether the user layer has one, `based_on` the factory
/// fingerprint the user copy was made from (`lighting/overrides.json`;
/// `None` when it was never recorded, which reads as up to date).
#[must_use]
pub fn origin(factory: Option<&str>, user: bool, based_on: Option<&str>) -> Origin {
    match (factory, user) {
        (None, _) => Origin::User,
        (Some(_), false) => Origin::Factory,
        (Some(now), true) => match based_on {
            Some(then) if then != now => Origin::OverrideStale,
            _ => Origin::Override,
        },
    }
}

/// The ids the layered library answers: the factory's, with the user's
/// laid over (a user item of the same id wins, so its id appears once).
#[must_use]
pub fn layered(factory: &Inventory, user: &BTreeSet<String>) -> BTreeSet<String> {
    factory.items.keys().cloned().chain(user.iter().cloned()).collect()
}

/// A reference nothing answers any more: typed, never a crash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The id asked for (`look/riff-hammer`, `effect/dtla glow`).
    pub item: String,
    /// What asked (`plan/template-rock-song: Intro`).
    pub used_by: String,
    /// `removed` (the factory had it and an update took it away) or
    /// `unknown` (nothing ever had it).
    pub why: String,
    /// What plays instead.
    pub fallback: String,
}

/// The findings for references (`(id, used_by)`) the layered library
/// doesn't answer; `was` is the factory as last seen, to tell an item an
/// update removed from one that never was.
#[must_use]
pub fn unanswered(references: &[(String, String)], answers: &BTreeSet<String>, was: &Inventory) -> Vec<Finding> {
    references
        .iter()
        .filter(|(id, _)| !answers.contains(id))
        .map(|(id, used_by)| {
            let removed = was.items.contains_key(id);
            let fallback = if id.starts_with("look/") {
                "the section keeps the look playing before it"
            } else if id.starts_with("preset/") {
                "the look's default preset"
            } else {
                "nothing: the action or cue is skipped"
            };
            Finding {
                item: id.clone(),
                used_by: used_by.clone(),
                why: if removed { "removed" } else { "unknown" }.to_owned(),
                fallback: fallback.to_owned(),
            }
        })
        .collect()
}
