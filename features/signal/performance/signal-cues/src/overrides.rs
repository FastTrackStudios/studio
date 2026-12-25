//! A song's own changes to the profile's sounds, kept with the song (the
//! cue sheet's `overrides`, by song title), never in the profile.
//!
//! Two scopes, laid on the profile in turn: **song-wide** (every scene of
//! the profile while the song is on), then **per scene** (one patch,
//! `stack/patch`, as the song plays it). So a scene's own value wins over
//! the song's, and both over the profile's. A song may also name the
//! profile it plays (`profile`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A block's overridden values (by parameter key) and on/off.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlockOverride {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f64>,
    /// Bypassed (`true`) or on (`false`) whatever the profile says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypass: Option<bool>,
}

impl BlockOverride {
    fn is_empty(&self) -> bool {
        self.params.is_empty() && self.bypass.is_none()
    }
}

/// Overrides by block id.
pub type Blocks = BTreeMap<String, BlockOverride>;

/// One song's overrides.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SongOverrides {
    /// The profile the song plays (none: the one loaded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Every scene of the profile, while the song is on.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub song_wide: Blocks,
    /// One scene each, by its patch id (`stack/patch`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scenes: BTreeMap<String, Blocks>,
}

/// Where an override goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Every scene of the song.
    Song,
    /// One scene: a patch id (`stack/patch`).
    Scene(String),
}

/// A change to a song's overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "edit")]
pub enum OverrideEdit {
    /// Block `block`'s parameter `param` to `value` in `scope`.
    Set {
        scope: Scope,
        block: String,
        param: String,
        value: f64,
    },
    /// Block `block` bypassed or on in `scope` (none: as the profile has it).
    Bypass { scope: Scope, block: String, bypass: Option<bool> },
    /// One parameter back to what's under it (the song's, else the profile's).
    RevertParam { scope: Scope, block: String, param: String },
    /// A block's every override in `scope` back.
    RevertBlock { scope: Scope, block: String },
    /// Everything in `scope` back to the profile.
    RevertScope { scope: Scope },
    /// `scope`'s overrides as `blocks`: an edit undone.
    Put { scope: Scope, blocks: Blocks },
    /// The profile the song plays (none: the one loaded).
    SetProfile { profile: Option<String> },
}

/// Where a parameter's value comes from, for a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Profile,
    Song,
    Scene,
}

