//! Workflows: a job an agent is guided through step by step (mix a kit, comp
//! the takes), each step done only when what it was for can be read back.
//!
//! One folder of `workflows/` is one workflow: `workflow.json` (its steps,
//! and a check for each), `guide.md` (what an agent reads, a section a step)
//! and `proof.luau` (the job done on a made-up song by a script, with every
//! decision a fixed one). The prompt, the skill and the page of the docs are
//! made from the folder ([`words`]); nothing of it is written twice.
//!
//! - [`Workflow`], [`Step`], [`Check`]: what a folder says. A check is a read
//!   anyone can make, where to look in its answer, and what must be there.
//! - [`Run`]: one time through it: which steps are done, and what each was
//!   read as. Kept as a file in the song's folder ([`kept`]), so an agent
//!   goes on with it tomorrow, or another one does.
//! - [`lens::Workflows`]: the ops an agent uses (`workflow.begin`,
//!   `workflow.step_done`…), over whatever surface the app has.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub mod kept;
pub mod lens;
mod shipped;
#[cfg(test)]
mod tests;
pub mod words;

pub use shipped::shipped;

/// A job, step by step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub name: String,
    /// What it's for, in a line.
    pub says: String,
    #[serde(default)]
    pub args: Vec<Arg>,
    /// The tool sets its actions are in.
    #[serde(default)]
    pub sets: Vec<String>,
    /// What the app can't do yet that it needs, each in words. It's listed
    /// with these, and can't be begun.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_on: Vec<String>,
    pub steps: Vec<Step>,
    /// `guide.md`.
    #[serde(skip)]
    pub guide: String,
}

/// What a run is told.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arg {
    pub name: String,
    pub says: String,
    /// What it is unless a run says. None: a run has to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

/// One step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub goal: String,
    /// The ops it's done with, reads too.
    pub uses: Vec<String>,
    /// All of them hold when it's done.
    #[serde(default)]
    pub checks: Vec<Check>,
}

/// Something that can be read back once a step is done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// What it makes sure of, in words.
    pub says: String,
    /// The op read.
    pub read: String,
    /// Its arguments. `{"arg": "kit"}` anywhere in them is the run's.
    #[serde(default)]
    pub with: Value,
    /// An argument that is a list: read once for each of it, each one's
    /// fields taking the run's place in `{"arg": …}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub each: Option<String>,
    /// Where in the answer: fields and places in lists between `/`s, `*`
    /// for each of a list (all of them must hold, and there must be one).
    #[serde(default)]
    pub at: String,
    pub must: Must,
}

/// What must be there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Must {
    /// This.
    Be(Value),
    /// A number at least this (`{"arg": …}` too, as in the others).
    AtLeast(Value),
    AtMost(Value),
    /// A number no further than `within` from `to`.
    Near {
        to: Value,
        within: f64,
    },
    /// An empty list, or nothing.
    BeEmpty(bool),
}

/// Why a workflow op was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum WorkflowError {
    #[error("there's no workflow called {name}")]
    NoSuchWorkflow { name: String },
    #[error("{name} can't be begun yet: it waits on {}", on.join("; "))]
    Waits { name: String, on: Vec<String> },
    #[error("it isn't told {name}")]
    NoSuchArg { name: String },
    #[error("it has to be told {name}: {says}")]
    NotTold { name: String, says: String },
    #[error("there's no run {run} of a workflow in this song")]
    NoSuchRun { run: u64 },
    #[error("run {run} is over")]
    Over { run: u64 },
    #[error("there's no step called {step}")]
    NoSuchStep { step: String },
    #[error("{step} isn't next: {next} is")]
    OutOfOrder { step: String, next: String },
    #[error("{step} isn't done: {says}. {read} has {got} at `{at}`, and must {must}")]
    CheckFailed {
        step: String,
        says: String,
        read: String,
        at: String,
        got: String,
        must: String,
    },
    #[error("the song has no folder to keep a run in: save it first")]
    NoFolder,
    #[error("the run couldn't be kept: {why}")]
    NotKept { why: String },
}

/// One time through a workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub run: u64,
    pub workflow: String,
    pub args: BTreeMap<String, Value>,
    /// When it was begun, seconds since 1970.
    pub begun: u64,
    #[serde(default)]
    pub done: Vec<Done>,
    /// Given up, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abandoned: Option<u64>,
}

