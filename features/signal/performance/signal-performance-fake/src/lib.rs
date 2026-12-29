//! The live rig's services in memory, for tests: a rig that keeps what it
//! was told ([`FakeRig`]), files that keep presets and saved profiles
//! ([`FakeFiles`]) and a foot controller pressed by hand ([`FakeFootswitch`]).
//! Each runs the contract's conformance suites.

use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use parameters::{Parameter, Unit};
use signal::{Chain, ChainAction, Notes};
use signal_performance::{
    DeviceHealth, FootController, KeyboardsHeard, LiveRig, PresetError, Profile, ProfileDocument, RigError, RigFiles,
    presets::{BlockPreset, ModulePreset},
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the fake rig has been told.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    pub patches: Vec<(String, Chain)>,
    pub playing: String,
    /// Each block's values by `(patch, block)`.
    pub values: BTreeMap<(String, String), BTreeMap<String, f64>>,
    pub bypassed: BTreeMap<(String, String), bool>,
    pub muted: bool,
    /// The profiles it was given to keep.
    pub kept: Vec<Profile>,
    /// The patches each panic built again.
    pub panics: Vec<Vec<String>>,
    /// Not heard, beside the others open on its device.
    pub silent: bool,
    /// Its device is gone from under it.
    pub closed: bool,
    /// What the instrument "played", for the tuner.
    pub heard: Vec<f32>,
    pub peak: f32,
    /// The MIDI inputs it could be played from, and which it is.
    pub inputs: Vec<(String, bool)>,
}

/// A rig in memory.
pub struct FakeRig {
    told: Mutex<Told>,
}

impl FakeRig {
    /// Its device gone from under it (unplugged).
    pub fn unplug(&self) {
        lock(&self.told).closed = true;
    }

    /// A rig of `patches`, the named one playing (else the first).
    #[must_use]
    pub fn new(patches: &signal::Patches) -> FakeRig {
        let playing = if patches.patches.iter().any(|(id, _)| *id == patches.playing) {
            patches.playing.clone()
        } else {
            patches.patches.first().map(|(id, _)| id.clone()).unwrap_or_default()
        };
        let mut bypassed = BTreeMap::new();
        for (id, chain) in &patches.patches {
            for block in chain.lanes.iter().flat_map(|lane| &lane.blocks) {
                bypassed.insert((id.clone(), block.id.clone()), block.bypass);
            }
        }
        FakeRig {
            told: Mutex::new(Told {
                patches: patches.patches.clone(),
                playing,
                bypassed,
                ..Told::default()
            }),
        }
    }

    /// The same rig on a computer with these MIDI inputs, played from those
    /// that are on.
    #[must_use]
    pub fn with_inputs(self, inputs: &[(&str, bool)]) -> FakeRig {
        lock(&self.told).inputs = inputs.iter().map(|&(name, on)| (name.to_owned(), on)).collect();
        self
    }

    /// What it has been told so far.
    #[must_use]
    pub fn told(&self) -> Told {
        lock(&self.told).clone()
    }

    /// The instrument plays `samples` (for the tuner) at a peak of `peak`.
    pub fn hear(&self, samples: &[f32], peak: f32) {
        let mut told = lock(&self.told);
        told.heard.extend_from_slice(samples);
        told.peak = peak;
    }
}

impl LiveRig for FakeRig {
    fn keyboards(&self) -> Option<KeyboardsHeard> {
        let ports = lock(&self.told).inputs.clone();
        (!ports.is_empty()).then(|| KeyboardsHeard {
            ports,
            ..KeyboardsHeard::default()
        })
    }

    fn play_from(&self, port: &str, on: bool) -> Result<(), RigError> {
        let mut told = lock(&self.told);
        let input = told.inputs.iter_mut().find(|(name, _)| name == port);
        input.ok_or_else(|| RigError::NoInput { port: port.to_owned() })?.1 = on;
        Ok(())
    }

    fn patches(&self) -> Vec<String> {
        lock(&self.told).patches.iter().map(|(id, _)| id.clone()).collect()
    }

