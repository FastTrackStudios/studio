//! Macros: several actions under one name, run as one undo step.
//!
//! - [`Macro`]: its name and its [`Step`]s, each an action by name
//!   ([`action_call::Call`]) and what it's done to ([`Target`]). A step
//!   names no item or track of a song: what's selected when it runs is put
//!   in then ([`Step::calls`]), so a macro kept in one song works in another.
//! - [`MacroAction`]: list, save, delete, run and record them.
//! - [`checked`]: what a macro must be to be kept, so one that can't run is
//!   refused when it's saved and not half way through.
//! - [`Param`]: what a run may say otherwise ([`Macro::given`]): an argument
//!   written `{"param": "strength"}` is the one it was given, or its own.
//! - [`shipped`]: the ones that come with the app.
//! - [`Found`]: one of a place macros are kept ([`Place`]). One that came in a
//!   file runs once a person has read it ([`MacroAction::ReviewMacro`]).
//! - [`slug`]: a macro's name as an action's: `macro.tighten-the-kit`.
//!
//! Who runs one (a window) holds the undo step open, and takes all of it
//! back when a step is refused. This only says what the steps are.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod shipped;
#[cfg(test)]
mod tests;

use alloc::{collections::BTreeMap, string::String, vec, vec::Vec};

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
    /// What a run may say otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub on_refusal: OnRefusal,
}

/// What a run of a macro may say otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Param {
    pub name: String,
    /// What it's for, in a line.
    #[serde(default)]
    pub says: String,
    /// What it is unless a run says (a key says nothing).
    pub default: Value,
}

/// The field an argument names a [`Param`] in.
const PARAM: &str = "param";

/// What an action's name starts with when it's a macro's ([`slug`]).
pub const PREFIX: &str = "macro.";

/// `name` as an action's: small letters and figures, a dash between words.
#[must_use]
pub fn slug(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-").to_lowercase()
}

/// The macro an action's name is of: `tighten-the-kit` of `macro.tighten-the-kit`.
#[must_use]
pub fn called(action: &str) -> Option<&str> {
    action.strip_prefix(PREFIX).filter(|slug| !slug.is_empty())
}

impl Macro {
    /// Whether `name` is its name, or that as an action's.
    #[must_use]
    pub fn is_called(&self, name: &str) -> bool {
        self.name == name || slug(&self.name) == name
    }

    /// Its steps with what a run says of its parameters in them.
    pub fn given(&self, with: &BTreeMap<String, Value>) -> Result<Vec<Step>, MacroError> {
        if let Some(name) = with.keys().find(|name| self.params.iter().all(|param| param.name != **name)) {
            return Err(MacroError::NoSuchParam { name: name.clone() });
        }
        let value = |name: &str| {
            let param = self.params.iter().find(|param| param.name == name);
            let given = param.map(|param| with.get(name).unwrap_or(&param.default).clone());
            given.ok_or_else(|| MacroError::NoSuchParam { name: name.into() })
        };
        let step = |step: &Step| {
            let mut step = step.clone();
            step.run.args.values_mut().try_for_each(|arg| fill(arg, &value))?;
            Ok(step)
        };
        self.steps.iter().map(step).collect()
    }
}

/// Each `{"param": name}` in `arg` as its value.
fn fill(arg: &mut Value, value: &dyn Fn(&str) -> Result<Value, MacroError>) -> Result<(), MacroError> {
    match arg {
        Value::Map(fields) => {
            if let (1, Some(Value::Text(name))) = (fields.len(), fields.get(PARAM)) {
                *arg = value(name)?;
                return Ok(());
            }
            fields.values_mut().try_for_each(|field| fill(field, value))
        }
        Value::List(list) => list.iter_mut().try_for_each(|one| fill(one, value)),
        _ => Ok(()),
    }
}

/// Where a macro is kept. Of two with one name the first here is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Yours, with this device's settings.
    Yours,
    /// A file in this device's folder of macros.
    Folder,
    /// A file in the song's folder: it goes where the song goes.
    Song,
    /// It came with the app.
    Shipped,
}

/// A macro where it's kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Found {
    #[serde(rename = "macro")]
    pub made: Macro,
    pub place: Place,
    /// The file it's in, where it's in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// It came in a file and nobody here has read what it does: it doesn't run.
    pub unread: bool,
}

/// The macro `name` calls among `found`, if it may run.
pub fn to_run<'a>(found: &'a [Found], name: &str) -> Result<&'a Macro, MacroError> {
    let one = found.iter().find(|one| one.made.is_called(name));
    let one = one.ok_or_else(|| MacroError::NoSuchMacro { name: name.into() })?;
    if one.unread {
        return Err(MacroError::Unread {
            name: one.made.name.clone(),
        });
    }
    Ok(&one.made)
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
    /// Delete one of yours, or one in the song's folder or this device's.
    DeleteMacro { name: String },
    /// Run one on what's selected in the window, as one undo step. Refused
    /// part way, everything it did is taken back.
    RunMacro {
        name: String,
        /// Its parameters by name; its own where one isn't said.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        with: BTreeMap<String, Value>,
    },
    /// Start noting what's done in the window as steps, or stop and answer
    /// them. Save them with `save_macro`.
    RecordMacro { on: bool },
    /// Write a macro as a file others can have: into the song's folder
    /// (`song`), this device's folder of macros (`folder`), or any other
    /// folder by its path. Answers the file.
    ExportMacro { name: String, to: String },
    /// Put the macro in a file among this device's. It runs once a person
    /// has read what it does.
    ImportMacro { file: String },
    /// You've read the steps of a macro that came in a file: it may run here,
    /// until the file changes. A person's to say, in the Action List.
    ReviewMacro {
        /// As it was read.
        #[serde(rename = "macro")]
        read: Macro,
    },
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
    #[error("there's no parameter called {name}")]
    NoSuchParam { name: String },
    #[error("two parameters are called {name}")]
    ParamTwice { name: String },
    #[error("{name} came in a file: read what it does in the Action List and allow it there first")]
    Unread { name: String },
    #[error("only a person can allow a macro that came in a file")]
    PersonReviews,
    #[error("{file} isn't a macro: {why}")]
    BadFile { file: String, why: String },
    #[error("there's already a macro called {name}")]
    NameTaken { name: String },
    #[error("{file} couldn't be written: {why}")]
    NotWritten { file: String, why: String },
    #[error("there's already a different macro in {file}")]
    FileTaken { file: String },
    #[error("there's no folder for macros here")]
    NoFolder,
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
    for (n, param) in saved.params.iter().enumerate() {
        if saved.params[..n].iter().any(|other| other.name == param.name) {
            return Err(MacroError::ParamTwice { name: param.name.clone() });
        }
    }
    // Something of each, so that every step has its arguments whole.
    let anything = Selected {
        on: Some(Value::Map([(String::from("tracks"), Value::List(vec![Value::Uint(1)]))].into())),
        items: vec![1],
        tracks: vec![1],
        kit: vec![1],
    };
    for (n, step) in saved.given(&BTreeMap::new())?.iter().enumerate() {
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
        (Some("macros" | "macro"), _)
        | (None, "run_macro" | "save_macro" | "delete_macro" | "record_macro" | "export_macro" | "import_macro" | "review_macro") => {
            Some("a macro runs no macros")
        }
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
