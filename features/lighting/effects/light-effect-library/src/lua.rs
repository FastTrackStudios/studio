//! One effect file in its own sandboxed Luau state, within a budget.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use light_show::Recipe;
use mlua::{FromLua, Function, Lua, LuaSerdeExt, Table, Value, VmState};

use crate::frame::{Fixture, Frame, FrameValue, attribute, attribute_name};
use crate::matricks::{Cell, Matricks};
use crate::phaser::Phaser;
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
    lua: Lua,
    budget: Arc<Budget>,
    recipe: Option<Function>,
    frame: Option<Function>,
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
        let mut loaded = Self {
            effect,
            lua,
            budget,
            recipe,
            frame,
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
        let Some(build) = &self.recipe else {
            return self.effect.recipe.clone().ok_or_else(|| refusal(name, "it has no recipe"));
        };
        self.budget.arm(limits.load);
        let built = self
            .params(params)
            .and_then(|p| build.call::<Value>(p))
            .and_then(|value| self.lua.from_value::<Recipe>(value));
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
            phaser.frame(frame, fixtures, cells, out);
            return Ok(());
        }
        let Some(run) = &self.frame else {
            return Err(refusal(&self.effect.name, "it has no frame function"));
        };
        self.budget.arm(limits.frame);
        let ran = self.run_frame(run, frame, fixtures, cells, params, out);
        self.budget.disarm();
        ran.map_err(|e| fault(&self.effect.name, &e, &self.budget))
    }

    fn run_frame(
        &self,
        run: &Function,
        frame: &Frame<'_>,
        fixtures: &[Fixture<'_>],
        cells: &[Cell],
        params: &BTreeMap<String, f32>,
        out: &mut Vec<FrameValue>,
    ) -> mlua::Result<()> {
        let lua = &self.lua;
        let ctx = lua.to_value(frame)?;
        if let Value::Table(ctx) = &ctx {
            let hits = lua.create_table()?;
            for (drum, strength) in frame.hits {
                hits.raw_set(*drum, *strength)?;
            }
            ctx.raw_set("hits", hits)?;
        }
        let params = self.params(params)?;
        for (fixture, cell) in fixtures.iter().zip(cells) {
            let table = lua.create_table()?;
            table.raw_set("chan", fixture.chan)?;
            table.raw_set("index", fixture.index)?;
            table.raw_set("count", fixture.count)?;
            table.raw_set("x", fixture.place[0])?;
            table.raw_set("y", fixture.place[1])?;
            table.raw_set("z", fixture.place[2])?;
            table.raw_set("unit", cell.unit)?;
            table.raw_set("units", cell.units)?;
            table.raw_set("grid", lua.create_sequence_from(cell.grid)?)?;
            table.raw_set("phase", cell.phase)?;
            table.raw_set("fade", cell.fade)?;
            table.raw_set("delay", cell.delay)?;
            table.raw_set("speed", cell.speed)?;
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
            let values: Option<Table> = run.call((ctx.clone(), table, params.clone()))?;
            let Some(values) = values else { continue };
            for pair in values.pairs::<String, Value>() {
                let (attr, value) = pair?;
                // A number sets; `{ rel = v }` adds to what is set.
                let (value, relative) = match value {
                    Value::Table(t) => (t.raw_get::<f32>("rel")?, true),
                    other => (f32::from_lua(other, lua)?, false),
                };
                out.push(FrameValue {
                    chan: fixture.chan,
                    attr: attribute(&attr),
                    value,
                    relative,
                });
            }
        }
        Ok(())
    }

    /// The params table: each declared default, overlaid with `given`
    /// clamped to its range.
    fn params(&self, given: &BTreeMap<String, f32>) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        for (name, param) in &self.effect.params {
            let value = given.get(name).map_or(param.default, |v| param.clamp(*v));
            table.raw_set(name.as_str(), value)?;
        }
        Ok(table)
    }
}

/// A fresh state: Luau's own library less what reaches outside, `use`
/// for the library's modules, the budget's interrupt, read-only globals.
fn sandbox(modules: &BTreeMap<String, String>, budget: &Arc<Budget>, limits: Limits) -> mlua::Result<Lua> {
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
