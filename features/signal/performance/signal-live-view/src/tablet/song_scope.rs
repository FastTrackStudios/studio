//! The song on's overrides in the FX row: where an edit goes (the profile,
//! the whole song, or the scene playing), what this block has overridden,
//! and putting a value, or the whole scene, back to the profile's.

use dioxus::prelude::*;
use signal_cues::{OverrideEdit, Scope, Source};

use super::tokens::*;
use crate::adapter::{EditScope, Rig};

/// A song's override, on screen.
pub const SONG: &str = "#a78bfa";
/// A song's override, behind a mark.
pub const SONG_BG: &str = "rgba(167,139,250,0.16)";

/// What a block of the playing scene has overridden by the song on: each
/// parameter's key with the layer it comes from, and the layer its on/off
/// comes from (none: the profile's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub params: Vec<(String, Source)>,
    pub bypass: Option<Source>,
}

impl Marks {
    /// Block `block` of scene `patch` under `overrides`.
    #[must_use]
    pub fn of(overrides: &signal_cues::SongOverrides, patch: &str, block: &str) -> Self {
        let layer = |scene: bool| if scene { Source::Scene } else { Source::Song };
        let scene = overrides.scenes.get(patch).and_then(|blocks| blocks.get(block));
        let song = overrides.song_wide.get(block);
        let mut keys: Vec<&String> = scene.iter().chain(song.iter()).flat_map(|over| over.params.keys()).collect();
        keys.sort();
        keys.dedup();
        let params = keys
            .into_iter()
            .map(|key| (key.clone(), overrides.source(patch, block, key)))
            .collect();
        let bypass = match (scene.and_then(|o| o.bypass), song.and_then(|o| o.bypass)) {
            (Some(_), _) => Some(layer(true)),
            (None, Some(_)) => Some(layer(false)),
            (None, None) => None,
        };
        Self { params, bypass }
    }

    /// The layer parameter `key` comes from.
    #[must_use]
    pub fn source(&self, key: &str) -> Source {
        self.params.iter().find(|(k, _)| k == key).map_or(Source::Profile, |(_, s)| *s)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.params.is_empty() && self.bypass.is_none()
    }
}

/// The scope of layer `source` in scene `patch` (none: the profile's).
#[must_use]
pub fn scope_of(source: Source, patch: &str) -> Option<Scope> {
    match source {
        Source::Profile => None,
        Source::Song => Some(Scope::Song),
        Source::Scene => Some(Scope::Scene(patch.to_owned())),
    }
}

/// What a scope's button says.
#[must_use]
pub fn scope_label(scope: EditScope) -> &'static str {
    match scope {
        EditScope::Profile => "PROFILE",
        EditScope::Song => "SONG",
        EditScope::Scene => "SCENE",
    }
}

/// The marks on block `block` of the playing scene, when a song is on.
#[must_use]
pub fn marks(rig: &Rig, block: &str) -> Marks {
    let patch = rig.profile.peek().playing_id();
    rig.song
        .read()
        .as_ref()
        .map(|song| Marks::of(&song.overrides, &patch, block))
        .unwrap_or_default()
}

/// Puts parameter `key` of `block` back one layer: off the layer it comes
/// from now.
pub fn revert_param(rig: &Rig, block: &str, key: &str, source: Source) {
    let patch = rig.profile.peek().playing_id();
    if let Some(scope) = scope_of(source, &patch) {
        rig.edit_overrides(OverrideEdit::RevertParam {
            scope,
            block: block.to_owned(),
            param: key.to_owned(),
        });
    }
}

