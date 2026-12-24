//! Tools people write themselves: a Luau script or a WebAssembly module
//! as an editing tool (`tool::Tool`), loaded at run time, no rebuild. Its
//! only output is named action calls (`item.split_item id=12 at=3.5`), the
//! same a key, a menu or `session do` sends: what a tool of yours does is
//! traced, undoable and could be done by name.
//!
//! Each input reaches the script as one event (JSON, [`event`]): what it
//! is (`press`, `move`, `release`, `wheel`, `key`, `cancel`), where (`x`,
//! `y`, and `seconds` when the view maps time), what's under the pointer
//! (`under`: each anchor's `id`, `kind` and `parent`, topmost first), the
//! keys held, the button and clicks. It answers with nothing, `"pass"`, or
//! a reply ([`reply`]): `{cursor = "…"}`, `{preview = {calls…}, readout =
//! "…"}` (applied live, written nowhere), `{commit = {calls…}}` (one undo
//! step), `{cancel = true}`, with `done = true` to disarm. A `cancel`
//! event always cancels, whatever the tool answers. A call is
//! `{action = "item.split_item", id = 12, at = 3.5}`.
//!
//! - **Luau**: the script defines `function input(event) … end`; it keeps
//!   what it likes in its own globals between events. Sandboxed (no files,
//!   no OS), its memory capped.
//! - **WebAssembly**: the module exports `memory`, `alloc(len) -> ptr` and
//!   `input(ptr, len) -> i64` (the reply's `ptr << 32 | len`, 0 for none),
//!   events and replies as UTF-8 JSON in its memory. Its fuel is capped
//!   per event.
//!
//! Both run everywhere the app does: Luau from source (a browser through
//! `luau-web`), WebAssembly by interpretation (`wasmi`, no JIT on iOS).

mod luau;
#[cfg(test)]
mod tests;
mod wasm;

use action_call::Call;
use serde_json::{Value, json};
use tool::{Along, Geometry, Input, Mark, Out};

/// The most memory a Luau tool may hold, bytes.
pub const LUAU_MEMORY: usize = 16 * 1024 * 1024;
/// The most instructions a WebAssembly tool may run for one event.
pub const WASM_FUEL: u64 = 50_000_000;

/// Why a tool of yours didn't load or didn't answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    /// The file isn't a Luau script or a WebAssembly module by its name.
    Kind(String),
    /// It didn't load: its words or its module are wrong, or it lacks
    /// `input`.
    Load(String),
    /// It failed on an event (an error, out of fuel or memory).
    Run(String),
    /// Its reply isn't one ([`reply`]).
    Reply(String),
}

impl core::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ScriptError::Kind(why) => write!(f, "not a tool: {why}"),
            ScriptError::Load(why) => write!(f, "didn't load: {why}"),
            ScriptError::Run(why) => write!(f, "failed: {why}"),
            ScriptError::Reply(why) => write!(f, "answered wrongly: {why}"),
        }
    }
}

/// What runs a tool's events: its engine.
enum Runner {
    Luau(luau::Luau),
    Wasm(Box<wasm::Wasm>),
}

impl Runner {
    /// The tool's reply to `event`.
    fn answer(&mut self, event: &Value) -> Result<Value, ScriptError> {
        match self {
            Runner::Luau(luau) => luau.answer(event),
            Runner::Wasm(wasm) => wasm.answer(event),
        }
    }
}

/// A tool of yours, ready to take input.
pub struct ScriptTool {
    id: String,
    runner: Runner,
    /// What went wrong last, for the window to say.
    failed: Option<ScriptError>,
    /// Whether a gesture is under way (pressed, not yet let go, committed
    /// or cancelled): a move or a release outside one isn't the tool's.
    holding: bool,
}

impl ScriptTool {
    /// The tool in the file `name` (by its extension: `.luau`/`.lua` or
    /// `.wasm`) holding `bytes`, its id `ext.<name without extension>`.
    ///
    /// # Errors
    /// The name says neither kind, or it doesn't load.
    pub fn from_file(name: &str, bytes: &[u8]) -> Result<ScriptTool, ScriptError> {
        let (stem, extension) = name.rsplit_once('.').ok_or_else(|| ScriptError::Kind(name.to_owned()))?;
        let id = format!("ext.{stem}");
        let runner = match extension {
            "luau" | "lua" => Runner::Luau(luau::Luau::load(name, &String::from_utf8_lossy(bytes))?),
            "wasm" => Runner::Wasm(Box::new(wasm::Wasm::load(bytes)?)),
            other => return Err(ScriptError::Kind(format!("{name}: .{other} is neither .luau nor .wasm"))),
        };
        Ok(ScriptTool {
            id,
            runner,
            failed: None,
            holding: false,
        })
    }

