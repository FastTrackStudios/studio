//! The sound packs on this computer.

use std::path::{Path, PathBuf};

use sound_layers::{Articulation, Sound};
use studio_utils::home;

use crate::Why;

/// Where the drum packs are in the Signal home:
/// `<library>/Packs/<kind>/<sound>.signalpack`.
const DRUMS: &str = "Libraries/Drum Kits";

/// The drum sounds on this computer, by library, kind and name. Reads
/// folders, from a drive that may be slow: not on a screen's thread.
#[must_use]
pub fn drum_sounds() -> Vec<Sound> {
    home::signal_home().map_or_else(Vec::new, |home| sounds_in(&home.join(DRUMS), &home))
}

/// The packs under `folder`, each named by its place in `home`.
pub(crate) fn sounds_in(folder: &Path, home: &Path) -> Vec<Sound> {
    let mut sounds = Vec::new();
    for library in entries(folder) {
        for kind in entries(&library.join("Packs")) {
            for pack in entries(&kind) {
                if pack.extension().is_none_or(|extension| extension != "signalpack") {
                    continue;
                }
                let place = pack.strip_prefix(home).unwrap_or(&pack);
                sounds.push(Sound {
                    pack: place.to_string_lossy().replace('\\', "/"),
                    name: name(&pack.with_extension("")).replace('_', " "),
                    library: name(&library),
                    kind: name(&kind),
                });
            }
        }
    }
    sounds
}

/// What is in `folder`, by name; nothing where there's no such folder.
fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| !name(path).starts_with('.'))
        .collect();
    all.sort_unstable();
    all
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// What the pack `pack` of this computer can play, in the pack's order.
/// Reads only what the pack says of itself, none of its samples.
///
/// # Errors
///
/// When it isn't here or isn't a pack.
pub fn articulations(pack: &str) -> Result<Vec<Articulation>, Why> {
    let path = crate::on_this_computer()(pack).ok_or_else(|| Why::NoSuchPack { pack: pack.into() })?;
    let header = sampler_dsp::read_pack_header(&path).map_err(|error| Why::Unreadable {
        pack: pack.into(),
        reason: error.to_string(),
    })?;
    let mut found: Vec<Articulation> = Vec::new();
    for zone in &header.spec.zones {
        let named = |one: &&mut Articulation| one.name == zone.articulation && one.low_key <= zone.key_max && zone.key_min <= one.high_key;
        match found.iter_mut().find(named) {
            Some(one) => {
                one.low_key = one.low_key.min(zone.key_min);
                one.high_key = one.high_key.max(zone.key_max);
            }
            None => found.push(Articulation {
                name: zone.articulation.clone(),
                low_key: zone.key_min,
                high_key: zone.key_max,
            }),
        }
    }
    Ok(found)
}
