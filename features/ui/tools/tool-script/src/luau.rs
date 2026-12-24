//! A Luau tool: a sandboxed state running the script, its `input` called
//! for each event.

use mlua::{Function, Lua, LuaSerdeExt, Value as LuaValue};
use serde_json::Value;

use crate::{LUAU_MEMORY, ScriptError};

pub(crate) struct Luau {
    lua: Lua,
}

impl Luau {
    /// The script `source` (named `name`, for errors), run once, its
    /// `input` function kept.
    pub(crate) fn load(name: &str, source: &str) -> Result<Luau, ScriptError> {
        #[cfg(target_arch = "wasm32")]
        luau_web::ready();
        let lua = Lua::new();
        lua.set_memory_limit(LUAU_MEMORY)
            .map_err(|why| ScriptError::Load(why.to_string()))?;
        lua.sandbox(true).map_err(|why| ScriptError::Load(why.to_string()))?;
        lua.load(source)
            .set_name(name)
            .exec()
            .map_err(|why| ScriptError::Load(why.to_string()))?;
        lua.globals()
            .get::<Function>("input")
            .map_err(|_| ScriptError::Load(format!("{name} defines no `input(event)` function")))?;
        Ok(Luau { lua })
    }

    /// `input(event)`'s answer, as JSON.
    pub(crate) fn answer(&mut self, event: &Value) -> Result<Value, ScriptError> {
        let input: Function = self.lua.globals().get("input").map_err(|why| ScriptError::Run(why.to_string()))?;
        let event = self.lua.to_value(event).map_err(|why| ScriptError::Run(why.to_string()))?;
        let answered: LuaValue = input.call(event).map_err(|why| ScriptError::Run(why.to_string()))?;
        match answered {
            LuaValue::Nil => Ok(Value::Null),
            other => self.lua.from_value(other).map_err(|why| ScriptError::Reply(why.to_string())),
        }
    }
}
