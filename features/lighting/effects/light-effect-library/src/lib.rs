//! The lighting effect library, as files.
//!
//! No effect is written in Rust. An effect is a Luau file in a library
//! folder that users and agents write and extend without rebuilding
//! Studio; this crate is only the runtime that loads, checks and
//! evaluates them.
//!
//! A file returns one table:
//!
//! ```lua
//! return {
//!   family = "intensity",
//!   about  = "one point of light travelling across the wash once a bar",
//!   -- What Ignition's live actions pick it by (docs/ignition): its kind
//!   -- (hit, fill, build, stop, ending, transition, move, continuous), its
//!   -- weight (light, medium, heavy) and free tags. Optional: `song`, the
//!   -- show it was written for, `not_portable`, why it only reads right
//!   -- on one rig, and `alias`, the effect it is another name for.
//!   kind = "continuous", weight = "medium", tags = { "chase", "chorus" },
//!   -- What a programmer can turn, with its range and its default.
//!   params = { size = { default = 0.8, min = 0, max = 1 } },
//!   -- Phaser data the show's own evaluator plays (declarative): a table,
//!   -- or a function of the params that returns one.
//!   recipe = function(p) return { ... } end,
//!   -- Or, for what a step table can't say, a function the runtime calls
//!   -- every frame for every fixture, with the clock, the music, the
//!   -- audio and drum hits, and the fixture's place, groups and
//!   -- capabilities, returning attribute values. Places are read
//!   -- normalised among the fixtures it plays on (`f.side` −1..1 across,
//!   -- `f.height` 0..1, `f.depth` 0..1, `f.rank`, `f.column`/`f.columns`,
//!   -- `f.row`/`f.rows`: [`places`]), never in metres (`f.x`, `f.y`,
//!   -- `f.z` are there, and tie an effect to one room).
//!   frame = function(ctx, fixture, p) return { Dimmer = 1 } end,
//! }
//! ```
//!
//! Files whose name starts with `_` are modules, not effects: an effect
//! reaches one with `use("name")` (for `_name.luau`). `_prelude.luau`
//! holds the helpers the shipped effects are written with.
//!
//! Each file runs in its own sandboxed Luau state (globals read-only; no
//! `require`, `load`, files, network or processes), within a memory limit
//! and a time budget, checked at every call and loop turn. A file that
//! fails to load leaves the last good version in place
//! ([`Library::load`]); a frame that fails or runs over its budget gives
//! that effect's last good frame ([`Library::frame`]).
//!
//! [`folder::Watch`] hot reloads a user folder over the shipped library
//! ([`shipped`]): a user file with a shipped effect's name replaces it,
//! and deleting it brings the shipped one back.

pub mod folder;
mod frame;
mod lua;
pub mod matricks;
pub mod phaser;
pub mod places;
pub mod shipped;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

pub use frame::{Audio, Fixture, Frame, FrameValue, HIT_FADE_BEATS, Hit, Section, attribute, attribute_name};
use light_show::Recipe;
use light_show::profile::{Bundle, EffectNote};
pub use matricks::{Cell, Matricks};
pub use phaser::Phaser;
use serde::{Deserialize, Serialize};

/// What one effect file may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Loading a file: running its chunk and building its recipe.
    pub load: Duration,
    /// One frame of one effect, every fixture included.
    pub frame: Duration,
    /// Bytes one effect's Luau state may hold.
    pub memory: usize,
}

impl Default for Limits {
    /// A frame is a 40 Hz tick shared by every running effect, so one
    /// effect gets 2 ms of it.
    fn default() -> Self {
        Self {
            load: Duration::from_millis(250),
            frame: Duration::from_millis(2),
            memory: 8 * 1024 * 1024,
        }
    }
}

/// A parameter a programmer turns, declared by the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Param {
    pub default: f32,
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub about: String,
}

impl Param {
    /// `value` within the declared range.
    #[must_use]
    pub fn clamp(&self, value: f32) -> f32 {
        let low = self.min.unwrap_or(f32::NEG_INFINITY);
        let high = self.max.unwrap_or(f32::INFINITY);
        value.clamp(low, high.max(low))
    }
}

