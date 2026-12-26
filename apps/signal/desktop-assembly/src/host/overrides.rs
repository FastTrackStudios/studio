//! A song's overrides laid on the rig playing (`signal_cues::SongOverrides`,
//! kept in the cue sheet by song title): while a song is the set's place,
//! each scene it overrides plays its chain with the song's values
//! (`LiveRig::replace_patch`), and a scene it no longer does gets the
//! profile's own chain back. The profile itself is never changed. A song
//! that names its profile loads it when it comes.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use signal_cues::{OverrideEdit, Scope, SongOverrides};
use signal_live::{LiveError, OverrideChange};
use signal_live_view::follow;
use signal_pages::open_rigs::TabId;
use signal_performance::{LiveRig, Profile, patch_id};

use super::{Desktop, State};

/// What was last laid on the rig: for which song (title), on which
/// profile, which scenes (patch ids).
#[derive(Debug, Default)]
pub(super) struct Laid {
    song: Option<String>,
    profile: String,
    scenes: BTreeSet<String>,
    overrides: SongOverrides,
}

/// `profile` as a song with `overrides` plays it.
fn as_the_song(profile: &Profile, overrides: &SongOverrides) -> Profile {
    let mut song = profile.clone();
    for stack in &mut song.stacks {
        for patch in &mut stack.patches {
            overrides.apply(&patch_id(&stack.id.0, &patch.id.0), &mut patch.chain);
        }
    }
    song
}

impl Laid {
    /// Whether it's what song `title` has.
    pub(super) fn is_for(&self, title: Option<&str>) -> bool {
        self.song.as_deref() == title
    }

    /// `playing`, which plays `was`, told what makes it play `now`: values
    /// set as they are, a patch built only when its blocks are others.
    fn tell(playing: &dyn LiveRig, was: &Profile, now: &Profile) {
        let rest = |block: &signal::Block, key: &str| follow::rest_of(playing, block, key);
        if let Err(why) = follow::tell(playing, follow::changes(was, now, &rest)) {
            tracing::warn!(%why, "signal: the song's overrides not laid again");
        }
    }
}

