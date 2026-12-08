//! The patch change kind of item (#1145): on a track, "from here, play
//! this sound", by a name in the song's vocabulary ("Verse clean"), not by
//! a processor or a patch's place. A **mapping** ([`SoundTarget`]) resolves
//! the name to whatever rig is there: the parameter to set, the value, and
//! how to show it (the patch's name and colour). In the studio it is the
//! track's own Signal fx (`patch-change-local`); a rig on another machine
//! or MIDI hardware are other mappings of the same contract (planned).
//!
//! - [`PatchChange`]: the item's fields (`sound`, and optional named
//!   values to set with it), stored like every kind's: one field per fact
//!   in [`item::KindData`], edited with the ordinary item actions (added,
//!   moved, trimmed, split by the kind-agnostic tools).
//! - **It holds until the next one**: an item's length is for drawing and
//!   editing; its end switches nothing back, as a program change.
//! - [`points`]: the rule that turns a track's patch items into stepped
//!   points on the parameters they resolve to, the same lanes envelopes
//!   become: no second automation system. An item that resolves to nothing
//!   plays nothing.
//! - [`resolve_in_profile`]: how a loaded Signal profile answers a sound:
//!   the patch of that name (else of that `stack/patch` id), its place, its
//!   name, its stack's colour.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use curve::{Point, Shape};
use item::{Item, ItemId, KindData, KindValue};
use parameters::Address;
use signal_performance::Profile;
use track::TrackId;

/// What patch change items say they are.
pub const KIND: &str = "patch";

/// The highest value a patch's place takes as a parameter (a patches
/// block's `patch`): a place is normalized over it.
pub const LAST_PLACE: f64 = signal::LAST_PATCH;

/// A patch change: the sound asked for, by name, and values to set with it.
#[derive(Clone, Debug, PartialEq)]
pub struct PatchChange {
    pub sound: String,
    /// Named values set with it (a rig's macros), plain; none for now.
    pub values: Vec<(String, f64)>,
}

impl PatchChange {
    /// A patch change asking for `sound`.
    #[must_use]
    pub fn of(sound: &str) -> PatchChange {
        PatchChange {
            sound: sound.into(),
            values: Vec::new(),
        }
    }

    /// Read from an item's fields: `sound` (text, not empty) and
    /// `value.<name>` (numbers). `None` when it isn't one.
    #[must_use]
    pub fn from_data(data: &KindData) -> Option<PatchChange> {
        let Some(KindValue::Text(sound)) = data.get("sound") else {
            return None;
        };
        if sound.trim().is_empty() {
            return None;
        }
        let mut values = Vec::new();
        for (key, value) in data.iter() {
            if let Some(name) = key.strip_prefix("value.") {
                let KindValue::Number(value) = value else { return None };
                values.push((name.into(), *value));
            }
        }
        Some(PatchChange {
            sound: sound.clone(),
            values,
        })
    }

    /// Its fields, as an item stores them.
    #[must_use]
    pub fn to_data(&self) -> KindData {
        let mut data = KindData::new();
        data.insert("sound".into(), KindValue::Text(self.sound.clone()));
        for (name, value) in &self.values {
            data.insert(alloc::format!("value.{name}"), KindValue::Number(*value));
        }
        data
    }

    /// An item of it on `track`, from `position` for `length` seconds.
    #[must_use]
    pub fn item(&self, id: ItemId, track: TrackId, position: f64, length: f64) -> Item {
        let mut item = Item::new(id, track, KIND, position, length);
        item.data = self.to_data();
        item
    }
}

/// What a sound resolves to on a rig: the parameter to set and the value
/// to set it to (normalized, as an envelope holds it), and how to show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub address: Address,
    pub value: f64,
    pub name: String,
    /// `#rrggbb`.
    pub colour: String,
}

/// A rig a patch change is mapped to. The studio's is the track's own
/// Signal fx; another machine's rig or MIDI hardware are others.
pub trait SoundTarget {
    /// What `sound` is on this rig; none when it has no such sound.
    fn resolve(&self, sound: &str) -> Option<Resolved>;
    /// Every sound this rig has, by the name an item asks for it by, in
    /// its order (a picker's list).
    fn sounds(&self) -> Vec<(String, Resolved)>;
    /// What it plays where no patch change has asked yet (a song's start,
    /// before its first): none when it has no such sound.
    fn opening(&self) -> Option<Resolved>;
}

/// A loaded profile's answer to `sound`: the patch named so (else the one
/// whose `stack/patch` id it is): its place among the profile's patches
/// (as a patches block numbers them), its name, its stack's colour.
#[must_use]
pub fn resolve_in_profile(profile: &Profile, sound: &str) -> Option<(usize, String, String)> {
    let patches = || {
        profile
            .stacks
            .iter()
            .flat_map(|stack| stack.patches.iter().map(move |patch| (stack, patch)))
            .enumerate()
    };
    let named = patches().find(|(_, (_, patch))| patch.name == sound);
    let by_id = || patches().find(|(_, (stack, patch))| signal_performance::patch_id(&stack.id.0, &patch.id.0) == sound);
    named
        .or_else(by_id)
        .map(|(place, (stack, patch))| (place, patch.name.clone(), stack.colour.clone()))
}

/// Every patch of `profile` as the sounds it offers, by name, and where
/// each is: `(name, place, colour)`.
#[must_use]
pub fn sounds_in_profile(profile: &Profile) -> Vec<(String, usize, String)> {
    profile
        .stacks
        .iter()
        .flat_map(|stack| stack.patches.iter().map(move |patch| (patch.name.clone(), stack.colour.clone())))
        .enumerate()
        .map(|(place, (name, colour))| (name, place, colour))
        .collect()
}

/// A patch's place as a patches block's `patch` value takes it, normalized.
#[must_use]
pub fn place_value(place: usize) -> f64 {
    (place as f64 / LAST_PLACE).clamp(0.0, 1.0)
}

/// The stepped points `items` (one track's, any kinds: only patch changes
/// count, muted ones don't) ask for on the parameters `target` resolves
/// them to: at each item's start, the value, held to the next; before the
/// first, the target's opening sound (from the song's start). By
/// parameter, each in time order. An item asking for a sound the target
/// hasn't plays nothing.
#[must_use]
pub fn points<'a>(items: impl IntoIterator<Item = &'a Item>, target: &dyn SoundTarget) -> BTreeMap<Address, Vec<Point>> {
    let mut lanes: BTreeMap<Address, Vec<Point>> = BTreeMap::new();
    for item in items {
        if item.kind != KIND || item.muted {
            continue;
        }
        let Some(change) = PatchChange::from_data(&item.data) else {
            continue;
        };
        let Some(resolved) = target.resolve(&change.sound) else { continue };
        lanes.entry(resolved.address).or_default().push(Point {
            at: item.position,
            value: resolved.value,
            shape: Shape::Square,
            tension: 0.0,
        });
    }
    for points in lanes.values_mut() {
        points.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    if let Some(opening) = target.opening()
        && let Some(points) = lanes.get_mut(&opening.address)
        && points.first().is_some_and(|first| first.at > 0.0)
    {
        points.insert(
            0,
            Point {
                at: 0.0,
                value: opening.value,
                shape: Shape::Square,
                tension: 0.0,
            },
        );
    }
    lanes
}
