//! Reading a group's tracks by name against a [`Preset`]: which class a
//! track or folder is the source for, which lane it is drawn in, which
//! folder is the whole group, whether a track is a key track or parked —
//! and the presets shipped as data ([`presets`]), the drums first.
//!
//! Ported from old Studio's `daw-edit/src/drums.rs` (`drum_family`,
//! `kit_role`, `folder_role`, `score_kit`, `is_trigger_name`, `tom_number`,
//! `is_unused_name` at `6985ad98f`), where the words were code. Here they
//! are the preset's: the same rules read any material's names.

pub mod presets;

use editing::{ClassLabel, ClassSpec, Preset};

/// A name's tokens, lower case, split at spaces, dashes and (with
/// `underscore`) underscores.
fn tokens(name: &str, underscore: bool) -> impl Iterator<Item = String> + '_ {
    name.split(move |c| c == ' ' || c == '-' || (underscore && c == '_'))
        .map(str::to_ascii_lowercase)
        .filter(|t| !t.is_empty())
}

/// The class a name is, by the preset's words (`drum_family`, `drums.rs:55`):
/// the name's **first** token against every class's tokens first and
/// exactly (a single letter matched by substring would claim half the
/// names), then each class's `contains` words in the preset's order.
#[must_use]
pub fn class_of_name<'a>(preset: &'a Preset, name: &str) -> Option<&'a ClassSpec> {
    let head = tokens(name, false).next().unwrap_or_default();
    if let Some(class) = preset.classes.iter().find(|c| c.tokens.iter().any(|t| *t == head)) {
        return Some(class);
    }
    let lower = name.to_ascii_lowercase();
    preset
        .classes
        .iter()
        .find(|c| c.contains.iter().any(|w| lower.contains(w.as_str())))
}

/// The class whose token appears **anywhere** in a name: which member a
/// track is when the name puts it last (`tom_number`, `drums.rs:283`: `Close
/// T2` is tom 2).
#[must_use]
pub fn class_of_any_token<'a>(preset: &'a Preset, name: &str) -> Option<&'a ClassSpec> {
    tokens(name, true).find_map(|t| preset.classes.iter().find(|c| c.tokens.contains(&t)))
}

/// Whether a folder name is the whole group itself (`is_kit_folder`).
#[must_use]
pub fn is_group_folder(preset: &Preset, name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    preset.group_folders.iter().any(|f| *f == n)
}

/// The lane a folder name claims for everything under it, if any
/// (`folder_role`, `drums.rs:213`): its class's lane, or a word only the
/// fallback class knows.
#[must_use]
pub fn folder_lane<'a>(preset: &'a Preset, name: &str) -> Option<&'a ClassLabel> {
    class_of_name(preset, name).map(|c| preset.lane_of(&c.label))
}

/// The lane of a track, given its name and its folders **nearest first**
/// (`kit_role`, `drums.rs:249`): the hierarchy wins over the name (a track
/// called `Trig` under `Snare` is the snare's), the group's own folder
/// claims nothing, and a name nothing claims is the fallback's.
#[must_use]
pub fn lane_of_track<'a>(preset: &'a Preset, name: &str, folders_nearest_first: &[&str]) -> Option<&'a ClassLabel> {
    for folder in folders_nearest_first {
        if is_group_folder(preset, folder) {
            break;
        }
        if let Some(lane) = folder_lane(preset, folder) {
            return Some(lane);
        }
    }
    folder_lane(preset, name).or(preset.fallback.as_ref())
}

/// Whether a lane's events are detected and edited there (`LaneRole::detects`).
#[must_use]
pub fn detects(preset: &Preset, lane: &ClassLabel) -> bool {
    preset.classes.iter().any(|c| preset.lane_of(&c.label) == lane && c.detects)
}

/// Whether a lane draws each member in its own row (`splits_members`).
#[must_use]
pub fn splits_members(preset: &Preset, lane: &ClassLabel) -> bool {
    preset.classes.iter().any(|c| preset.lane_of(&c.label) == lane && c.splits_members)
}

/// Every lane, top to bottom: each class's lane once, by its class's
/// `order` (`LaneRole::ALL`).
#[must_use]
pub fn lanes(preset: &Preset) -> Vec<ClassLabel> {
    let mut classes: Vec<&ClassSpec> = preset.classes.iter().collect();
    classes.sort_by_key(|c| c.order);
    let mut out: Vec<ClassLabel> = Vec::new();
    for class in classes {
        let lane = preset.lane_of(&class.label).clone();
        if !out.contains(&lane) {
            out.push(lane);
        }
    }
    out
}

/// Whether a track is a key track: one of the preset's key words as a
/// whole token (`is_trigger_name`: `Trigate` is no trigger).
#[must_use]
pub fn is_key_name(preset: &Preset, name: &str) -> bool {
    tokens(name, true).any(|t| preset.key_tokens.contains(&t))
}

/// Whether a track is parked: drawn faded, left out of detection
/// (`is_unused_name`).
#[must_use]
pub fn is_parked_name(preset: &Preset, name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    preset.parked.iter().any(|w| n.contains(w.as_str()))
}

/// How much a folder looks like a whole group of this material, for
/// picking between several named like one (`KitScore`, `drums.rs:160`): a
/// session carries a `Drums` folder of the tracked kit and another of
/// printed stems, told apart only by shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GroupScore {
    /// Distinct detected lanes present. The fallback's doesn't count.
    pub lanes: usize,
    /// Descendant folders that claim a detected lane.
    pub sub_folders: usize,
    /// Leaf tracks beneath it, the final tie-break.
    pub members: usize,
}

/// Score a candidate folder from its descendants, each `(name, is_folder)`.
#[must_use]
pub fn score_group(preset: &Preset, descendants: &[(&str, bool)]) -> GroupScore {
    let mut seen: Vec<&ClassLabel> = Vec::new();
    let mut sub_folders = 0usize;
    let mut members = 0usize;
    for (name, is_folder) in descendants {
        let lane = folder_lane(preset, name).filter(|l| detects(preset, l));
        if *is_folder {
            if lane.is_some() {
                sub_folders = sub_folders.saturating_add(1);
            }
        } else {
            members = members.saturating_add(1);
        }
        if let Some(lane) = lane
            && !seen.contains(&lane)
        {
            seen.push(lane);
        }
    }
    GroupScore {
        lanes: seen.len(),
        sub_folders,
        members,
    }
}

#[cfg(test)]
mod tests;