impl Desktop {
    /// The song the set is at, by title.
    pub(super) fn song_on(state: &State) -> Option<String> {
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
        let Some(playing_name) = state
            .tabs
            .active()
            .filter(|open| open.playing.is_some())
            .map(super::open::Open::name)
        else {
            return;
        };
        if let Some(wanted) = overrides.profile.clone().filter(|name| !name.eq_ignore_ascii_case(&playing_name)) {
            if state.brought != song {
                state.brought.clone_from(&song);
                let path = signal_performance_store::profile_path_in(&self.home, &wanted);
                if path.is_file() {
                    tracing::info!(song = ?song, profile = %wanted, "signal: the song's own profile");
                    let on = state.tabs.rigs().active();
                    let id = state.tabs.library(&wanted, true);
                    // From one song's rig to another's, it's still the
                    // player's own that is gone back to.
                    let home = state.sent.filter(|(_, away)| on == Some(*away)).map(|(home, _)| home).or(on);
                    state.sent = home.map(|home| (home, id));
                    self.go_to_tab(state, id);
                } else {
                    tracing::warn!(profile = %wanted, "signal: the song's profile isn't in the library");
                }
            }
            return;
        }
        let come = state.brought != song;
        state.brought.clone_from(&song);
        // A song that names no rig is played on the player's own, not on
        // what the song before it brought.
        if come && song.is_some() && overrides.profile.is_none() {
            let on = state.tabs.rigs().active();
            if let Some((home, away)) = state.sent.take()
                && on == Some(away)
                && state.tabs.get(home).is_some()
            {
                tracing::info!(song = ?song, "signal: back to the rig before the songs' own");
                self.go_to_tab(state, home);
                return;
            }
        }
        if std::mem::take(&mut state.to_cue) {
            self.cue_again(state);
        }
        let Some(open) = state.tabs.active_mut() else { return };
        let Some(playing) = open.playing.as_ref() else { return };
        let laid = &mut open.laid;
        let edited = std::mem::take(&mut open.edited);
        if laid.song == song && laid.profile == playing_name {
            // An edit went to the rig as the profile has it; one of the
            // song's own changes what the rig has from before. Told, not
            // built again: a knob being turned must not cut what rings.
            if !laid.scenes.is_empty() && edited {
                open.copy
                    .with(|profile| Laid::tell(&*playing.rig, profile, &as_the_song(profile, &overrides)));
            }
            if again {
                let before = std::mem::replace(&mut laid.overrides, overrides.clone());
                let (scenes, song_wide) = overrides.touched();
                open.copy.with(|profile| {
                    Laid::tell(&*playing.rig, &as_the_song(profile, &before), &as_the_song(profile, &overrides));
                    laid.scenes = if song_wide {
                        all_scenes(profile)
                    } else {
                        scenes.into_iter().collect()
                    };
                });
                open.tempo_applied = None;
            }
            return;
        }
        // Built again, their delays are at the times the profile has.
        open.tempo_applied = None;
        let profile = open.copy.now();
        let (scenes, song_wide) = overrides.touched();
        let now: BTreeSet<String> = if song_wide {
            all_scenes(&profile)
        } else {
            scenes.into_iter().collect()
        };
        let mut redo: BTreeSet<String> = now.union(&laid.scenes).cloned().collect();
        // The one playing is built again, so what rings in it does so as it
        // was; the rest are told. Building them all, captures read again,
        // held up the window and with it the pedal, and more than a few at
        // once were refused.
        if laid.profile == playing_name {
            let rig = &*playing.rig;
            let rest = |block: &signal::Block, key: &str| follow::rest_of(rig, block, key);
            let (was, now) = (as_the_song(&profile, &laid.overrides), as_the_song(&profile, &overrides));
            let mut tells = follow::changes(&was, &now, &rest);
            // And one whose delay goes on the tempo or off it: the times on
            // the rig are the last tempo's, which no profile has.
            let built: BTreeSet<String> = tells
                .iter()
                .filter_map(|tell| match tell {
                    follow::Tell::Set { patch, parameter, .. } if parameter == "time_sync" => Some(patch.clone()),
                    follow::Tell::Build { patch, .. } => Some(patch.clone()),
                    _ => None,
                })
                .chain([rig.playing()])
                .collect();
            tells.retain(|tell| !built.contains(tell.patch()));
            redo.retain(|id| built.contains(id));
            if let Err(why) = follow::tell(rig, tells) {
                tracing::warn!(%why, "signal: the song's overrides not laid");
            }
        }
        for (id, chain) in chains(&profile, &redo, &overrides) {
            if let Err(why) = playing.rig.replace_patch(&id, &chain) {
                tracing::warn!(%why, patch = %id, "signal: the song's overrides not laid on a scene");
            }
        }
        tracing::info!(song = ?song, scenes = now.len(), "signal: the song's overrides laid");
        open.laid = Laid {
            song,
            profile: playing_name,
            scenes: now,
            overrides,
        };
    }

    /// Patch `id` built again on the rig, as its profile and the song have
    /// it now (a controller changed its blocks).
    pub(super) fn build_again(state: &State, id: &str) {
        let Some(open) = state.tabs.active() else { return };
        let Some(playing) = &open.playing else { return };
        for (id, chain) in chains(&open.copy.now(), &BTreeSet::from([id.to_owned()]), &open.laid.overrides) {
            if let Err(why) = playing.rig.replace_patch(&id, &chain) {
                tracing::warn!(%why, patch = %id, "signal: a controller's patch not built");
            }
        }
    }

    /// Tab `id` gone to for the song on, made first when it isn't.
    fn go_to_tab(&self, state: &mut State, id: TabId) {
        state.to_cue = true;
        if state.tabs.get(id).is_some_and(|open| open.playing.is_some()) {
            state.tabs.show(id);
            self.tabs_changed(state);
        } else {
            self.play_tab(state, id);
        }
    }

    /// The song's patch on the rig it just brought: picked before, it was
    /// another rig's.
    fn cue_again(&self, state: &mut State) {
        let on = state.place.and_then(|at| state.songs.get(at.song)).map(|(entry, _)| *entry);
        let shows = state.heard.as_ref().map(|heard| heard.entry);
        // The show's own song; one picked by hand beside it is the player's.
        if state.followed && on == shows {
            state.auto.again();
        } else if !state.unplayed {
            self.cue(state);
        }
    }