    fn play(&self, id: &str) -> bool {
        let mut told = lock(&self.told);
        let known = told.patches.iter().any(|(each, _)| each == id);
        if known {
            told.playing = id.to_owned();
        }
        known
    }

    fn playing(&self) -> String {
        lock(&self.told).playing.clone()
    }

    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        let mut told = lock(&self.told);
        let key = (patch.to_owned(), block.to_owned());
        if !told.bypassed.contains_key(&key) {
            return false;
        }
        told.values.entry(key).or_default().insert(parameter.to_owned(), value);
        true
    }

    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        match lock(&self.told).bypassed.get_mut(&(patch.to_owned(), block.to_owned())) {
            Some(off) => {
                *off = bypass;
                true
            }
            None => false,
        }
    }

    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        lock(&self.told).bypassed.get(&(patch.to_owned(), block.to_owned())).copied()
    }

    fn set_notes(&self, patch: &str, layer: &str, notes: &Notes) -> Result<(), RigError> {
        let mut told = lock(&self.told);
        let have = told.patches.iter_mut().find(|(id, _)| id == patch);
        let (_, chain) = have.ok_or_else(|| RigError::NoPatch { id: patch.to_owned() })?;
        let action = ChainAction::SetLayerNotes {
            layer: layer.to_owned(),
            notes: notes.clone(),
        };
        *chain = chain.apply(&action).map_err(|why| RigError::Refused {
            why: format!("{patch}: {why}"),
        })?;
        Ok(())
    }

    fn take_peak(&self) -> f32 {
        std::mem::take(&mut lock(&self.told).peak)
    }

    fn keep_profile(&self, _: &Profile, now: &Profile) -> bool {
        lock(&self.told).kept.push(now.clone());
        true
    }

    fn mute_input(&self, muted: bool) {
        lock(&self.told).muted = muted;
    }

    fn heard(&self) -> Vec<f32> {
        let told = lock(&self.told);
        let from = told.heard.len().saturating_sub(signal_performance::TUNER_WINDOW);
        told.heard[from..].to_vec()
    }

    fn replace_patch(&self, id: &str, chain: &Chain) -> Result<(), RigError> {
        let mut told = lock(&self.told);
        let at = told
            .patches
            .iter()
            .position(|(each, _)| each == id)
            .ok_or_else(|| RigError::NoPatch { id: id.to_owned() })?;
        told.patches[at].1 = chain.clone();
        told.bypassed.retain(|(patch, _), _| patch != id);
        for block in chain.lanes.iter().flat_map(|lane| &lane.blocks) {
            told.bypassed.insert((id.to_owned(), block.id.clone()), block.bypass);
        }
        Ok(())
    }

    fn panic(&self, patches: &[(String, Chain)]) -> Result<(), RigError> {
        lock(&self.told).panics.push(patches.iter().map(|(id, _)| id.clone()).collect());
        patches
            .iter()
            .map(|(id, chain)| self.replace_patch(id, chain))
            .fold(Ok(()), Result::and)
    }

    /// Every block has a made-up `level` (−24 to 24 dB) and an `on` switch.
    fn parameters_of(&self, _block: &signal::Block) -> Option<Vec<Parameter>> {
        Some(vec![
            Parameter::new("level", "Level", Unit::Decibels, -24.0, 24.0, 0.0),
            Parameter::toggle("on", "On", true),
        ])
    }

    fn health(&self) -> DeviceHealth {
        DeviceHealth::default()
    }

    fn rate(&self) -> u32 {
        48_000
    }

    fn sound(&self, on: bool) {
        lock(&self.told).silent = !on;
    }

    fn sounds(&self) -> bool {
        !lock(&self.told).silent
    }

    fn closed(&self) -> bool {
        lock(&self.told).closed
    }
}

