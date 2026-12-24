//! Patch changes mapped to the track's own Signal fx (#1145): the track
//! whose fx holds a loaded Signal profile answers a sound with its patch of
//! that name, the parameter being the fx block's `patch` (its first), the
//! value the patch's place. Only an assembly depends on it.

use parameters::{Address, Holder, ParameterId};
use patch_change::{Resolved, SoundTarget, place_value, resolve_in_profile, sounds_in_profile};
use signal_performance::Profile;
use track::TrackId;

/// A track's Signal fx and the profile it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalRig {
    /// The fx block's number in the project.
    pub block: u64,
    pub profile: Profile,
}

/// A Signal fx state read as a whole profile, if it is one (valid).
#[must_use]
pub fn profile_in_state(state: &str) -> Option<Profile> {
    let profile: Profile = serde_json::from_str(state).ok()?;
    profile.validate().ok().map(|()| profile)
}

impl LocalRig {
    /// The rig on `track` in `project`: the first Signal fx of its chain
    /// that holds a profile. None when it holds none.
    #[must_use]
    pub fn on_track(project: &project::ProjectState, track: TrackId) -> Option<LocalRig> {
        let chain = project.effects.chain(effect_chains::Owner::Track(track))?;
        chain.lanes.iter().flat_map(|lane| &lane.blocks).find_map(|block| {
            let signal = matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == "rig");
            let profile = signal.then(|| profile_in_state(block.state.as_deref()?)).flatten()?;
            Some(LocalRig {
                block: block.id.parse().ok()?,
                profile,
            })
        })
    }

    fn address(&self) -> Address {
        Address::new(Holder::Slot(self.block), ParameterId::Number(0))
    }
}

impl SoundTarget for LocalRig {
    fn resolve(&self, sound: &str) -> Option<Resolved> {
        let (place, name, colour) = resolve_in_profile(&self.profile, sound)?;
        Some(Resolved {
            address: self.address(),
            value: place_value(place),
            name,
            colour,
        })
    }

    fn sounds(&self) -> Vec<(String, Resolved)> {
        sounds_in_profile(&self.profile)
            .into_iter()
            .map(|(name, place, colour)| {
                (
                    name.clone(),
                    Resolved {
                        address: self.address(),
                        value: place_value(place),
                        name,
                        colour,
                    },
                )
            })
            .collect()
    }

    /// The patch the profile opens on (its playing one).
    fn opening(&self) -> Option<Resolved> {
        self.resolve(&self.profile.playing_id())
    }
}

#[cfg(test)]
mod tests;
