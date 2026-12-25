//! The library's per-frame effects (`frame` functions and phasers) as a
//! stage plays them ([`show_cook::per_frame`]).
//!
//! [`per_frame`] takes the good source of every per-frame effect,
//! every module and every MAtricks preset, as they are now: the stage
//! holds that, and each build of the lights loads a library of its own
//! from it ([`PerFrame::player`]), so the lighting tick never waits on the
//! one the control side edits. Each frame of a clip runs within the
//! library's frame budget; one that fails or runs over gives its last good
//! frame, kept per effect across builds ([`LastGood`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use show_cook::per_frame::{MusicAt, PerFrameAt, PerFrameClip, PerFrameEffects, PerFramePlayer, PerFrameTricks, PerFrameValue};

use light_effect_library::matricks::{FromTo, Matricks};
use light_effect_library::{Audio, Fixture, Frame, FrameValue, Hit, LastFrames, Library, Limits, MatricksRef, Section};

/// The effect library's recipes, bundles and MAtricks presets laid over
/// `stage`'s. The library is authoritative for its own effects: a show's
/// copy of one by the same name (saved with the show, or imported) gives
/// way to the library's, so editing a library file changes every show
/// that plays it. What the show carries under names the library hasn't
/// plays as the show has it.
pub fn lay(stage: &mut show_cook::Stage, library: &Library, last_good: &LastGood) {
    for (name, recipe) in library.recipes() {
        stage.profile.effects.insert(name, recipe);
    }
    for (name, note) in library.notes() {
        stage.profile.effect_notes.insert(name, note);
    }
    for (name, bundle) in library.bundles().unwrap_or_default() {
        stage.profile.bundles.insert(name, bundle);
    }
    for (name, preset) in library.trick_presets() {
        stage.trick_presets.insert(name, preset);
    }
    // A per-frame library effect has no recipe: the show's recipe of its
    // name is not what plays either.
    for effect in library.effects().filter(|e| e.per_frame) {
        stage.profile.effects.remove(&effect.name);
    }
    // Per-frame effects (`frame` and `phaser` files) play through the
    // library's runtime, every frame.
    let per_frame = per_frame(library, last_good);
    if !per_frame.is_empty() {
        stage.per_frame = Some(Arc::new(per_frame));
    }
}

/// Each per-frame effect's last good frame, kept across every build of
/// the lights (and every stage made again) that shares it: a script error
/// after a rebuild still gives the frame before it.
#[derive(Debug, Clone, Default)]
pub struct LastGood(Arc<Mutex<BTreeMap<String, LastFrames>>>);

impl PartialEq for LastGood {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LastGood {}

/// An effect's text and the modules' it plays with: its own, so one a
/// broken module can't be loaded with again plays on as it was.
type Source = (String, Arc<BTreeMap<String, String>>);

/// The per-frame effects of a library, at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerFrame {
    limits: Limits,
    last_good: LastGood,
    /// MAtricks presets, then the effects, by name.
    presets: BTreeMap<String, Source>,
    effects: BTreeMap<String, Source>,
}

/// `library`'s per-frame effects as they play now, for a stage
/// (`show_cook::Stage::per_frame`), their last good frames kept in
/// `last_good`.
#[must_use]
pub fn per_frame(library: &Library, last_good: &LastGood) -> PerFrame {
    let sources = |preset: bool| -> BTreeMap<String, Source> {
        library
            .entries()
            .filter(|e| if preset { e.preset } else { !e.preset && e.per_frame })
            .filter_map(|e| Some((e.name.clone(), (library.source(&e.name)?.to_string(), library.modules_of(&e.name)?))))
            .collect()
    };
    PerFrame {
        limits: library.limits(),
        last_good: last_good.clone(),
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

    fn player(&self, clips: &[Arc<PerFrameClip>]) -> Box<dyn PerFramePlayer> {
        let mut library = Library::new(self.limits);
        let effects: BTreeSet<&str> = clips.iter().map(|clip| clip.effect.as_str()).collect();
        let mut presets: BTreeSet<String> = clips.iter().filter_map(|clip| clip.matricks.clone()).collect();
        for name in effects {
            let Some((text, modules)) = self.effects.get(name) else { continue };
            library.set_modules(modules.clone());
            library.load(name, text);
            if let Some(MatricksRef::Named(preset)) = library.effect(name).and_then(|effect| effect.matricks.as_ref()) {
                presets.insert(preset.clone());
            }
        }
        for name in &presets {
            if let Some((text, modules)) = self.presets.get(name) {
                library.set_modules(modules.clone());
                library.load(name, text);
            }
        }
        for (name, frames) in self.last_good.0.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            library.keep_last_frames(name, frames);
        }
        Box::new(Player {
            library,
            values: Vec::new(),
            last_good: self.last_good.clone(),
            groups: Vec::new(),
            fixtures: Vec::new(),
            hits: Vec::new(),
            tracks: Vec::new(),
        })
    }
}