/// What a loaded effect file declares.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Effect {
    pub name: String,
    pub family: String,
    pub about: String,
    pub params: BTreeMap<String, Param>,
    /// The phaser data, built with the params' defaults.
    pub recipe: Option<Recipe>,
    /// Whether it plays per frame: a `frame` function or a `phaser`.
    pub per_frame: bool,
    /// The phaser, for a phaser effect.
    pub phaser: Option<Phaser>,
    /// The MAtricks it plays with unless it is given others.
    pub matricks: Option<MatricksRef>,
    /// It is a MAtricks preset (only `matricks`), not an effect.
    pub preset: bool,
    /// What Ignition's live actions pick it as: `hit`, `fill`, `build`,
    /// `stop`, `ending`, `transition`, `move` or `continuous` (empty: not said).
    pub kind: String,
    /// How much it adds: `light`, `medium` or `heavy` (empty: not said).
    pub weight: String,
    /// Free words a live palette selects on (`glimmer`, `strobe`, `back`…).
    pub tags: Vec<String>,
    /// The show it was written for, if it was.
    pub song: Option<String>,
    /// The library effect it is another name for (`alias = "kick floor"`):
    /// a song's old name kept so its sessions still play, with that song's
    /// settings as its defaults. Live palettes never pick an alias.
    pub alias: Option<String>,
    /// Why it only reads right on one rig (room metres, group names, lamp
    /// counts); `None`: it names roles only.
    pub not_portable: Option<String>,
}

impl Effect {
    /// Every word a live palette may select it by: its kind, its weight and
    /// its tags, each once.
    #[must_use]
    pub fn selectable_tags(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        if self.alias.is_some() {
            return all;
        }
        for word in [&self.kind, &self.weight].into_iter().chain(self.tags.iter()) {
            if !word.is_empty() && !all.contains(word) {
                all.push(word.clone());
            }
        }
        all
    }
}

/// A MAtricks preset by name, or written out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum MatricksRef {
    Named(String),
    Inline(Matricks),
}

/// Why a file didn't load or a frame didn't run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectError {
    pub effect: String,
    pub line: Option<u32>,
    pub message: String,
    /// It ran out of time or memory, rather than failing.
    pub over_budget: bool,
}

impl std::fmt::Display for EffectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.effect, self.message),
            None => write!(f, "{}: {}", self.effect, self.message),
        }
    }
}

impl std::error::Error for EffectError {}

/// One name in the library: the version playing, and the last failure.
struct Slot {
    source: String,
    good: Option<lua::Loaded>,
    /// The modules `good` was built with.
    modules: Arc<BTreeMap<String, String>>,
    error: Option<EffectError>,
    /// The last frame that ran well, given while a frame fails: one for
    /// each set of fixtures it plays on.
    last_frames: LastFrames,
    /// The cells its frames played last, kept while what they were cut
    /// from stays the same.
    cells: CellsFor,
}

/// An effect's last good frame on each set of fixtures it plays on, the
/// newest set last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LastFrames(Vec<(Vec<u32>, Vec<FrameValue>)>);

impl LastFrames {
    /// How many sets of fixtures are remembered.
    const MOST: usize = 32;

