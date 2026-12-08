//! The library's per-frame effects (`frame` functions and phasers) as a
//! stage plays them ([`show_cook::per_frame`]).
//!
//! [`per_frame`] takes the good source of every per-frame effect,
//! every module and every MAtricks preset, as they are now: the stage
//! holds that, and each build of the lights loads a library of its own
//! from it ([`PerFrame::player`]), so the lighting tick never waits on the
//! one the control side edits. Each frame of a clip runs within the
//! library's frame budget; one that fails or runs over gives its last good
//! frame.

use std::collections::BTreeMap;

use show_cook::per_frame::{PerFrameAt, PerFrameClip, PerFrameEffects, PerFramePlayer, PerFrameValue};

use light_effect_library::{Fixture, Frame, FrameValue, Library, Limits};

/// The per-frame effects of a library, at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerFrame {
    limits: Limits,
    modules: BTreeMap<String, String>,
    /// MAtricks presets, then the effects: name and source.
    presets: BTreeMap<String, String>,
    effects: BTreeMap<String, String>,
}

/// `library`'s per-frame effects as they play now, for a stage
/// (`show_cook::Stage::per_frame`).
#[must_use]
pub fn per_frame(library: &Library) -> PerFrame {
    let sources = |preset: bool| -> BTreeMap<String, String> {
        library
            .entries()
            .filter(|e| if preset { e.preset } else { !e.preset && e.per_frame })
            .filter_map(|e| Some((e.name.clone(), library.source(&e.name)?.to_string())))
            .collect()
    };
    PerFrame {
        limits: library.limits(),
        modules: library
            .modules()
            .filter_map(|m| Some((m.to_string(), library.module(m)?.to_string())))
            .collect(),
        presets: sources(true),
        effects: sources(false),
    }
}

impl PerFrame {
    /// There is no per-frame effect in it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    /// The names of its effects.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.effects.keys().map(String::as_str)
    }
}

impl PerFrameEffects for PerFrame {
    fn plays(&self, effect: &str) -> bool {
        self.effects.contains_key(effect)
    }

    fn player(&self) -> Box<dyn PerFramePlayer> {
        let mut library = Library::new(self.limits);
        for (name, text) in &self.modules {
            library.set_module(name, text);
        }
        for (name, text) in self.presets.iter().chain(&self.effects) {
            library.load(name, text);
        }
        Box::new(Player {
            library,
            values: Vec::new(),
        })
    }
}

/// A library of its own, played frame by frame.
struct Player {
    library: Library,
    values: Vec<FrameValue>,
}

impl PerFramePlayer for Player {
    fn frame(&mut self, clip: &PerFrameClip, at: PerFrameAt, out: &mut Vec<PerFrameValue>) {
        out.clear();
        let groups: Vec<Vec<&str>> = clip
            .fixtures
            .iter()
            .map(|f| f.groups.iter().map(String::as_str).collect())
            .collect();
        let count = clip.fixtures.len();
        let fixtures: Vec<Fixture<'_>> = clip
            .fixtures
            .iter()
            .zip(&groups)
            .enumerate()
            .map(|(index, (f, groups))| Fixture {
                chan: f.chan,
                index,
                count,
                place: f.place,
                groups,
                can: &f.can,
            })
            .collect();
        let frame = Frame {
            secs: at.secs,
            beats: at.beats,
            beat_phase: at.beats.rem_euclid(1.0),
            bar_phase: at.bar_phase,
            tempo: at.tempo,
            ..Frame::default()
        };
        let matricks = clip.matricks.as_deref().and_then(|name| self.library.matricks(name).cloned());
        // On a failure the values are its last good frame.
        let _failed = self
            .library
            .frame(&clip.effect, &frame, &fixtures, matricks.as_ref(), &clip.params, &mut self.values);
        out.extend(self.values.iter().map(|v| PerFrameValue {
            chan: v.chan,
            attr: v.attr.clone(),
            value: v.value,
            relative: v.relative,
        }));
    }
}