impl SongOverrides {
    /// Nothing overridden and no profile named.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.profile.is_none() && self.song_wide.is_empty() && self.scenes.is_empty()
    }

    /// `edit` done. A value that isn't a number is refused.
    ///
    /// # Errors
    ///
    /// A value that isn't finite, or an empty block or parameter name.
    pub fn edit(&mut self, edit: &OverrideEdit) -> Result<(), String> {
        match edit {
            OverrideEdit::Set {
                scope,
                block,
                param,
                value,
            } => {
                if !value.is_finite() {
                    return Err(format!("{param}: {value} isn't a value"));
                }
                named(block)?;
                named(param)?;
                self.blocks_mut(scope)
                    .entry(block.clone())
                    .or_default()
                    .params
                    .insert(param.clone(), *value);
            }
            OverrideEdit::Bypass { scope, block, bypass } => {
                named(block)?;
                self.blocks_mut(scope).entry(block.clone()).or_default().bypass = *bypass;
            }
            OverrideEdit::RevertParam { scope, block, param } => {
                if let Some(over) = self.blocks_mut(scope).get_mut(block) {
                    over.params.remove(param);
                }
            }
            OverrideEdit::RevertBlock { scope, block } => {
                self.blocks_mut(scope).remove(block);
            }
            OverrideEdit::RevertScope { scope } => self.blocks_mut(scope).clear(),
            OverrideEdit::Put { scope, blocks } => self.blocks_mut(scope).clone_from(blocks),
            OverrideEdit::SetProfile { profile } => self.profile = profile.clone().filter(|name| !name.trim().is_empty()),
        }
        self.tidy();
        Ok(())
    }

    /// What scene `patch` hears: the song-wide overrides, the scene's on top.
    #[must_use]
    pub fn for_scene(&self, patch: &str) -> Blocks {
        let mut out = self.song_wide.clone();
        for (block, over) in self.scenes.get(patch).into_iter().flatten() {
            let here = out.entry(block.clone()).or_default();
            here.params.extend(over.params.iter().map(|(k, v)| (k.clone(), *v)));
            if over.bypass.is_some() {
                here.bypass = over.bypass;
            }
        }
        out
    }

    /// Scene `patch`'s `chain` as the song plays it: its blocks' values and
    /// on/off overridden (a block the chain hasn't is left out).
    pub fn apply(&self, patch: &str, chain: &mut signal::Chain) {
        let overrides = self.for_scene(patch);
        for block in chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut()) {
            if let Some(over) = overrides.get(&block.id) {
                block.params.extend(over.params.iter().map(|(k, v)| (k.clone(), *v)));
                if let Some(bypass) = over.bypass {
                    block.bypass = bypass;
                }
            }
        }
    }

    /// Where scene `patch`'s block `block` parameter `param` comes from.
    #[must_use]
    pub fn source(&self, patch: &str, block: &str, param: &str) -> Source {
        let has = |blocks: Option<&Blocks>| {
            blocks
                .and_then(|b| b.get(block))
                .is_some_and(|over| over.params.contains_key(param))
        };
        if has(self.scenes.get(patch)) {
            Source::Scene
        } else if has(Some(&self.song_wide)) {
            Source::Song
        } else {
            Source::Profile
        }
    }

    /// The scenes (patch ids) with anything of their own, and whether the
    /// song has song-wide overrides: what changes when the song comes or goes.
    #[must_use]
    pub fn touched(&self) -> (Vec<String>, bool) {
        (self.scenes.keys().cloned().collect(), !self.song_wide.is_empty())
    }

    /// How many values (and on/offs) scene `patch` has overridden, by scope.
    #[must_use]
    pub fn count(&self, patch: &str) -> (usize, usize) {
        let n = |blocks: &Blocks| {
            blocks
                .values()
                .map(|over| over.params.len() + usize::from(over.bypass.is_some()))
                .sum()
        };
        (self.scenes.get(patch).map_or(0, n), n(&self.song_wide))
    }

    fn blocks_mut(&mut self, scope: &Scope) -> &mut Blocks {
        match scope {
            Scope::Song => &mut self.song_wide,
            Scope::Scene(patch) => self.scenes.entry(patch.clone()).or_default(),
        }
    }

    /// Empty blocks and scenes gone, so the file keeps only what's said.
    fn tidy(&mut self) {
        self.song_wide.retain(|_, over| !over.is_empty());
        for blocks in self.scenes.values_mut() {
            blocks.retain(|_, over| !over.is_empty());
        }
        self.scenes.retain(|_, blocks| !blocks.is_empty());
    }
}