    /// Song `title`'s overrides edited (`edit`), kept in the cue sheet and
    /// laid on the rig when it's the song on.
    pub(crate) fn edit_song_overrides(&self, title: &str, edit: &OverrideEdit) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        if matches!(state.links, super::Links::Controller { .. }) {
            // Its cue sheet is the device's: one kept here is never played.
            return Err("a song's own values are set on the device playing the rig".to_owned());
        }
        let mut sheet = super::sheet_to_edit(&self.home)?;
        let overrides = sheet.overrides.entry(title.to_owned()).or_default();
        overrides.edit(edit)?;
        if overrides.is_empty() {
            sheet.overrides.remove(title);
        }
        super::save_sheet_turning(&self.home, &sheet)?;
        state.sheet = sheet;
        self.lay_overrides(&mut state, true);
        Ok(())
    }
}

impl Desktop {
    /// An agent's `signal_live.song_override` on song `song` of the set,
    /// its scene `scene` (a patch id; none: song-wide): the change kept
    /// (as the FX row keeps one), then what the song overrides now.
    pub(super) fn song_override(&self, song: usize, scene: Option<String>, change: &OverrideChange) -> Result<Value, LiveError> {
        let title = self
            .state
            .borrow()
            .songs
            .get(song)
            .map(|(_, title)| title.clone())
            .ok_or(LiveError::NoSetOpen)?;
        if let Some(edit) = override_edit(change, scene) {
            self.edit_song_overrides(&title, &edit)
                .map_err(|why| LiveError::BadProfile { why })?;
            tracing::info!(song = %title, ?change, "signal: a song's overrides changed by an agent");
        }
        let overrides = self.state.borrow().sheet.overrides.get(&title).cloned().unwrap_or_default();
        Ok(json!({ "song": { "number": song + 1, "title": title }, "overrides": overrides }))
    }
}

/// The edit of a song's overrides an agent's `change` is, scene `scene`
/// (a patch id) or song-wide; none for a read.
fn override_edit(change: &OverrideChange, scene: Option<String>) -> Option<OverrideEdit> {
    let scope = scene.map_or(Scope::Song, Scope::Scene);
    let owned = |name: &str| name.trim().to_owned();
    Some(match change {
        OverrideChange::List => return None,
        OverrideChange::Set { block, param, value, .. } => OverrideEdit::Set {
            scope,
            block: owned(block),
            param: owned(param),
            value: *value,
        },
        OverrideChange::Bypass { block, on, .. } => OverrideEdit::Bypass {
            scope,
            block: owned(block),
            bypass: on.map(|on| !on),
        },
        OverrideChange::Revert { block: None, .. } => OverrideEdit::RevertScope { scope },
        OverrideChange::Revert {
            block: Some(block),
            param: None,
            ..
        } => OverrideEdit::RevertBlock {
            scope,
            block: owned(block),
        },
        OverrideChange::Revert {
            block: Some(block),
            param: Some(param),
            ..
        } => OverrideEdit::RevertParam {
            scope,
            block: owned(block),
            param: owned(param),
        },
        OverrideChange::Profile { profile } => OverrideEdit::SetProfile {
            profile: profile.as_deref().map(owned),
        },
    })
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
    fn an_agents_change_is_the_edit_the_fx_row_makes() {
        let scene = Some("time/dly".to_owned());
        let set = OverrideChange::Set {
            scene: None,
            block: " dly1 ".into(),
            param: "mix".into(),
            value: 0.4,
        };
        assert_eq!(
            override_edit(&set, scene.clone()),
            Some(OverrideEdit::Set {
                scope: Scope::Scene("time/dly".into()),
                block: "dly1".into(),
                param: "mix".into(),
                value: 0.4
            })
        );
        let on = OverrideChange::Bypass {
            scene: None,
            block: "dly1".into(),
            on: Some(true),
        };
        assert_eq!(
            override_edit(&on, None),
            Some(OverrideEdit::Bypass {
                scope: Scope::Song,
                block: "dly1".into(),
                bypass: Some(false)
            })
        );
        let all = OverrideChange::Revert {
            scene: None,
            block: None,
            param: None,
        };
        assert_eq!(
            override_edit(&all, scene.clone()),
            Some(OverrideEdit::RevertScope {
                scope: Scope::Scene("time/dly".into())
            })
        );
        let one = OverrideChange::Revert {
            scene: None,
            block: Some("dly1".into()),
            param: Some("mix".into()),
        };
        assert_eq!(
            override_edit(&one, None),
            Some(OverrideEdit::RevertParam {
                scope: Scope::Song,
                block: "dly1".into(),
                param: "mix".into()
            })
        );
        assert_eq!(override_edit(&OverrideChange::List, scene), None);
    }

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