/// A library of its own, played frame by frame.
struct Player {
    library: Library,
    values: Vec<FrameValue>,
    last_good: LastGood,
    /// A frame's fixtures and their groups, empty between frames: their
    /// room kept, so a warm frame allocates none.
    groups: Vec<&'static str>,
    fixtures: Vec<Fixture<'static>>,
    /// A frame's hits and track levels, the same.
    hits: Vec<Hit<'static>>,
    tracks: Vec<(&'static str, f32)>,
}

/// `v` emptied, as a vector of another type of the same size: its room
/// kept (collected in place), for borrows that last one frame.
fn recycle<T, U>(mut v: Vec<T>) -> Vec<U> {
    v.clear();
    v.into_iter().filter_map(|_| None).collect()
}

impl PerFramePlayer for Player {
    fn frame(&mut self, clip: &PerFrameClip, at: PerFrameAt<'_>, out: &mut Vec<PerFrameValue>) {
        out.clear();
        let mut groups: Vec<&str> = recycle(std::mem::take(&mut self.groups));
        groups.extend(clip.fixtures.iter().flat_map(|f| f.groups.iter().map(String::as_str)));
        let mut fixtures: Vec<Fixture<'_>> = recycle(std::mem::take(&mut self.fixtures));
        let count = clip.fixtures.len();
        let mut from = 0;
        for (index, f) in clip.fixtures.iter().enumerate() {
            let of = groups.get(from..from + f.groups.len()).unwrap_or_default();
            from += f.groups.len();
            fixtures.push(Fixture {
                chan: f.chan,
                index,
                count,
                place: f.place,
                groups: of,
                can: &f.can,
            });
        }
        let mut hits: Vec<Hit<'_>> = recycle(std::mem::take(&mut self.hits));
        let mut tracks: Vec<(&str, f32)> = recycle(std::mem::take(&mut self.tracks));
        let section = heard(&at.music, &mut hits, &mut tracks);
        let frame = Frame {
            secs: at.secs,
            beats: at.beats,
            beat_phase: at.beats.rem_euclid(1.0),
            bar_phase: at.bar_phase,
            tempo: at.tempo,
            section,
            audio: Audio {
                level: at.music.level,
                low: at.music.low,
                mid: at.music.mid,
                high: at.music.high,
                tracks: &tracks,
            },
            hits: &hits,
        };
        let matricks = played_with(&self.library, clip);
        // On a failure the values are its last good frame; a good one is
        // kept for the builds after this one (never waited for: a frame
        // the control side holds the memory through is kept next frame).
        let ran = self
            .library
            .frame(&clip.effect, &frame, &fixtures, matricks.as_ref(), &clip.params, &mut self.values);
        if ran.is_ok()
            && let Ok(mut kept) = self.last_good.0.try_lock()
        {
            match kept.get_mut(&clip.effect) {
                Some(last) => last.keep(&fixtures, &self.values),
                None => {
                    let mut last = LastFrames::default();
                    last.keep(&fixtures, &self.values);
                    kept.insert(clip.effect.clone(), last);
                }
            }
        }
        out.extend(self.values.iter().map(|v| PerFrameValue {
            chan: v.chan,
            attr: v.attr.clone(),
            value: v.value,
            relative: v.relative,
        }));
        self.fixtures = recycle(fixtures);
        self.groups = recycle(groups);
        self.hits = recycle(hits);
        self.tracks = recycle(tracks);
    }
}

/// What `music` gives an effect: each piece's hits into `hits`, each
/// track's level into `tracks`, and the section playing.
fn heard<'a>(music: &MusicAt<'a>, hits: &mut Vec<Hit<'a>>, tracks: &mut Vec<(&'a str, f32)>) -> Option<Section<'a>> {
    let song = music.music?;
    hits.extend(music.hits.iter().filter_map(|hit| {
        Some(Hit {
            piece: song.pieces.get(hit.piece)?.name.as_str(),
            level: Hit::level_of(hit.strength, hit.since),
            since: hit.since,
            at: hit.at,
            strength: hit.strength,
            next: hit.next,
            next_strength: hit.next_strength,
        })
    }));
    tracks.extend(
        song.levels
            .tracks
            .iter()
            .zip(music.tracks)
            .map(|((name, _), level)| (name.as_str(), *level)),
    );
    let now = music.section?;
    Some(Section {
        name: song.sections.get(now.index)?.name.as_str(),
        index: now.index + 1,
        phase: if now.length > 0.0 {
            (now.beats / now.length).clamp(0.0, 1.0)
        } else {
            0.0
        },
        beats: now.beats,
        length: now.length,
    })
}

/// The MAtricks `clip` plays with: the preset it names, or the effect's
/// own, with the clip's own tricks over it. `None` plays the effect's own
/// as the library has it.
fn played_with(library: &Library, clip: &PerFrameClip) -> Option<Matricks> {
    let named = clip.matricks.as_deref().and_then(|name| library.matricks(name).cloned());
    let Some(tricks) = clip.tricks else { return named };
    let own = || match &library.effect(&clip.effect)?.matricks {
        Some(MatricksRef::Inline(m)) => Some(m.clone()),
        Some(MatricksRef::Named(preset)) => library.matricks(preset).cloned(),
        None => None,
    };
    let mut matricks = named.or_else(own).unwrap_or_default();
    over(&mut matricks, tricks);
    Some(matricks)
}

/// The clip's `tricks` set over `matricks`.
fn over(matricks: &mut Matricks, tricks: PerFrameTricks) {
    let PerFrameTricks {
        block,
        group,
        wings,
        interleave,
        shuffle,
        phase,
    } = tricks;
    matricks.block = block.unwrap_or(matricks.block);
    matricks.group = group.unwrap_or(matricks.group);
    matricks.wings = wings.unwrap_or(matricks.wings);
    matricks.interleave = interleave.unwrap_or(matricks.interleave);
    matricks.shuffle = shuffle.unwrap_or(matricks.shuffle);
    if let Some((from, to)) = phase {
        matricks.phase = Some(FromTo { from, to });
    }
}