    /// `frame` as the last good one on `fixtures`.
    pub fn keep(&mut self, fixtures: &[Fixture<'_>], frame: &[FrameValue]) {
        if let Some((_, last)) = self.0.iter_mut().find(|(on, _)| is_on(on, fixtures)) {
            last.clear();
            last.extend_from_slice(frame);
            return;
        }
        if self.0.len() == Self::MOST {
            self.0.remove(0);
        }
        self.0.push((fixtures.iter().map(|f| f.chan).collect(), frame.to_vec()));
    }

    /// The last good frame on `fixtures`; none: nothing.
    fn on(&self, fixtures: &[Fixture<'_>]) -> &[FrameValue] {
        self.0
            .iter()
            .find(|(on, _)| is_on(on, fixtures))
            .map_or(&[], |(_, frame)| frame.as_slice())
    }
}

fn is_on(chans: &[u32], fixtures: &[Fixture<'_>]) -> bool {
    chans.iter().copied().eq(fixtures.iter().map(|f| f.chan))
}

/// Cells and what they were cut from: the MAtricks, the effect's own phase
/// spread, and each fixture's place.
#[derive(Default)]
struct CellsFor {
    matricks: Option<(Matricks, Option<matricks::FromTo>)>,
    places: Vec<[f32; 3]>,
    cells: Vec<Cell>,
}

impl CellsFor {
    /// The cells of `fixtures` played with `matricks`, cut again only when
    /// it or the fixtures' places changed.
    fn of(&mut self, matricks: &Matricks, phase: Option<matricks::FromTo>, fixtures: &[Fixture<'_>]) -> &[Cell] {
        let same = self.matricks.as_ref().is_some_and(|(m, p)| m == matricks && *p == phase)
            && self.places.len() == fixtures.len()
            && self.places.iter().zip(fixtures).all(|(place, f)| *place == f.place);
        if !same {
            self.cells = matricks.distribute(fixtures, phase);
            self.places.clear();
            self.places.extend(fixtures.iter().map(|f| f.place));
            self.matricks = Some((matricks.clone(), phase));
        }
        &self.cells
    }
}

/// Every effect and module, by name.
pub struct Library {
    limits: Limits,
    /// `_name.luau` sources, by `name`.
    modules: Arc<BTreeMap<String, String>>,
    slots: BTreeMap<String, Slot>,
}

impl Default for Library {
    fn default() -> Self {
        Self::new(Limits::default())
    }
}

/// How a load went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// The new version plays.
    Ok,
    /// It failed; the last good version (if any) still plays.
    Kept(EffectError),
}

impl Library {
    #[must_use]
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            modules: Arc::default(),
            slots: BTreeMap::new(),
        }
    }

    /// What each file may use.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// The shipped library, every file in [`shipped::FILES`].
    #[must_use]
    pub fn shipped() -> Self {
        let mut library = Self::default();
        library.load_all(shipped::FILES.iter().map(|(file, text)| (*file, *text)));
        library
    }

    /// Loads files given as `(file name, text)`: modules first, so every
    /// effect sees them. Returns what failed.
    pub fn load_all<'a>(&mut self, files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<EffectError> {
        let (modules, effects): (Vec<_>, Vec<_>) = files.into_iter().partition(|(file, _)| is_module(file));
        for (file, text) in modules {
            self.set_module(&stem(file), text);
        }
        effects
            .into_iter()
            .filter_map(|(file, text)| match self.load(&stem(file), text) {
                Loaded::Ok => None,
                Loaded::Kept(error) => Some(error),
            })
            .collect()
    }

    /// Sets a module's source. Effects already loaded keep what they
    /// were built with until they are loaded again ([`Library::reload_all`]).
    pub fn set_module(&mut self, name: &str, text: &str) {
        Arc::make_mut(&mut self.modules).insert(name.to_string(), text.to_string());
    }

    /// Takes a module's source out, for effects loaded after.
    pub fn remove_module(&mut self, name: &str) {
        Arc::make_mut(&mut self.modules).remove(name);
    }

    /// Every module's source at once, as [`Library::set_module`] each.
    pub fn set_modules(&mut self, modules: Arc<BTreeMap<String, String>>) {
        self.modules = modules;
    }

    /// The modules' sources `name` plays with: those it last loaded well
    /// against, which a module broken since doesn't change.
    #[must_use]
    pub fn modules_of(&self, name: &str) -> Option<Arc<BTreeMap<String, String>>> {
        self.slots
            .get(name)
            .filter(|slot| slot.good.is_some())
            .map(|slot| slot.modules.clone())
    }

    /// Loads (or reloads) the effect `name` from `text`. On failure the
    /// last good version keeps playing and the error is kept beside it.
    pub fn load(&mut self, name: &str, text: &str) -> Loaded {
        let result = lua::Loaded::compile(name, text, &self.modules, self.limits);
        let slot = self.slots.entry(name.to_string()).or_insert_with(|| Slot {
            source: String::new(),
            good: None,
            error: None,
            modules: Arc::default(),
            last_frames: LastFrames::default(),
            cells: CellsFor::default(),
        });
        match result {
            Ok(loaded) => {
                slot.source = text.to_string();
                slot.good = Some(loaded);
                slot.error = None;
                slot.modules = self.modules.clone();
                slot.last_frames = LastFrames::default();
                slot.cells = CellsFor::default();
                Loaded::Ok
            }
            Err(error) => {
                slot.error = Some(error.clone());
                Loaded::Kept(error)
            }
        }
    }

    /// Loads every effect again from its last good source, as after a
    /// module changed.
    pub fn reload_all(&mut self) -> Vec<EffectError> {
        let sources: Vec<(String, String)> = self
            .slots
            .iter()
            .filter(|(_, slot)| slot.good.is_some())
            .map(|(name, slot)| (name.clone(), slot.source.clone()))
            .collect();
        sources
            .into_iter()
            .filter_map(|(name, text)| match self.load(&name, &text) {
                Loaded::Ok => None,
                Loaded::Kept(error) => Some(error),
            })
            .collect()
    }