/// Where the FX row's edits go: PROFILE · SONG · SCENE, when a song is on
/// (the song's title over it); nothing otherwise.
#[component]
pub fn ScopePicker(
    /// The folded strip's (one button that steps the scope).
    #[props(default)]
    compact: bool,
) -> Element {
    let rig = use_context::<Rig>();
    let Some(song) = rig.song.read().clone() else { return rsx! {} };
    let now = *rig.scope.read();
    let all = [EditScope::Profile, EditScope::Song, EditScope::Scene];
    let button = |on: bool| {
        format!(
            "flex: 1 0 auto; height: 34px; padding: 0 6px; border: none; border-radius: {R}; background: {}; color: {}; font-size: 12px; font-weight: 800; letter-spacing: 0.02em; white-space: nowrap; font-family: {FONT}; cursor: pointer;",
            if on { SONG_BG } else { FILL },
            if on { SONG } else { INK_2 }
        )
    };
    if compact {
        let next = all[(all.iter().position(|s| *s == now).unwrap_or(0) + 1) % all.len()];
        let mut scope = rig.scope;
        return rsx! {
            button { "data-edit-scope": "{scope_label(now)}", title: "Edits go to: {scope_label(now)} ({song.title})", style: "{button(now != EditScope::Profile)} flex: none;",
                onclick: move |_| scope.set(next),
                "{scope_label(now)}"
            }
        };
    }
    rsx! {
        div { style: "display: flex; flex-direction: column; gap: 6px; min-width: 0;",
            span { style: "font-size: 11px; font-weight: 800; letter-spacing: 0.08em; color: {INK_3}; white-space: nowrap; overflow: hidden;", "EDITS GO TO · {song.title}" }
            div { "data-edit-scope": "{scope_label(now)}", style: "display: flex; gap: 4px;",
                for each in all {
                    {
                        let mut scope = rig.scope;
                        rsx! {
                            button { key: "{scope_label(each)}", "data-scope-pick": "{scope_label(each)}", "aria-pressed": "{each == now}", style: "{button(each == now)}",
                                onclick: move |_| scope.set(each),
                                "{scope_label(each)}"
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What block `block` has overridden in the song on (a chip a value, a tap
/// putting it back one layer), and putting the whole scene back.
#[component]
pub fn OverrideMarks(block: String, names: Vec<(String, String)>) -> Element {
    let rig = use_context::<Rig>();
    let marks = marks(&rig, &block);
    let patch = rig.profile.peek().playing_id();
    let (scene_count, _) = rig
        .song
        .read()
        .as_ref()
        .map(|song| song.overrides.count(&patch))
        .unwrap_or_default();
    if marks.is_empty() && scene_count == 0 {
        return rsx! {};
    }
    let name = |key: &str| {
        names
            .iter()
            .find(|(k, _)| k == key)
            .map_or_else(|| key.to_owned(), |(_, n)| n.clone())
    };
    let chip = |source: Source| {
        format!(
            "flex-shrink: 0; height: 28px; padding: 0 8px; border: 1px solid {SONG}; border-radius: {R}; background: {}; color: {SONG}; font-size: 12px; font-weight: 750; font-family: {FONT}; cursor: pointer; white-space: nowrap;",
            if source == Source::Scene { SONG_BG } else { "transparent" }
        )
    };
    let revert_scene = {
        let (rig, patch) = (rig.clone(), patch.clone());
        move |_| {
            rig.edit_overrides(OverrideEdit::RevertScope {
                scope: Scope::Scene(patch.clone()),
            })
        }
    };
    rsx! {
        div { "data-overrides": "{block}", style: "display: flex; gap: 4px; min-width: 0; overflow-x: auto;",
            for (key, source) in marks.params.clone() {
                {
                    let (rig, block, label) = (rig.clone(), block.clone(), name(&key));
                    let layer = if source == Source::Scene { "scene" } else { "song" };
                    rsx! {
                        button { key: "{key}", "data-override": "{key}", title: "{label}: this {layer}'s; tap for the profile's", style: "{chip(source)}",
                            onclick: move |_| revert_param(&rig, &block, &key, source),
                            "{label} ×"
                        }
                    }
                }
            }
            if let Some(source) = marks.bypass {
                {
                    let (rig, block) = (rig.clone(), block.clone());
                    rsx! {
                        button { "data-override": "on", style: "{chip(source)}",
                            onclick: move |_| {
                                if let Some(scope) = scope_of(source, &rig.profile.peek().playing_id()) {
                                    rig.edit_overrides(OverrideEdit::Bypass { scope, block: block.clone(), bypass: None });
                                }
                            },
                            "On/off ×"
                        }
                    }
                }
            }
            if scene_count > 0 {
                button { "data-revert-scene": "{scene_count}", title: "Put every value of this scene back to the profile's", style: "{chip(Source::Song)} color: {INK_2}; border-color: {RULE};",
                    onclick: revert_scene,
                    "Revert scene · {scene_count}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use signal_cues::SongOverrides;

    fn set(overrides: &mut SongOverrides, scope: Scope, param: &str, value: f64) {
        overrides
            .edit(&OverrideEdit::Set {
                scope,
                block: "kilt".into(),
                param: param.into(),
                value,
            })
            .unwrap();
    }

    #[test]
    fn a_blocks_marks_say_the_layer_each_value_comes_from() {
        let mut overrides = SongOverrides::default();
        set(&mut overrides, Scope::Song, "drive", 0.4);
        set(&mut overrides, Scope::Song, "tone", 0.5);
        set(&mut overrides, Scope::Scene("s3/p1".into()), "drive", 0.9);
        let marks = Marks::of(&overrides, "s3/p1", "kilt");
        assert_eq!(marks.params, vec![("drive".into(), Source::Scene), ("tone".into(), Source::Song)]);
        assert_eq!(marks.source("level"), Source::Profile);
        assert!(Marks::of(&overrides, "s3/p1", "hammer").is_empty());
        // Another scene sees only the song's.
        assert_eq!(
            Marks::of(&overrides, "s1/p1", "kilt").params,
            vec![("drive".into(), Source::Song), ("tone".into(), Source::Song)]
        );
    }

    #[test]
    fn an_on_off_override_is_marked_with_its_layer() {
        let mut overrides = SongOverrides::default();
        overrides
            .edit(&OverrideEdit::Bypass {
                scope: Scope::Song,
                block: "kilt".into(),
                bypass: Some(true),
            })
            .unwrap();
        assert_eq!(Marks::of(&overrides, "s1/p1", "kilt").bypass, Some(Source::Song));
        overrides
            .edit(&OverrideEdit::Bypass {
                scope: Scope::Scene("s1/p1".into()),
                block: "kilt".into(),
                bypass: Some(false),
            })
            .unwrap();
        assert_eq!(Marks::of(&overrides, "s1/p1", "kilt").bypass, Some(Source::Scene));
    }

    #[test]
    fn a_layers_scope_is_the_scene_playing_or_the_song() {
        assert_eq!(scope_of(Source::Scene, "s2/p3"), Some(Scope::Scene("s2/p3".into())));
        assert_eq!(scope_of(Source::Song, "s2/p3"), Some(Scope::Song));
        assert_eq!(scope_of(Source::Profile, "s2/p3"), None);
    }
}