/// Files in memory: presets by kind and name, and every profile saved.
#[derive(Default)]
pub struct FakeFiles {
    presets: Mutex<BTreeMap<(String, String), BlockPreset>>,
    /// Module presets by `(module, name)`.
    modules: Mutex<BTreeMap<(String, String), ModulePreset>>,
    saved: Mutex<Vec<Profile>>,
    /// What `profiles`, `captures` and `captures_beside` list.
    pub profiles: Vec<String>,
    pub captures: Vec<(String, String)>,
    /// The files `has` says aren't here.
    pub missing: Vec<String>,
}

impl FakeFiles {
    /// Every profile saved, in order.
    #[must_use]
    pub fn saved(&self) -> Vec<Profile> {
        lock(&self.saved).clone()
    }
}

fn check_name(name: &str) -> Result<(), PresetError> {
    if name.trim().is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return Err(PresetError::BadName { name: name.to_owned() });
    }
    Ok(())
}

impl RigFiles for FakeFiles {
    fn save_profile(&self, profile: &Profile) {
        lock(&self.saved).push(profile.clone());
    }

    fn profiles(&self) -> Vec<String> {
        self.profiles.clone()
    }

    fn captures(&self) -> Vec<(String, String)> {
        self.captures.clone()
    }

    fn has(&self, path: &str) -> bool {
        !self.missing.iter().any(|missing| missing == path)
    }

    fn keep_capture(&self, from: &str) -> Result<String, PresetError> {
        Ok(from.replace("/desk/", "/captures/My captures/"))
    }

    fn captures_beside(&self, capture: &str) -> Vec<String> {
        let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        self.captures
            .iter()
            .filter(|(_, path)| folder(path) == folder(capture))
            .map(|(_, path)| path.clone())
            .collect()
    }