/// A step that's done, or left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub step: String,
    pub at: u64,
    /// What each check read, in words.
    #[serde(default)]
    pub read: Vec<String>,
    /// Why it was left out, unchecked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<String>,
}

impl Workflow {
    #[must_use]
    pub fn step(&self, name: &str) -> Option<&Step> {
        self.steps.iter().find(|step| step.name == name)
    }

    /// What a run is told, its own defaults where it isn't.
    ///
    /// # Errors
    /// An argument it hasn't, or one it needs and isn't told.
    pub fn told(&self, mut told: BTreeMap<String, Value>) -> Result<BTreeMap<String, Value>, WorkflowError> {
        if let Some(name) = told.keys().find(|name| self.args.iter().all(|arg| arg.name != **name)) {
            return Err(WorkflowError::NoSuchArg { name: name.clone() });
        }
        for arg in &self.args {
            if told.contains_key(&arg.name) {
                continue;
            }
            let Some(default) = &arg.default else {
                return Err(WorkflowError::NotTold {
                    name: arg.name.clone(),
                    says: arg.says.clone(),
                });
            };
            told.insert(arg.name.clone(), default.clone());
        }
        Ok(told)
    }
}

impl Run {
    /// The mark in the song's history from before a step: from before the
    /// run with none.
    #[must_use]
    pub fn mark(&self, after: Option<&str>) -> String {
        let to = after.map_or_else(|| "before".to_owned(), |step| format!("after {step}"));
        format!("{} {}: {to}", self.workflow, self.run)
    }

    /// The step to do now: none once it's over.
    #[must_use]
    pub fn next<'a>(&self, workflow: &'a Workflow) -> Option<&'a Step> {
        if self.abandoned.is_some() {
            return None;
        }
        workflow.steps.get(self.done.len())
    }

    /// `step`, if it's the one to do now.
    ///
    /// # Errors
    /// The run is over, there's no such step, or another comes first.
    pub fn due<'a>(&self, workflow: &'a Workflow, step: &str) -> Result<&'a Step, WorkflowError> {
        let next = self.next(workflow).ok_or(WorkflowError::Over { run: self.run })?;
        if workflow.step(step).is_none() {
            return Err(WorkflowError::NoSuchStep { step: step.into() });
        }
        if next.name != step {
            return Err(WorkflowError::OutOfOrder {
                step: step.into(),
                next: next.name.clone(),
            });
        }
        Ok(next)
    }
}

/// `value` with each `{"arg": name}` in it as `args` has it.
#[must_use]
pub fn filled(value: &Value, args: &BTreeMap<String, Value>) -> Value {
    match value {
        Value::Object(fields) => match fields.get("arg").and_then(Value::as_str) {
            Some(name) if fields.len() == 1 => args.get(name).cloned().unwrap_or_default(),
            _ => fields.iter().map(|(name, value)| (name.clone(), filled(value, args))).collect(),
        },
        Value::Array(list) => list.iter().map(|value| filled(value, args)).collect(),
        other => other.clone(),
    }
}

/// What's at `at` in `value`: one thing, or one for each a `*` stands for.
fn found<'a>(value: &'a Value, at: &str) -> Vec<&'a Value> {
    let mut there = vec![value];
    for part in at.split('/').filter(|part| !part.is_empty()) {
        there = there
            .into_iter()
            .flat_map(|value| match (part, value) {
                ("*", Value::Array(list)) => list.iter().collect(),
                ("*", Value::Object(fields)) => fields.values().collect(),
                (_, Value::Array(list)) => part.parse().ok().and_then(|n: usize| list.get(n)).into_iter().collect(),
                _ => value.get(part).into_iter().collect::<Vec<_>>(),
            })
            .collect();
    }
    there
}

impl Check {
    /// What `{"arg": …}` means in it, for each time it's read.
    #[must_use]
    pub fn told(&self, args: &BTreeMap<String, Value>) -> Vec<BTreeMap<String, Value>> {
        let Some(each) = &self.each else { return vec![args.clone()] };
        let list = args.get(each).and_then(Value::as_array).cloned().unwrap_or_default();
        let one = |one: Value| {
            let mut told = args.clone();
            if let Value::Object(fields) = one {
                told.extend(fields);
            }
            told
        };
        list.into_iter().map(one).collect()
    }