fn named(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        Err("a name can't be empty".to_owned())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVE: &str = "drive/drive";

    fn set(scope: Scope, block: &str, param: &str, value: f64) -> OverrideEdit {
        OverrideEdit::Set {
            scope,
            block: block.into(),
            param: param.into(),
            value,
        }
    }

    fn chain() -> signal::Chain {
        let mut delay = signal::Block::signal("delay", "delay");
        delay.params.insert("mix".into(), 0.2);
        delay.params.insert("time_l".into(), 375.0);
        let verb = signal::Block::signal("verb", "reverb");
        signal::Chain::serial("Drive", vec![delay, verb])
    }

    fn param(chain: &signal::Chain, block: &str, key: &str) -> Option<f64> {
        chain
            .lanes
            .iter()
            .flat_map(|l| &l.blocks)
            .find(|b| b.id == block)
            .and_then(|b| b.params.get(key).copied())
    }

    #[test]
    fn a_scenes_value_wins_over_the_songs_and_both_over_the_profiles() {
        let mut o = SongOverrides::default();
        o.edit(&set(Scope::Song, "delay", "mix", 0.4)).expect("song-wide");
        o.edit(&set(Scope::Song, "delay", "time_l", 500.0)).expect("song-wide");
        o.edit(&set(Scope::Scene(DRIVE.into()), "delay", "mix", 0.6)).expect("the scene's");
        let mut drive = chain();
        o.apply(DRIVE, &mut drive);
        assert_eq!(param(&drive, "delay", "mix"), Some(0.6), "the scene's own");
        assert_eq!(param(&drive, "delay", "time_l"), Some(500.0), "the song's, under it");
        let mut clean = chain();
        o.apply("clean/clean", &mut clean);
        assert_eq!(param(&clean, "delay", "mix"), Some(0.4), "another scene: the song's only");
        assert_eq!(
            (
                o.source(DRIVE, "delay", "mix"),
                o.source(DRIVE, "delay", "time_l"),
                o.source(DRIVE, "verb", "mix")
            ),
            (Source::Scene, Source::Song, Source::Profile)
        );
    }

    #[test]
    fn a_bypass_is_overridden_and_a_block_the_chain_hasnt_left_out() {
        let mut o = SongOverrides::default();
        o.edit(&OverrideEdit::Bypass {
            scope: Scope::Scene(DRIVE.into()),
            block: "verb".into(),
            bypass: Some(true),
        })
        .expect("bypass");
        o.edit(&set(Scope::Scene(DRIVE.into()), "nowhere", "mix", 1.0)).expect("kept");
        let mut drive = chain();
        o.apply(DRIVE, &mut drive);
        assert!(drive.lanes[0].blocks.iter().any(|b| b.id == "verb" && b.bypass));
        assert_eq!(drive.lanes[0].blocks.len(), 2, "nothing added");
        assert_eq!(o.count(DRIVE), (2, 0));
    }

    #[test]
    fn reverting_a_param_a_block_or_a_scope_leaves_the_rest_and_tidies_the_file() {
        let mut o = SongOverrides::default();
        let scene = Scope::Scene(DRIVE.into());
        o.edit(&set(scene.clone(), "delay", "mix", 0.6)).expect("set");
        o.edit(&set(scene.clone(), "delay", "time_l", 300.0)).expect("set");
        o.edit(&set(Scope::Song, "verb", "mix", 0.3)).expect("set");
        o.edit(&OverrideEdit::RevertParam {
            scope: scene.clone(),
            block: "delay".into(),
            param: "mix".into(),
        })
        .expect("revert");
        assert_eq!(o.source(DRIVE, "delay", "mix"), Source::Profile, "back to the profile");
        assert_eq!(o.source(DRIVE, "delay", "time_l"), Source::Scene, "the rest kept");
        o.edit(&OverrideEdit::RevertBlock {
            scope: scene.clone(),
            block: "delay".into(),
        })
        .expect("revert");
        assert!(o.scenes.is_empty(), "an empty scene goes from the file");
        o.edit(&OverrideEdit::RevertScope { scope: Scope::Song }).expect("revert");
        assert!(o.is_empty());
    }

    #[test]
    fn a_value_that_isnt_one_or_an_empty_name_is_refused() {
        let mut o = SongOverrides::default();
        assert!(o.edit(&set(Scope::Song, "delay", "mix", f64::NAN)).is_err());
        assert!(o.edit(&set(Scope::Song, " ", "mix", 0.1)).is_err());
        assert!(o.is_empty(), "nothing kept");
    }

    #[test]
    fn a_song_names_its_profile_and_reads_and_writes_as_json() {
        let mut o = SongOverrides::default();
        o.edit(&OverrideEdit::SetProfile {
            profile: Some("Worship".into()),
        })
        .expect("named");
        o.edit(&set(Scope::Scene(DRIVE.into()), "delay", "mix", 0.6)).expect("set");
        let text = serde_json::to_string(&o).expect("written");
        assert_eq!(serde_json::from_str::<SongOverrides>(&text).expect("read"), o);
        assert!(!text.contains("song_wide"), "only what's said: {text}");
        let edit = serde_json::from_str::<OverrideEdit>(
            r#"{"edit":"set","scope":{"scene":"drive/drive"},"block":"delay","param":"mix","value":0.5}"#,
        )
        .expect("an edit");
        assert_eq!(edit, set(Scope::Scene(DRIVE.into()), "delay", "mix", 0.5));
        o.edit(&OverrideEdit::SetProfile { profile: Some(" ".into()) }).expect("cleared");
        assert_eq!(o.profile, None);
    }
}
