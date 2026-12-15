//! A song's overrides laid on the rig playing (`signal_cues::SongOverrides`,
//! kept in the cue sheet by song title): while a song is the set's place,
//! each scene it overrides plays its chain with the song's values
//! (`LiveRig::replace_patch`), and a scene it no longer does gets the
//! profile's own chain back. The profile itself is never changed. A song
//! that names its profile loads it when it comes.

use std::collections::BTreeSet;

use signal_cues::{OverrideEdit, SongOverrides};
use signal_performance::{Profile, patch_id};

use super::{Desktop, State};

/// What was last laid on the rig: for which song (title), on which
/// profile, which scenes (patch ids).
#[derive(Debug, Default)]
pub(super) struct Laid {
    song: Option<String>,
    profile: String,
    scenes: BTreeSet<String>,
}

impl Desktop {
    /// The song the set is at, by title.
    fn song_on(state: &State) -> Option<String> {
        state.place.and_then(|at| state.songs.get(at.song)).map(|(_, title)| title.clone())
    }

    /// The song on's overrides laid on the rig playing, when the song, the
    /// profile or the overrides changed since they last were (`again`: they
    /// did). A song naming another profile than the one playing loads it
    /// first (laid once it plays).
    pub(super) fn lay_overrides(&self, state: &mut State, again: bool) {
        let song = Self::song_on(state);
        let overrides = song
            .as_ref()
            .and_then(|title| state.sheet.overrides.get(title))
            .cloned()
            .unwrap_or_default();
        let Some(playing_name) = state.playing.as_ref().map(|playing| playing.profile.name.clone()) else {
            return;
        };
        if let Some(wanted) = overrides.profile.clone().filter(|name| !name.eq_ignore_ascii_case(&playing_name)) {
            if state.laid.song != song {
                state.laid.song.clone_from(&song);
                let path = signal_performance_store::profile_path_in(&self.home, &wanted);
                match signal_performance_store::load_profile(&path) {
                    Ok(profile) => {
                        tracing::info!(song = ?song, profile = %wanted, "signal: the song's own profile");
                        self.start(state, profile);
                    }
                    Err(why) => tracing::warn!(%why, profile = %wanted, "signal: the song's profile doesn't read"),
                }
            }
            return;
        }
        if !again && state.laid.song == song && state.laid.profile == playing_name {
            return;
        }
        let Some(playing) = state.playing.as_ref() else { return };
        let (scenes, song_wide) = overrides.touched();
        let now: BTreeSet<String> = if song_wide {
            all_scenes(&playing.profile)
        } else {
            scenes.into_iter().collect()
        };
        let redo: BTreeSet<String> = now.union(&state.laid.scenes).cloned().collect();
        for (id, chain) in chains(&playing.profile, &redo, &overrides) {
            if let Err(why) = playing.rig.replace_patch(&id, &chain) {
                tracing::warn!(%why, patch = %id, "signal: the song's overrides not laid on a scene");
            }
        }
        tracing::info!(song = ?song, scenes = now.len(), "signal: the song's overrides laid");
        state.laid = Laid {
            song,
            profile: playing.profile.name.clone(),
            scenes: now,
        };
    }

    /// Song `title`'s overrides edited (`edit`), kept in the cue sheet and
    /// laid on the rig when it's the song on.
    pub(super) fn edit_song_overrides(&self, title: &str, edit: &OverrideEdit) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        let mut sheet = super::read_sheet(&self.home);
        let overrides = sheet.overrides.entry(title.to_owned()).or_default();
        overrides.edit(edit)?;
        if overrides.is_empty() {
            sheet.overrides.remove(title);
        }
        super::save_sheet(&self.home, &sheet)?;
        state.sheet = sheet;
        self.lay_overrides(&mut state, true);
        Ok(())
    }
}

/// Every scene of `profile`, by patch id.
fn all_scenes(profile: &Profile) -> BTreeSet<String> {
    profile
        .stacks
        .iter()
        .flat_map(|stack| stack.patches.iter().map(move |patch| patch_id(&stack.id.0, &patch.id.0)))
        .collect()
}

/// Scenes `ids` of `profile` as the song plays them: the profile's chain
/// with `overrides` laid on (a scene with none, the profile's own).
fn chains(profile: &Profile, ids: &BTreeSet<String>, overrides: &SongOverrides) -> Vec<(String, signal::Chain)> {
    profile
        .stacks
        .iter()
        .flat_map(|stack| stack.patches.iter().map(move |patch| (patch_id(&stack.id.0, &patch.id.0), patch)))
        .filter(|(id, _)| ids.contains(id))
        .map(|(id, patch)| {
            let mut chain = patch.chain.clone();
            overrides.apply(&id, &mut chain);
            (id, chain)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use signal_cues::{OverrideEdit, Scope};

    use super::*;

    #[test]
    fn a_scene_overridden_is_played_with_the_songs_values_and_the_rest_as_the_profile() {
        let profile = signal_performance::worship_guitar("/c");
        let stack = &profile.stacks[2];
        let scene = patch_id(&stack.id.0, &stack.patches[0].id.0);
        let mut overrides = SongOverrides::default();
        overrides
            .edit(&OverrideEdit::Set {
                scope: Scope::Scene(scene.clone()),
                block: "delay".into(),
                param: "mix".into(),
                value: 0.77,
            })
            .expect("set");
        let other = patch_id(&profile.stacks[0].id.0, &profile.stacks[0].patches[0].id.0);
        let ids: BTreeSet<String> = [scene.clone(), other.clone()].into_iter().collect();
        let made = chains(&profile, &ids, &overrides);
        let mix = |id: &str| {
            made.iter().find(|(each, _)| each == id).and_then(|(_, chain)| {
                chain
                    .lanes
                    .iter()
                    .flat_map(|l| &l.blocks)
                    .find(|b| b.id == "delay")
                    .and_then(|b| b.params.get("mix").copied())
            })
        };
        assert_eq!(mix(&scene), Some(0.77), "the song's");
        let base = profile.stacks[0].patches[0]
            .chain
            .lanes
            .iter()
            .flat_map(|l| &l.blocks)
            .find(|b| b.id == "delay")
            .and_then(|b| b.params.get("mix").copied());
        assert_eq!(mix(&other), base, "the profile's own, put back");
        assert_eq!(
            all_scenes(&profile).len(),
            profile.stacks.iter().map(|s| s.patches.len()).sum::<usize>()
        );
    }
}