    /// Whether `answer`, what its read said, holds for a run told `args`:
    /// what was read, in words.
    ///
    /// # Errors
    /// What was read instead ([`WorkflowError::CheckFailed`], of `step`).
    pub fn holds(&self, step: &str, answer: &Value, args: &BTreeMap<String, Value>) -> Result<String, WorkflowError> {
        let there = found(answer, &self.at);
        let must = self.must.filled(args);
        let empty = |value: &&Value| value.is_null() || value.as_array().is_some_and(Vec::is_empty);
        let wrong = match &must {
            Must::BeEmpty(wanted) => there.iter().find(|value| empty(value) != *wanted).copied(),
            _ if there.is_empty() => Some(&Value::Null),
            _ => there.iter().find(|value| !must.met_by(value)).copied(),
        };
        // An answer without the field at all is as empty as an empty list.
        if let (Must::BeEmpty(false), true) = (&must, there.is_empty()) {
            return Err(self.failed(step, &Value::Null, &must));
        }
        match wrong {
            Some(got) => Err(self.failed(step, got, &must)),
            None => Ok(format!(
                "{}: {}",
                self.says,
                there.first().map_or_else(|| "nothing".into(), |value| short(value))
            )),
        }
    }

    fn failed(&self, step: &str, got: &Value, must: &Must) -> WorkflowError {
        WorkflowError::CheckFailed {
            step: step.into(),
            says: self.says.clone(),
            read: self.read.clone(),
            at: self.at.clone(),
            got: short(got),
            must: must.words(),
        }
    }
}

impl Must {
    fn filled(&self, args: &BTreeMap<String, Value>) -> Must {
        match self {
            Must::Be(value) => Must::Be(filled(value, args)),
            Must::AtLeast(value) => Must::AtLeast(filled(value, args)),
            Must::AtMost(value) => Must::AtMost(filled(value, args)),
            Must::Near { to, within } => Must::Near {
                to: filled(to, args),
                within: *within,
            },
            Must::BeEmpty(empty) => Must::BeEmpty(*empty),
        }
    }

    fn met_by(&self, value: &Value) -> bool {
        let number = |other: &Value, holds: fn(f64, f64) -> bool| value.as_f64().zip(other.as_f64()).is_some_and(|(is, to)| holds(is, to));
        match self {
            Must::Be(wanted) => value == wanted || number(wanted, |is, to| is == to),
            Must::AtLeast(least) => number(least, |is, to| is >= to),
            Must::AtMost(most) => number(most, |is, to| is <= to),
            Must::Near { to, within } => value.as_f64().zip(to.as_f64()).is_some_and(|(is, to)| (is - to).abs() <= *within),
            Must::BeEmpty(_) => unreachable!("asked of all of them at once"),
        }
    }

    /// `be at least -23`.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Must::Be(value) => format!("be {}", short(value)),
            Must::AtLeast(value) => format!("be at least {}", short(value)),
            Must::AtMost(value) => format!("be at most {}", short(value)),
            Must::Near { to, within } => format!("be within {within} of {}", short(to)),
            Must::BeEmpty(true) => "be empty".into(),
            Must::BeEmpty(false) => "not be empty".into(),
        }
    }
}

/// `value` in a few words: an argument by its name, a long answer cut.
fn short(value: &Value) -> String {
    if let Some(arg) = value.get("arg").and_then(Value::as_str) {
        return format!("its `{arg}`");
    }
    if value.is_null() {
        return "nothing".into();
    }
    let text = value.to_string();
    match text.char_indices().nth(160) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// `run` as an agent is told of it: where it is, what's next and its guide.
#[must_use]
pub fn status(run: &Run, workflow: &Workflow) -> Value {
    let next = run.next(workflow);
    json!({
        "run": run.run,
        "workflow": run.workflow,
        "args": run.args,
        "begun": run.begun,
        "done": run.done,
        "abandoned": run.abandoned.is_some(),
        "finished": run.abandoned.is_none() && next.is_none(),
        "next": next.map(|step| json!({
            "step": step.name,
            "goal": step.goal,
            "uses": step.uses,
            "done_when": step.checks.iter().map(|check| &check.says).collect::<Vec<_>>(),
            "guide": words::section(&workflow.guide, &step.name),
        })),
        "marks": { "before": run.mark(None), "last": run.done.last().map(|done| run.mark(Some(&done.step))) },
    })
}
