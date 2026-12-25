//! One effect file in its own sandboxed Luau state, within a budget.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use light_show::Recipe;
use mlua::{FromLua, Function, Lua, LuaSerdeExt, Table, Value, VmState};

use fixture::Attribute;

use crate::frame::{Fixture, Frame, FrameValue, attribute, attribute_name};
use crate::matricks::{Cell, Matricks};
use crate::phaser::Phaser;
use crate::places::{Place, key, places};
use crate::{Effect, EffectError, Limits, MatricksRef, Param};

/// The time one call may run to, read by the interrupt at every call and
/// loop turn.
struct Budget {
    epoch: Instant,
    /// Nanoseconds after `epoch`; `u64::MAX` when nothing is running.
    deadline: AtomicU64,
    /// The last interrupt stopped a run for time.
    tripped: AtomicBool,
}

impl Budget {
    fn arm(&self, within: Duration) {
        let at = self.epoch.elapsed().saturating_add(within).as_nanos();
        self.deadline.store(u64::try_from(at).unwrap_or(u64::MAX), Ordering::Relaxed);
        self.tripped.store(false, Ordering::Relaxed);
    }

    fn disarm(&self) {
        self.deadline.store(u64::MAX, Ordering::Relaxed);
    }

    fn over(&self) -> bool {
        let now = u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
        now > self.deadline.load(Ordering::Relaxed)
    }
}

/// A file that loaded: what it declares, and its state while it has
/// functions to call.
pub(crate) struct Loaded {
    effect: Effect,
    /// Its script's machine, kept only while there's a function to call:
    /// one is most of half a megabyte, and most files are data alone.
    lua: Option<Lua>,
    budget: Arc<Budget>,
    recipe: Option<Function>,
    frame: Option<Function>,
    /// What a frame is given, made once and refilled each frame.
    inputs: Inputs,
}

/// A `frame` function's inputs kept between frames, so a frame allocates
/// only what its script makes: `ctx`, each fixture's table (its groups
/// and attributes made again only for another fixture), the params (made
/// again when they change), and the attribute each name the script writes
/// stands for. A phaser's attributes by name.
#[derive(Default)]
struct Inputs {
    ctx: Option<Ctx>,
    params: Option<(BTreeMap<String, f32>, Table)>,
    fixtures: Vec<FixtureTable>,
    attributes: BTreeMap<String, Attribute>,
    written: Vec<(String, Attribute)>,
    /// The selection's places ([`crate::places`]) and what they were
    /// worked out from: again only when the selection moves.
    places: (u64, Vec<Place>),
}

/// `ctx` and the tables in it, kept: each kit piece's hit table by its
/// name, made the first time the piece is heard.
#[derive(Clone)]
struct Ctx {
    ctx: Table,
    audio: Table,
    tracks: Table,
    hits: Table,
    section: Table,
    pieces: Vec<(String, Table)>,
}

/// One fixture's table, and who it was made for.
struct FixtureTable {
    table: Table,
    grid: Table,
    chan: u32,
    groups: Vec<String>,
    can: Vec<Attribute>,
}

impl Loaded {
    pub(crate) fn compile(name: &str, text: &str, modules: &BTreeMap<String, String>, limits: Limits) -> Result<Self, EffectError> {
        let budget = Arc::new(Budget {
            epoch: Instant::now(),
            deadline: AtomicU64::new(u64::MAX),
            tripped: AtomicBool::new(false),
        });
        let lua = sandbox(modules, &budget, limits).map_err(|e| fault(name, &e, &budget))?;
        budget.arm(limits.load);
        let built = declare(&lua, name, text);
        budget.disarm();
        let (effect, recipe, frame) = built.map_err(|e| fault(name, &e, &budget))?;
        let written = effect.phaser.as_ref().map(crate::phaser::Phaser::written).unwrap_or_default();
        let mut loaded = Self {
            effect,
            lua: (recipe.is_some() || frame.is_some()).then_some(lua),
            budget,
            recipe,
            frame,
            inputs: Inputs {
                written,
                ..Inputs::default()
            },
        };
        if loaded.recipe.is_some() {
            loaded.effect.recipe = Some(loaded.recipe_with(&BTreeMap::new(), limits)?);
        }
        Ok(loaded)
    }

    pub(crate) const fn effect(&self) -> &Effect {
        &self.effect
    }