    /// Takes an effect out of the library.
    pub fn remove(&mut self, name: &str) -> bool {
        self.slots.remove(name).is_some()
    }

    /// Every effect that plays, by name (not the MAtricks presets).
    pub fn effects(&self) -> impl Iterator<Item = &Effect> {
        self.entries().filter(|e| !e.preset)
    }

    /// Every file that loaded: effects and MAtricks presets.
    pub fn entries(&self) -> impl Iterator<Item = &Effect> {
        self.slots.values().filter_map(|slot| slot.good.as_ref().map(lua::Loaded::effect))
    }

    /// One effect or preset, if a good version of it loaded.
    #[must_use]
    pub fn effect(&self, name: &str) -> Option<&Effect> {
        self.slots.get(name)?.good.as_ref().map(lua::Loaded::effect)
    }

    /// Every MAtricks preset, by name.
    pub fn presets(&self) -> impl Iterator<Item = (&str, &Matricks)> {
        self.entries().filter(|e| e.preset).filter_map(|e| match &e.matricks {
            Some(MatricksRef::Inline(m)) => Some((e.name.as_str(), m)),
            _ => None,
        })
    }

    /// The MAtricks preset `name`.
    #[must_use]
    pub fn matricks(&self, name: &str) -> Option<&Matricks> {
        self.presets().find(|(n, _)| *n == name).map(|(_, m)| m)
    }

    /// The presets as the show's trick presets, for recipe effects
    /// (`Recipe::tricks_ref` names one).
    #[must_use]
    pub fn trick_presets(&self) -> BTreeMap<String, light_show::library::TrickPreset> {
        self.presets().map(|(n, m)| (n.to_string(), matricks::to_trick_preset(m))).collect()
    }

    /// Each fixture's cell for `name` played with `given` MAtricks, or
    /// its own, or none (its phaser's own phase spread).
    ///
    /// # Errors
    /// The effect isn't loaded, or names a preset the library hasn't.
    pub fn cells(&self, name: &str, given: Option<&Matricks>, fixtures: &[Fixture<'_>]) -> Result<Vec<Cell>, EffectError> {
        let (matricks, phase) = self.played_with(name, given)?;
        Ok(matricks.distribute(fixtures, phase))
    }

    /// The MAtricks `name` plays with (`given`, or its own, or none) and
    /// its phaser's own phase spread.
    fn played_with(&self, name: &str, given: Option<&Matricks>) -> Result<(Matricks, Option<matricks::FromTo>), EffectError> {
        let effect = self.playing(name)?.effect();
        let own = match &effect.matricks {
            Some(MatricksRef::Inline(m)) => Some(m),
            Some(MatricksRef::Named(preset)) => Some(self.matricks(preset).ok_or_else(|| EffectError {
                effect: name.to_string(),
                line: None,
                message: format!("no MAtricks preset `{preset}` in the library"),
                over_budget: false,
            })?),
            None => None,
        };
        let matricks = given.or(own).cloned().unwrap_or_default();
        Ok((matricks, effect.phaser.as_ref().and_then(|p| p.phase)))
    }

    /// The source of the version playing.
    #[must_use]
    pub fn source(&self, name: &str) -> Option<&str> {
        let slot = self.slots.get(name)?;
        slot.good.as_ref().map(|_| slot.source.as_str())
    }

    /// The source of a module.
    #[must_use]
    pub fn module(&self, name: &str) -> Option<&str> {
        self.modules.get(name).map(String::as_str)
    }

    /// Every module's name.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        self.modules.keys().map(String::as_str)
    }

    /// The last failure of each effect that has one.
    pub fn errors(&self) -> impl Iterator<Item = &EffectError> {
        self.slots.values().filter_map(|slot| slot.error.as_ref())
    }

    /// The phaser recipes, by name: what the show's `library` holds.
    #[must_use]
    pub fn recipes(&self) -> BTreeMap<String, Recipe> {
        self.effects()
            .filter_map(|e| e.recipe.clone().map(|r| (e.name.clone(), r)))
            .collect()
    }

    /// The family and note of every effect, by name.
    #[must_use]
    pub fn notes(&self) -> BTreeMap<String, EffectNote> {
        self.effects()
            .map(|e| {
                (
                    e.name.clone(),
                    EffectNote {
                        family: e.family.clone(),
                        about: e.about.clone(),
                    },
                )
            })
            .collect()
    }

