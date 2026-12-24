//! A WebAssembly tool: the module instantiated once (importing nothing),
//! its `input` called for each event with the event's JSON in its memory.

use serde_json::Value;
use wasmi::{Config, Engine, Instance, Linker, Memory, Module, Store, TypedFunc};

use crate::{ScriptError, WASM_FUEL};

pub(crate) struct Wasm {
    store: Store<()>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    input: TypedFunc<(i32, i32), i64>,
}

impl Wasm {
    /// The module in `bytes`, with its `memory`, `alloc` and `input`.
    pub(crate) fn load(bytes: &[u8]) -> Result<Wasm, ScriptError> {
        let load = |why: wasmi::Error| ScriptError::Load(why.to_string());
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes).map_err(load)?;
        let mut store = Store::new(&engine, ());
        store.set_fuel(WASM_FUEL).map_err(load)?;
        let instance: Instance = Linker::<()>::new(&engine)
            .instantiate(&mut store, &module)
            .map_err(load)?
            .start(&mut store)
            .map_err(load)?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(|| ScriptError::Load("the module exports no `memory`".into()))?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "alloc")
            .map_err(|_| ScriptError::Load("the module exports no `alloc(len) -> ptr`".into()))?;
        let input = instance
            .get_typed_func::<(i32, i32), i64>(&store, "input")
            .map_err(|_| ScriptError::Load("the module exports no `input(ptr, len) -> i64`".into()))?;
        Ok(Wasm {
            store,
            memory,
            alloc,
            input,
        })
    }

    /// `input`'s answer to `event`, as JSON (none: null).
    pub(crate) fn answer(&mut self, event: &Value) -> Result<Value, ScriptError> {
        let run = |why: wasmi::Error| ScriptError::Run(why.to_string());
        self.store.set_fuel(WASM_FUEL).map_err(run)?;
        let said = event.to_string();
        let len = i32::try_from(said.len()).map_err(|_| ScriptError::Run("the event is too big".into()))?;
        let at = self.alloc.call(&mut self.store, len).map_err(run)?;
        self.memory
            .write(&mut self.store, offset(at)?, said.as_bytes())
            .map_err(|why| ScriptError::Run(why.to_string()))?;
        let answered = self.input.call(&mut self.store, (at, len)).map_err(run)?;
        let (ptr, len) = ((answered as u64 >> 32) as usize, (answered as u64 & 0xffff_ffff) as usize);
        if len == 0 {
            return Ok(Value::Null);
        }
        let mut out = vec![0u8; len];
        self.memory
            .read(&self.store, ptr, &mut out)
            .map_err(|why| ScriptError::Run(why.to_string()))?;
        serde_json::from_slice(&out).map_err(|why| ScriptError::Reply(why.to_string()))
    }
}

/// A pointer the module gave, as an offset into its memory.
fn offset(ptr: i32) -> Result<usize, ScriptError> {
    usize::try_from(ptr).map_err(|_| ScriptError::Run(format!("the module gave a pointer below zero: {ptr}")))
}