    /// What went wrong on the last event, if it did.
    #[must_use]
    pub fn failed(&self) -> Option<&ScriptError> {
        self.failed.as_ref()
    }
}

impl tool::Tool for ScriptTool {
    type Action = Call;

    fn id(&self) -> &str {
        &self.id
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Call> {
        match input {
            Input::Press { .. } => self.holding = true,
            // A gesture cancelled (or never begun) has nothing to move or let go.
            Input::Move { .. } | Input::Release { .. } if !self.holding => return Out::Nothing,
            _ => {}
        }
        let answered = self.runner.answer(&event(geometry, input)).and_then(|value| reply(&value));
        // A cancel is told to the tool (to forget its gesture), and always
        // cancels, whatever it answers: nothing is written.
        if *input == Input::Cancel {
            self.failed = answered.err();
            self.holding = false;
            return Out::Cancel;
        }
        let out = match answered {
            Ok(out) => {
                self.failed = None;
                out
            }
            Err(why) => {
                self.failed = Some(why);
                Out::Cancel
            }
        };
        let ends = matches!(out, Out::Commit(_) | Out::Done(_) | Out::Cancel | Out::Pass) || matches!(input, Input::Release { .. });
        if ends {
            self.holding = false;
        }
        out
    }
}

/// An input as a tool of yours reads it: what it is, where, the time
/// there, what's under it, the keys held.
#[must_use]
pub fn event(geometry: &Geometry, input: &Input) -> Value {
    let place = |at: tool::Point| {
        let under: Vec<Value> = geometry
            .at(at)
            .iter()
            .map(|anchor| json!({"id": anchor.id, "kind": anchor.kind, "parent": anchor.parent}))
            .collect();
        json!({"x": at.x, "y": at.y, "seconds": geometry.to_unit(Along::X, "seconds", at.x), "under": under})
    };
    let with = |mut base: Value, input: &str, extra: Value| {
        base["input"] = json!(input);
        if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
            base.extend(extra.clone());
        }
        base
    };
    match input {
        Input::Hover { at, .. } => with(place(*at), "hover", json!({})),
        Input::Press {
            at, held, button, clicks, ..
        } => with(place(*at), "press", json!({"held": held, "button": button, "clicks": clicks})),
        Input::Move { at, held } => with(place(*at), "move", json!({"held": held})),
        Input::Release { at, held } => with(place(*at), "release", json!({"held": held})),
        Input::Wheel { at, lines, across, held } => with(place(*at), "wheel", json!({"held": held, "lines": lines, "across": across})),
        Input::Key { name, held } => json!({"input": "key", "name": name, "held": held}),
        Input::Cancel => json!({"input": "cancel"}),
    }
}

/// A tool's reply as what it says: nothing (`null`), `"pass"`, or a reply
/// table ([the module docs](self)).
///
/// # Errors
/// A reply that isn't one, or a call in it that isn't a call.
pub fn reply(value: &Value) -> Result<Out<Call>, ScriptError> {
    let calls = |field: &str| -> Result<Vec<Call>, ScriptError> {
        let Some(list) = value.get(field) else { return Ok(Vec::new()) };
        // Luau has one table for both: an empty one reads as `{}`.
        if list.as_object().is_some_and(serde_json::Map::is_empty) {
            return Ok(Vec::new());
        }
        let list = list
            .as_array()
            .ok_or_else(|| ScriptError::Reply(format!("`{field}` is a list of calls")))?;
        list.iter()
            .map(|call| serde_json::from_value::<Call>(call.clone()).map_err(|why| ScriptError::Reply(format!("`{field}`: {why}"))))
            .collect()
    };
    match value {
        Value::Null => return Ok(Out::Nothing),
        Value::String(word) if word == "pass" => return Ok(Out::Pass),
        Value::Object(_) => {}
        other => return Err(ScriptError::Reply(format!("{other} is neither nothing, \"pass\" nor a reply"))),
    }
    let done = value.get("done").and_then(Value::as_bool).unwrap_or(false);
    if value.get("cancel").and_then(Value::as_bool).unwrap_or(false) {
        return Ok(Out::Cancel);
    }
    if value.get("commit").is_some() || done {
        let committed = calls("commit")?;
        return Ok(if done { Out::Done(committed) } else { Out::Commit(committed) });
    }
    if value.get("preview").is_some() {
        let readout = value.get("readout").and_then(Value::as_str).map(str::to_owned);
        return Ok(Out::Preview {
            actions: calls("preview")?,
            readout,
        });
    }
    if let Some(cursor) = value.get("cursor").and_then(Value::as_str) {
        return Ok(Out::Cursor(cursor.to_owned()));
    }
    Ok(Out::Nothing)
}