    fn presets(&self, kind: &str) -> Vec<String> {
        let mut names: Vec<String> = lock(&self.presets)
            .keys()
            .filter(|(k, _)| k == kind)
            .map(|(_, name)| name.clone())
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    fn load_preset(&self, kind: &str, name: &str) -> Result<BlockPreset, PresetError> {
        lock(&self.presets)
            .get(&(kind.to_owned(), name.to_owned()))
            .cloned()
            .ok_or_else(|| PresetError::Files {
                why: format!("no preset {name}"),
            })
    }

    fn save_preset(&self, kind: &str, name: &str, preset: &BlockPreset) -> Result<(), PresetError> {
        check_name(name)?;
        lock(&self.presets).insert((kind.to_owned(), name.to_owned()), preset.clone());
        Ok(())
    }

    fn rename_preset(&self, kind: &str, from: &str, to: &str) -> Result<(), PresetError> {
        check_name(to)?;
        let mut presets = lock(&self.presets);
        if presets.contains_key(&(kind.to_owned(), to.to_owned())) {
            return Err(PresetError::Taken { name: to.to_owned() });
        }
        let preset = presets
            .remove(&(kind.to_owned(), from.to_owned()))
            .ok_or_else(|| PresetError::Files {
                why: format!("no preset {from}"),
            })?;
        presets.insert((kind.to_owned(), to.to_owned()), preset);
        Ok(())
    }

    fn delete_preset(&self, kind: &str, name: &str) -> Result<(), PresetError> {
        lock(&self.presets)
            .remove(&(kind.to_owned(), name.to_owned()))
            .map(|_| ())
            .ok_or_else(|| PresetError::Files {
                why: format!("no preset {name}"),
            })
    }

    fn modules(&self) -> Vec<String> {
        let mut modules: Vec<String> = lock(&self.modules).keys().map(|(module, _)| module.clone()).collect();
        modules.dedup();
        modules
    }

    fn module_presets(&self, module: &str) -> Vec<String> {
        lock(&self.modules)
            .keys()
            .filter(|(m, _)| m == module)
            .map(|(_, name)| name.clone())
            .collect()
    }

    fn load_module_preset(&self, module: &str, name: &str) -> Result<ModulePreset, PresetError> {
        lock(&self.modules)
            .get(&(module.to_owned(), name.to_owned()))
            .cloned()
            .ok_or_else(|| PresetError::Files {
                why: format!("no module preset {name}"),
            })
    }

    fn load_profile(&self, name: &str) -> Result<Profile, PresetError> {
        lock(&self.saved)
            .iter()
            .rev()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned()
            .ok_or_else(|| PresetError::Files {
                why: format!("no profile {name}"),
            })
    }

    fn create_profile(&self, profile: &Profile) -> Result<(), PresetError> {
        check_name(&profile.name)?;
        if self
            .profiles
            .iter()
            .chain(lock(&self.saved).iter().map(|p| &p.name))
            .any(|name| name.eq_ignore_ascii_case(&profile.name))
        {
            return Err(PresetError::Taken {
                name: profile.name.clone(),
            });
        }
        lock(&self.saved).push(profile.clone());
        Ok(())
    }

    fn save_module_preset(&self, module: &str, name: &str, preset: &ModulePreset) -> Result<(), PresetError> {
        check_name(name)?;
        lock(&self.modules).insert((module.to_owned(), name.to_owned()), preset.clone());
        Ok(())
    }

    fn rename_module_preset(&self, module: &str, from: &str, to: &str) -> Result<(), PresetError> {
        check_name(to)?;
        let mut modules = lock(&self.modules);
        if modules.contains_key(&(module.to_owned(), to.to_owned())) {
            return Err(PresetError::Taken { name: to.to_owned() });
        }
        let preset = modules
            .remove(&(module.to_owned(), from.to_owned()))
            .ok_or_else(|| PresetError::Files {
                why: format!("no module preset {from}"),
            })?;
        modules.insert((module.to_owned(), to.to_owned()), preset);
        Ok(())
    }

    fn delete_module_preset(&self, module: &str, name: &str) -> Result<(), PresetError> {
        lock(&self.modules)
            .remove(&(module.to_owned(), name.to_owned()))
            .map(|_| ())
            .ok_or_else(|| PresetError::Files {
                why: format!("no module preset {name}"),
            })
    }
}

/// The session's copy of a profile, in memory: every edit kept.
#[derive(Default)]
pub struct FakeDocument {
    profile: Mutex<Option<Profile>>,
    edits: Mutex<Vec<Profile>>,
}

impl FakeDocument {
    /// A session holding `profile` on its rig's track.
    #[must_use]
    pub fn holding(profile: Profile) -> FakeDocument {
        FakeDocument {
            profile: Mutex::new(Some(profile)),
            edits: Mutex::default(),
        }
    }

    /// Every edit, in order.
    #[must_use]
    pub fn edits(&self) -> Vec<Profile> {
        lock(&self.edits).clone()
    }

    /// Someone else in the session changes the profile.
    pub fn changed_elsewhere(&self, profile: Profile) {
        *lock(&self.profile) = Some(profile);
    }
}

impl ProfileDocument for FakeDocument {
    fn profile(&self) -> Option<Profile> {
        lock(&self.profile).clone()
    }

    fn edit(&self, profile: &Profile) -> Result<(), RigError> {
        let mut held = lock(&self.profile);
        if held.is_none() {
            return Err(RigError::Refused {
                why: "no profile on the track".into(),
            });
        }
        *held = Some(profile.clone());
        lock(&self.edits).push(profile.clone());
        Ok(())
    }
}

/// A foot controller pressed by hand.
#[derive(Default)]
pub struct FakeFootswitch {
    presses: Mutex<Vec<(usize, bool)>>,
    pub port: Option<String>,
}

impl FakeFootswitch {
    /// Switch `switch` pressed (on the hold row when `hold`).
    pub fn press(&self, switch: usize, hold: bool) {
        lock(&self.presses).push((switch, hold));
    }
}

impl FootController for FakeFootswitch {
    fn take_presses(&self) -> Vec<(usize, bool)> {
        std::mem::take(&mut *lock(&self.presses))
    }

    fn connected(&self) -> Option<String> {
        self.port.clone()
    }
}

#[cfg(test)]
mod tests;
