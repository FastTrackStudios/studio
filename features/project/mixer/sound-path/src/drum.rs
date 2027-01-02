//! Which drum a track plays, by its name and its folders', so a mic, its
//! sample and a third layer are seen together.

use edit_classes_dsp::{class_of_any_token, class_of_name, is_group_folder, is_key_name, is_parked_name, presets};
use editing::{ClassSpec, Preset};
use track::{TrackId, Tracks};

/// The drum `track` plays (`Snare`, `Tom 1`): what the nearest folder that
/// names one says, or its own name. A tom's number is taken from wherever it
/// is. None for what isn't one drum: a cymbal's mics are heard together with
/// the kit, and no name outside a kit is read by a letter alone.
#[must_use]
pub fn drum_of(tracks: &Tracks, track: TrackId) -> Option<String> {
    let preset = presets::drums();
    let names = tracks.names(track);
    let kit = names.iter().skip(1).position(|name| is_group_folder(&preset, name));
    // Its own name, then its folders' up to the kit's own.
    let names = &names[..kit.map_or(names.len(), |at| at + 1)];
    let (own, folders) = names.split_first()?;
    if is_group_folder(&preset, own) {
        return None;
    }
    let claims = |name: &str| class_of(&preset, name, kit.is_some());
    let class = folders.iter().find_map(|name| claims(name)).or_else(|| claims(own))?;
    if !class.detects {
        return None;
    }
    if preset.lane_of(&class.label).0 != presets::TOMS {
        return Some(class.label.0.clone());
    }
    names.iter().find_map(|name| tom_number(name)).map_or_else(
        // A tom with no number, by the name nearest to it that says tom.
        || {
            let named = names.iter().find(|name| name.to_lowercase().contains("tom"))?;
            Some((*named).to_owned())
        },
        |n| Some(format!("Tom {n}")),
    )
}

fn class_of<'a>(preset: &'a Preset, name: &str, in_a_kit: bool) -> Option<&'a ClassSpec> {
    let lower = name.to_lowercase();
    // `Bottom` is no tom.
    let lower = lower.replace("bottom", "");
    if in_a_kit {
        return class_of_name(preset, &lower);
    }
    preset
        .classes
        .iter()
        .find(|class| class.contains.iter().any(|word| lower.contains(word.as_str())))
}

/// `T2`, `Tom 2`, `Tom2`: 2.
fn tom_number(name: &str) -> Option<u32> {
    let drums = presets::drums();
    if let Some(n) = class_of_any_token(&drums, name).and_then(|class| class.label.0.strip_prefix("Tom ")?.parse().ok()) {
        return Some(n);
    }
    let lower = name.to_lowercase().replace("bottom", "");
    let after = &lower[lower.find("tom")? + 3..];
    let digits: String = after
        .trim_start_matches([' ', '-', '_'])
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Whether `track` is a trigger or a parked take: no sound of the drum's.
#[must_use]
pub fn is_only_heard_by_effects(tracks: &Tracks, track: TrackId) -> bool {
    let preset = presets::drums();
    tracks
        .get(track)
        .is_some_and(|track| is_key_name(&preset, &track.name) || is_parked_name(&preset, &track.name))
}
