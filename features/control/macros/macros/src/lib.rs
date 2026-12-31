//! Macros: several actions under one name, run as one undo step.
//!
//! - [`Macro`]: its name and its [`Step`]s, each an action by name
//!   ([`action_call::Call`]) and what it's done to ([`Target`]). A step
//!   names no item or track of a song: what's selected when it runs is put
//!   in then ([`Step::calls`]), so a macro kept in one song works in another.
//! - [`MacroAction`]: list, save, delete, run and record them.
//! - [`checked`]: what a macro must be to be kept, so one that can't run is
//!   refused when it's saved and not half way through.
//! - [`shipped`]: the ones that come with the app.
//!
//! Who runs one (a window) holds the undo step open, and takes all of it
//! back when a step is refused. This only says what the steps are.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod shipped;
#[cfg(test)]
mod tests;

use alloc::{string::String, vec, vec::Vec};

use action_call::{Call, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use shipped::shipped;

/// The most steps a macro has.
pub const MOST_STEPS: usize = 200;

/// What a step is done to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// What its own arguments say. A command of the keymap's says nothing
    /// and takes what's selected by itself.
    #[default]
    AsSaid,
    /// The selection as a whole: its argument `on`.
    Selection,
    /// Every selected item, one after another: its argument `id`.
    EachItem,
    /// Every selected track: its argument `id`.
    EachTrack,
    /// The edit groups of the selected track's kit: its argument `group`.
    Kit,
}

/// One action of a macro.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub run: Call,
    #[serde(default)]
    pub target: Target,
}

/// What's selected as a step runs, by id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selected {
    /// The selection as the arrange requests take it. None: nothing.
    pub on: Option<Value>,
    pub items: Vec<u64>,
    pub tracks: Vec<u64>,
    /// Edit groups.
    pub kit: Vec<u64>,
}

impl Step {
    /// The calls it makes on `selected`: none when it wants a selection and
    /// there isn't one.
    #[must_use]
    pub fn calls(&self, selected: &Selected) -> Vec<Call> {
        let each = |field: &str, ids: &[u64]| ids.iter().map(|id| self.run.clone().with(field, Value::Uint(*id))).collect();
        match self.target {
            Target::AsSaid => vec![self.run.clone()],
            Target::Selection => selected.on.iter().map(|on| self.run.clone().with("on", on.clone())).collect(),
            Target::EachItem => each("id", &selected.items),
            Target::EachTrack => each("id", &selected.tracks),
            Target::Kit => each("group", &selected.kit),
        }
    }
}

/// What happens when a step is refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnRefusal {
    /// It stops, and everything it did is taken back.
    #[default]
    TakeBack,
    /// That step is left out and the rest go on.
    Skip,
}

/// Actions run one after another under one name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Macro {
    pub name: String,
    /// What it's for, in a line.
    #[serde(default)]
    pub says: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub on_refusal: OnRefusal,
}

/// Everything anyone can do to macros. As JSON `{"action": "run_macro",
/// "name": "Quantize the kit"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MacroAction {
    /// Every macro here, the shipped ones among them.
    ListMacros,
    /// Keep a macro on this device; one of yours with its name is replaced.
    SaveMacro {
        #[serde(rename = "macro")]
        saved: Macro,
    },
    /// Delete one of yours.
    DeleteMacro { name: String },
    /// Run one on what's selected in the window, as one undo step. Refused
    /// part way, everything it did is taken back.
    RunMacro { name: String },
    /// Start noting what's done in the window as steps, or stop and answer
    /// them. Save them with `save_macro`.
    RecordMacro { on: bool },
}

/// Why a macro action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MacroError {
    #[error("a macro needs a name")]
    NoName,
    #[error("a macro needs a step")]
    NoSteps,
    #[error("{count} steps are more than the {MOST_STEPS} a macro has")]
    TooManySteps { count: usize },
    #[error("there's no macro called {name}")]
    NoSuchMacro { name: String },
    #[error("{name} comes with the app: save yours under another name")]
    Shipped { name: String },
    #[error("step {step}, {action}: {why}")]
    BadStep { step: usize, action: String, why: String },
    #[error("a macro is running")]
    Running,
}

/// `saved` as it's kept, or why it isn't. `check` says why a call isn't an
/// action with arguments that action takes.
pub fn checked(saved: &Macro, check: &dyn Fn(Call) -> Result<(), String>) -> Result<Macro, MacroError> {
    let name = saved.name.trim();
    if name.is_empty() {
        return Err(MacroError::NoName);
    }
    if shipped().iter().any(|other| other.name == name) {
        return Err(MacroError::Shipped { name: name.into() });
    }
    if saved.steps.is_empty() {
        return Err(MacroError::NoSteps);
    }
    if saved.steps.len() > MOST_STEPS {
        return Err(MacroError::TooManySteps { count: saved.steps.len() });
    }
    // Something of each, so that every step has its arguments whole.
    let anything = Selected {
        on: Some(Value::Map([(String::from("tracks"), Value::List(vec![Value::Uint(1)]))].into())),
        items: vec![1],
        tracks: vec![1],
        kit: vec![1],
    };
    for (n, step) in saved.steps.iter().enumerate() {
        let bad = |why| MacroError::BadStep {
            step: n + 1,
            action: step.run.name.clone(),
            why,
        };
        if let Some(why) = never(&step.run) {
            return Err(bad(why.into()));
        }
        step.calls(&anything).into_iter().try_for_each(check).map_err(bad)?;
    }
    Ok(Macro {
        name: name.into(),
        ..saved.clone()
    })
}

/// Why `run` is no step, whatever its arguments: it would end the undo
/// step the macro is, or run macros without end.
fn never(run: &Call) -> Option<&'static str> {
    let name = run.parsed_name();
    match (name.contract, name.action) {
        (Some("macros"), _) | (None, "run_macro" | "save_macro" | "delete_macro" | "record_macro") => Some("a macro runs no macros"),
        (Some("history" | "project_history"), _)
        | (Some("command") | None, "undo" | "redo")
        | (None, "begin_history_step" | "end_history_step" | "restore_history") => Some("a macro is one undo step and can't undo in it"),
        _ => None,
    }
}

/// The JSON Schema of [`MacroAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(MacroAction)
}