    pub(crate) fn recipe_with(&self, params: &BTreeMap<String, f32>, limits: Limits) -> Result<Recipe, EffectError> {
        let name = &self.effect.name;
        let (Some(build), Some(lua)) = (&self.recipe, &self.lua) else {
            return self.effect.recipe.clone().ok_or_else(|| refusal(name, "it has no recipe"));
        };
        self.budget.arm(limits.load);
        let built = self
            .params(lua, params)
            .and_then(|p| build.call::<Value>(p))
            .and_then(|value| lua.from_value::<Recipe>(value));
        self.budget.disarm();
        built.map_err(|e| fault(name, &e, &self.budget))
    }

    pub(crate) fn frame(
        &mut self,
        frame: &Frame<'_>,
        fixtures: &[Fixture<'_>],
        cells: &[Cell],
        params: &BTreeMap<String, f32>,
        limits: Limits,
        out: &mut Vec<FrameValue>,
    ) -> Result<(), EffectError> {
        if let Some(phaser) = &self.effect.phaser {
            phaser.frame_of(frame, fixtures, cells, &self.inputs.written, out);
            return Ok(());
        }
        let (Some(run), Some(lua)) = (self.frame.clone(), self.lua.clone()) else {
            return Err(refusal(&self.effect.name, "it has no frame function"));
        };
        self.budget.arm(limits.frame);
        let ran = self.run_frame(&lua, &run, frame, fixtures, cells, params, out);
        self.budget.disarm();
        ran.map_err(|e| fault(&self.effect.name, &e, &self.budget))
    }

    #[expect(clippy::too_many_arguments, reason = "a frame's inputs, each its own")]
    fn run_frame(
        &mut self,
        lua: &Lua,
        run: &Function,
        frame: &Frame<'_>,
        fixtures: &[Fixture<'_>],
        cells: &[Cell],
        params: &BTreeMap<String, f32>,
        out: &mut Vec<FrameValue>,
    ) -> mlua::Result<()> {
        let ctx = self.ctx(lua, frame)?;
        let params = self.params_kept(lua, params)?;
        let Inputs {
            fixtures: tables,
            attributes,
            places: kept_places,
            ..
        } = &mut self.inputs;
        let now = key(fixtures);
        if kept_places.0 != now || kept_places.1.len() != fixtures.len() {
            *kept_places = (now, places(fixtures));
        }
        for (k, (fixture, cell)) in fixtures.iter().zip(cells).enumerate() {
            if tables.get(k).is_none_or(|t| !t.is_for(fixture)) {
                let made = FixtureTable::new(lua, fixture)?;
                match tables.get_mut(k) {
                    Some(slot) => *slot = made,
                    None => tables.push(made),
                }
            }
            let Some(kept) = tables.get(k) else { continue };
            let table = &kept.table;
            table.raw_set("index", fixture.index)?;
            table.raw_set("count", fixture.count)?;
            table.raw_set("x", fixture.place[0])?;
            table.raw_set("y", fixture.place[1])?;
            table.raw_set("z", fixture.place[2])?;
            let place = kept_places.1.get(k).copied().unwrap_or_default();
            table.raw_set("side", place.side)?;
            table.raw_set("height", place.height)?;
            table.raw_set("depth", place.depth)?;
            table.raw_set("rank", place.rank)?;
            table.raw_set("column", place.column)?;
            table.raw_set("columns", place.columns)?;
            table.raw_set("row", place.row)?;
            table.raw_set("rows", place.rows)?;
            table.raw_set("unit", cell.unit)?;
            table.raw_set("units", cell.units)?;
            for (i, g) in cell.grid.iter().enumerate() {
                kept.grid.raw_set(i + 1, *g)?;
            }
            table.raw_set("phase", cell.phase)?;
            table.raw_set("fade", cell.fade)?;
            table.raw_set("delay", cell.delay)?;
            table.raw_set("speed", cell.speed)?;
            let values: Option<Table> = run.call((&ctx, table, &params))?;
            let Some(values) = values else { continue };
            for pair in values.pairs::<mlua::LuaString, Value>() {
                let (name, value) = pair?;
                // A number sets; `{ rel = v }` adds to what is set.
                let (value, relative) = match value {
                    Value::Table(t) => (t.raw_get::<f32>("rel")?, true),
                    other => (f32::from_lua(other, lua)?, false),
                };
                let name = name.to_str()?;
                // 0/0 (a spread over one fixture) is no level: the last good
                // frame, not a head thrown to the end of its travel.
                if !value.is_finite() {
                    return Err(mlua::Error::runtime(format!("{} is {value}", &*name)));
                }
                let attr = match attributes.get(&*name) {
                    Some(attr) => attr.clone(),
                    None => {
                        let attr = attribute(&name);
                        attributes.insert(name.to_string(), attr.clone());
                        attr
                    }
                };
                out.push(FrameValue {
                    chan: fixture.chan,
                    attr,
                    value,
                    relative,
                });
            }
        }
        Ok(())
    }

    /// `ctx` for `frame`: the table kept, its fields set again.
    fn ctx(&mut self, lua: &Lua, frame: &Frame<'_>) -> mlua::Result<Table> {
        if self.inputs.ctx.is_none() {
            let made = Ctx {
                ctx: lua.create_table()?,
                audio: lua.create_table()?,
                tracks: lua.create_table()?,
                hits: lua.create_table()?,
                section: lua.create_table()?,
                pieces: Vec::new(),
            };
            made.ctx.raw_set("audio", &made.audio)?;
            made.ctx.raw_set("hits", &made.hits)?;
            made.audio.raw_set("tracks", &made.tracks)?;
            self.inputs.ctx = Some(made);
        }
        let Some(kept) = self.inputs.ctx.as_mut() else {
            return Err(mlua::Error::runtime("ctx was just made"));
        };
        let Ctx {
            ctx,
            audio,
            tracks,
            hits,
            section,
            pieces,
        } = kept;
        ctx.raw_set("secs", frame.secs)?;
        ctx.raw_set("beats", frame.beats)?;
        ctx.raw_set("beat_phase", frame.beat_phase)?;
        ctx.raw_set("bar_phase", frame.bar_phase)?;
        ctx.raw_set("tempo", frame.tempo)?;
        match &frame.section {
            Some(now) => {
                section.raw_set("name", now.name)?;
                section.raw_set("index", now.index)?;
                section.raw_set("phase", now.phase)?;
                section.raw_set("beats", now.beats)?;
                section.raw_set("length", now.length)?;
                ctx.raw_set("section", &*section)?;
            }
            None => ctx.raw_set("section", Value::Nil)?,
        }
        audio.raw_set("level", frame.audio.level)?;
        audio.raw_set("low", frame.audio.low)?;
        audio.raw_set("mid", frame.audio.mid)?;
        audio.raw_set("high", frame.audio.high)?;
        for (name, level) in frame.audio.tracks {
            tracks.raw_set(*name, *level)?;
        }
        // A piece heard before and not now is gone from `ctx.hits`.
        for (name, _) in pieces.iter() {
            if !frame.hits.iter().any(|hit| hit.piece == name) {
                hits.raw_set(name.as_str(), Value::Nil)?;
            }
        }
        for hit in frame.hits {
            let at = match pieces.iter().position(|(name, _)| name == hit.piece) {
                Some(at) => at,
                None => {
                    pieces.push((hit.piece.to_string(), lua.create_table()?));
                    pieces.len() - 1
                }
            };
            let Some((_, table)) = pieces.get(at) else { continue };
            table.raw_set("level", hit.level)?;
            table.raw_set("since", hit.since)?;
            table.raw_set("at", hit.at)?;
            table.raw_set("strength", hit.strength)?;
            table.raw_set("next", hit.next)?;
            table.raw_set("next_strength", hit.next_strength)?;
            hits.raw_set(hit.piece, table)?;
        }
        Ok(ctx.clone())
    }

    /// The params table for `given`, made again only when they changed.
    fn params_kept(&mut self, lua: &Lua, given: &BTreeMap<String, f32>) -> mlua::Result<Table> {
        if let Some((was, table)) = &self.inputs.params
            && was == given
        {
            return Ok(table.clone());
        }
        let table = self.params(lua, given)?;
        self.inputs.params = Some((given.clone(), table.clone()));
        Ok(table)
    }

    /// The params table: each declared default, overlaid with `given`
    /// clamped to its range.
    fn params(&self, lua: &Lua, given: &BTreeMap<String, f32>) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        for (name, param) in &self.effect.params {
            let value = given.get(name).map_or(param.default, |v| param.clamp(*v));
            table.raw_set(name.as_str(), value)?;
        }
        Ok(table)
    }
}

impl FixtureTable {
    /// `fixture`'s table: who it is (its chan, groups and attributes); the
    /// rest is set each frame.
    fn new(lua: &Lua, fixture: &Fixture<'_>) -> mlua::Result<Self> {
        let table = lua.create_table()?;
        table.raw_set("chan", fixture.chan)?;
        let grid = lua.create_sequence_from([0.0_f32; 3])?;
        table.raw_set("grid", &grid)?;
        let groups = lua.create_table()?;
        for group in fixture.groups {
            groups.raw_set(*group, true)?;
        }
        table.raw_set("groups", groups)?;
        let can = lua.create_table()?;
        for attr in fixture.can {
            can.raw_set(attribute_name(attr), true)?;
        }
        table.raw_set("can", can)?;
        Ok(Self {
            table,
            grid,
            chan: fixture.chan,
            groups: fixture.groups.iter().map(|g| (*g).to_string()).collect(),
            can: fixture.can.to_vec(),
        })
    }