    /// The bundles, from the `bundles` module (`_bundles.luau`): several
    /// library effects under one name, filed under a song moment.
    ///
    /// # Errors
    /// The module is missing or doesn't read as bundles.
    pub fn bundles(&self) -> Result<BTreeMap<String, Bundle>, EffectError> {
        #[derive(Deserialize)]
        struct Entry {
            family: String,
            #[serde(default)]
            about: String,
            recipes: Vec<String>,
        }
        if !self.modules.contains_key("bundles") {
            return Ok(BTreeMap::new());
        }
        let entries: BTreeMap<String, Entry> = lua::module_value("bundles", &self.modules, self.limits)?;
        Ok(entries
            .into_iter()
            .map(|(name, e)| {
                let bundle = Bundle {
                    name: name.clone(),
                    family: e.family,
                    about: e.about,
                    recipes: e.recipes,
                };
                (name, bundle)
            })
            .collect())
    }

    /// The families the effects are filed under, each once: what a
    /// picker groups by.
    #[must_use]
    pub fn families(&self) -> std::collections::BTreeSet<String> {
        self.effects().map(|e| e.family.clone()).collect()
    }

    /// The recipe of `name` built with `params` over its defaults.
    ///
    /// # Errors
    /// The effect isn't loaded, has no recipe, or building it failed.
    pub fn recipe_with(&self, name: &str, params: &BTreeMap<String, f32>) -> Result<Recipe, EffectError> {
        let loaded = self.playing(name)?;
        loaded.recipe_with(params, self.limits)
    }

    /// Evaluates one frame of a per-frame effect (a `frame` function or a
    /// `phaser`) over `fixtures`, with `matricks` (or its own), writing
    /// each fixture's attribute values to `out`. On failure or over
    /// budget, `out` holds the effect's last good frame and the error is
    /// returned (and kept for [`Library::errors`]).
    ///
    /// # Errors
    /// The effect isn't loaded, doesn't play per frame, failed or ran
    /// over budget.
    pub fn frame(
        &mut self,
        name: &str,
        frame: &Frame<'_>,
        fixtures: &[Fixture<'_>],
        matricks: Option<&Matricks>,
        params: &BTreeMap<String, f32>,
        out: &mut Vec<FrameValue>,
    ) -> Result<(), EffectError> {
        out.clear();
        let (matricks, phase) = self.played_with(name, matricks)?;
        let limits = self.limits;
        let Some(slot) = self.slots.get_mut(name) else {
            return Err(missing(name));
        };
        let Some(loaded) = slot.good.as_mut() else {
            return Err(slot.error.clone().unwrap_or_else(|| missing(name)));
        };
        let cells = slot.cells.of(&matricks, phase, fixtures);
        match loaded.frame(frame, fixtures, cells, params, limits, out) {
            Ok(()) => {
                slot.last_frames.keep(fixtures, out);
                Ok(())
            }
            Err(error) => {
                out.clear();
                out.extend_from_slice(slot.last_frames.on(fixtures));
                slot.error = Some(error.clone());
                Err(error)
            }
        }
    }

    /// `frames` as the last good frames of `name` (kept from an earlier
    /// library of the same effects), given while its frames fail. Nothing
    /// for an effect it hasn't.
    pub fn keep_last_frames(&mut self, name: &str, frames: &LastFrames) {
        if let Some(slot) = self.slots.get_mut(name) {
            slot.last_frames.clone_from(frames);
        }
    }

    fn playing(&self, name: &str) -> Result<&lua::Loaded, EffectError> {
        let slot = self.slots.get(name).ok_or_else(|| missing(name))?;
        slot.good
            .as_ref()
            .ok_or_else(|| slot.error.clone().unwrap_or_else(|| missing(name)))
    }
}

fn missing(name: &str) -> EffectError {
    EffectError {
        effect: name.to_string(),
        line: None,
        message: "no such effect in the library".into(),
        over_budget: false,
    }
}

/// A module file: `_name.luau`.
#[must_use]
pub fn is_module(file: &str) -> bool {
    file.starts_with('_')
}

/// The name a file stands for: `dark-chase.luau` is `dark chase` (the
/// name a programmer types), `_prelude.luau` is `prelude`.
#[must_use]
pub fn stem(file: &str) -> String {
    let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let file = file.strip_suffix(".luau").unwrap_or(file);
    file.strip_prefix('_').unwrap_or(file).replace('-', " ")
}

/// The file an effect's name is kept in: [`stem`] backwards.
#[must_use]
pub fn file_of(name: &str) -> String {
    format!("{}.luau", name.replace(' ', "-"))
}

#[cfg(test)]
mod tests;