    /// It was made for `fixture`.
    fn is_for(&self, fixture: &Fixture<'_>) -> bool {
        self.chan == fixture.chan && self.groups.iter().map(String::as_str).eq(fixture.groups.iter().copied()) && self.can == fixture.can
    }
}

/// A fresh state: Luau's own library less what reaches outside, `use`
/// for the library's modules, the budget's interrupt, read-only globals.
fn sandbox(modules: &BTreeMap<String, String>, budget: &Arc<Budget>, limits: Limits) -> mlua::Result<Lua> {
    luau_web_ready();
    let lua = Lua::new();
    lua.set_memory_limit(limits.memory)?;
    let watch = budget.clone();
    lua.set_interrupt(move |_| {
        if watch.over() {
            watch.tripped.store(true, Ordering::Relaxed);
            return Err(mlua::Error::runtime("the effect ran over its time budget"));
        }
        Ok(VmState::Continue)
    });
    let globals = lua.globals();
    for name in [
        "require",
        "loadstring",
        "getfenv",
        "setfenv",
        "dofile",
        "loadfile",
        "load",
        "collectgarbage",
        "print",
    ] {
        globals.raw_set(name, mlua::Nil)?;
    }
    let os = lua.create_table()?;
    globals.raw_set("os", os)?;
    let cache = lua.create_table()?;
    let sources = modules.clone();
    let use_module = lua.create_function(move |lua, name: String| {
        if let Some(found) = cache.raw_get::<Option<Value>>(name.as_str())? {
            return Ok(found);
        }
        let source = sources
            .get(&name)
            .ok_or_else(|| mlua::Error::runtime(format!("no module `{name}` in the library (a file `_{name}.luau`)")))?;
        let value: Value = lua.load(source.as_str()).set_name(format!("=_{name}.luau")).eval()?;
        cache.raw_set(name.as_str(), value.clone())?;
        Ok(value)
    })?;
    globals.raw_set("use", use_module)?;
    // The same every run: a random look is the one that was programmed, and
    // the same on every machine that plays the show.
    globals.raw_get::<Table>("math")?.raw_get::<Function>("randomseed")?.call::<()>(1)?;
    lua.sandbox(true)?;
    Ok(lua)
}

/// The value a module returns, read as `T`: data kept as a module (the
/// bundles) rather than an effect.
pub(crate) fn module_value<T: serde::de::DeserializeOwned>(
    name: &str,
    modules: &BTreeMap<String, String>,
    limits: Limits,
) -> Result<T, EffectError> {
    let budget = Arc::new(Budget {
        epoch: Instant::now(),
        deadline: AtomicU64::new(u64::MAX),
        tripped: AtomicBool::new(false),
    });
    let file = format!("_{name}");
    let read = sandbox(modules, &budget, limits).and_then(|lua| {
        budget.arm(limits.load);
        let value = lua
            .load("return use(...)")
            .set_name("=library")
            .call::<Value>(name)
            .and_then(|v| lua.from_value::<T>(v));
        budget.disarm();
        value
    });
    read.map_err(|e| fault(&file, &e, &budget))
}

type Declared = (Effect, Option<Function>, Option<Function>);

/// Runs the file and reads the table it returns.
fn declare(lua: &Lua, name: &str, text: &str) -> mlua::Result<Declared> {
    let Value::Table(table) = lua.load(text).set_name(format!("={name}.luau")).eval::<Value>()? else {
        return Err(mlua::Error::runtime("the file must return a table"));
    };
    let params: BTreeMap<String, Param> = match table.raw_get::<Value>("params")? {
        Value::Nil => BTreeMap::new(),
        value => lua.from_value(value)?,
    };
    let (recipe, built) = match table.raw_get::<Value>("recipe")? {
        Value::Function(f) => (Some(f), None),
        Value::Nil => (None, None),
        value => (None, Some(lua.from_value::<Recipe>(value)?)),
    };
    let frame = table.raw_get::<Option<Function>>("frame")?;
    let phaser: Option<Phaser> = match table.raw_get::<Value>("phaser")? {
        Value::Nil => None,
        value => Some(lua.from_value(value)?),
    };
    let matricks = match table.raw_get::<Value>("matricks")? {
        Value::Nil => None,
        Value::String(name) => Some(MatricksRef::Named(name.to_str()?.to_string())),
        value => Some(MatricksRef::Inline(lua.from_value::<Matricks>(value)?)),
    };
    let plays = recipe.is_some() || built.is_some() || frame.is_some() || phaser.is_some();
    if !plays && !matches!(matricks, Some(MatricksRef::Inline(_))) {
        return Err(mlua::Error::runtime(
            "an effect needs a `recipe`, a `phaser` or a `frame`; a MAtricks preset a `matricks` table",
        ));
    }
    let effect = Effect {
        name: name.to_string(),
        family: table.raw_get::<Option<String>>("family")?.unwrap_or_default(),
        about: table.raw_get::<Option<String>>("about")?.unwrap_or_default(),
        params,
        recipe: built,
        per_frame: frame.is_some() || phaser.is_some(),
        phaser,
        matricks,
        preset: !plays,
        kind: table.raw_get::<Option<String>>("kind")?.unwrap_or_default(),
        weight: table.raw_get::<Option<String>>("weight")?.unwrap_or_default(),
        tags: match table.raw_get::<Value>("tags")? {
            Value::Nil => Vec::new(),
            value => lua.from_value(value)?,
        },
        song: table.raw_get::<Option<String>>("song")?,
        alias: table.raw_get::<Option<String>>("alias")?,
        not_portable: table.raw_get::<Option<String>>("not_portable")?,
    };
    Ok((effect, recipe, frame))
}

fn refusal(name: &str, why: &str) -> EffectError {
    EffectError {
        effect: name.to_string(),
        line: None,
        message: why.to_string(),
        over_budget: false,
    }
}

/// A Luau error as an [`EffectError`], with the file's line where the
/// message has one (`chase.luau:12: …`).
fn fault(name: &str, error: &mlua::Error, budget: &Budget) -> EffectError {
    let over_budget = budget.tripped.swap(false, Ordering::Relaxed) || matches!(error, mlua::Error::MemoryError(_));
    let text = match error {
        mlua::Error::CallbackError { cause, .. } => cause.to_string(),
        other => other.to_string(),
    };
    let first = text.lines().next().unwrap_or_default().to_string();
    let file = format!("{name}.luau:");
    let (line, message) = first
        .find(&file)
        .and_then(|at| {
            let rest = first.get(at + file.len()..)?;
            let (digits, message) = rest.split_once(':')?;
            Some((digits.trim().parse().ok(), message.trim().to_string()))
        })
        .unwrap_or((None, first.clone()));
    EffectError {
        effect: name.to_string(),
        line,
        message,
        over_budget,
    }
}

/// In a browser, Luau's C++ constructors run before the first state.
fn luau_web_ready() {
    #[cfg(target_arch = "wasm32")]
    luau_web::ready();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that is data alone lets its script's machine go once read;
    /// one with a function to call keeps it.
    #[test]
    fn only_a_file_with_a_function_keeps_its_machine() {
        let kept = |text: &str| {
            Loaded::compile("it", text, &BTreeMap::new(), Limits::default())
                .expect("loads")
                .lua
                .is_some()
        };
        assert!(!kept("return { matricks = { wings = 2 } }"));
        assert!(kept("return { frame = function(ctx, f, p) return { dimmer = 1 } end }"));
    }
}
