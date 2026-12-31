//! The ops an agent runs a workflow with, over the surface the app has:
//! each check is a read of that surface, and the way back is the song's own
//! history, so a step is what any other caller would have made of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use architect_surface::{Class, Effect, Fault, Op, Surface, Value};
use serde_json::json;

use crate::{Done, Run, Workflow, WorkflowError, filled, kept, shipped, status, words};

/// The most runs a song keeps being asked about in one answer.
const LISTED: usize = 20;

pub struct Workflows {
    base: Arc<dyn Surface>,
    ops: Vec<Op>,
    /// Seconds since 1970.
    now: fn() -> u64,
}

fn refused(why: &WorkflowError) -> Fault {
    let class = match why {
        WorkflowError::NoSuchWorkflow { .. } | WorkflowError::NoSuchRun { .. } | WorkflowError::NoSuchStep { .. } => Class::NotFound,
        WorkflowError::NoSuchArg { .. } | WorkflowError::NotTold { .. } => Class::BadCall,
        WorkflowError::Over { .. } | WorkflowError::OutOfOrder { .. } | WorkflowError::CheckFailed { .. } => Class::Conflict,
        WorkflowError::Waits { .. } | WorkflowError::NoFolder => Class::Unavailable,
        WorkflowError::NotKept { .. } => Class::Failed,
    };
    let see = match why {
        WorkflowError::NoSuchWorkflow { .. } | WorkflowError::Waits { .. } => "workflow.list",
        WorkflowError::NoSuchArg { .. } | WorkflowError::NotTold { .. } => "workflow.get",
        WorkflowError::CheckFailed { read, .. } => read,
        WorkflowError::NoFolder => "project_file.save_session",
        _ => "workflow.status",
    };
    let fault = Fault::refused(why).with_see([see]);
    Fault { class, ..fault }
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn ops() -> Vec<Op> {
    let run = json!({ "type": "integer", "minimum": 1, "description": "The run, as workflow.begin answered it." });
    let name = json!({ "type": "string", "description": "A workflow's name (workflow.list)." });
    vec![
        Op::new(
            "workflow.list",
            Effect::Reads,
            "The workflows there are, jobs an agent is guided through step by step: each with what it's for, what it's told (`args`), its steps, and what it waits on when it can't be begun yet; and the runs begun in this song.",
            object(json!({}), &[]),
        ),
        Op::new(
            "workflow.get",
            Effect::Reads,
            "One workflow whole: each step's goal, the ops it uses, the checks that say it's done, and its guide.",
            object(json!({ "name": name }), &["name"]),
        ),
        Op::new(
            "workflow.begin",
            Effect::Changes,
            "Begin a workflow in the song: a run, kept in the song's folder, with a mark in its history from before. Answers the run and its first step with its guide.",
            object(
                json!({ "name": name, "args": { "type": "object", "description": "What it's told, by name (workflow.get says what)." } }),
                &["name"],
            ),
        ),
        Op::new(
            "workflow.step_done",
            Effect::Changes,
            "Say the step that's next is done. Its checks are read now: one that doesn't hold refuses it, with what was read and what must be there. Otherwise a mark is put in the song's history after it, and the next step answered with its guide. `leave_out`: why the step has nothing to do here (no such microphone); it's then kept as left out, unchecked.",
            object(
                json!({ "run": run, "step": { "type": "string" }, "leave_out": { "type": "string" } }),
                &["run", "step"],
            ),
        ),
        Op::new(
            "workflow.status",
            Effect::Reads,
            "Where a run is (none: the last one begun in this song): the steps done, with what was read, the next with its guide, and the marks to go back to with project_history.restore_history.",
            object(json!({ "run": run }), &[]),
        ),
        Op::new(
            "workflow.abandon",
            Effect::Changes,
            "Give a run up. `restore`: the song goes back to how it was before the run, as one step undo takes back; without it, what was done stays.",
            object(json!({ "run": run, "restore": { "type": "boolean" } }), &["run"]),
        ),
    ]
}

fn the(name: &str) -> Result<&'static Workflow, Fault> {
    let found = shipped().iter().find(|workflow| workflow.name == name);
    found.ok_or_else(|| refused(&WorkflowError::NoSuchWorkflow { name: name.into() }))
}

impl Workflows {
    /// Over `base`, the time told by `now` (seconds since 1970).
    #[must_use]
    pub fn new(base: Arc<dyn Surface>, now: fn() -> u64) -> Workflows {
        Workflows { base, ops: ops(), now }
    }

    /// The folder of the song calls go to.
    fn song(&self) -> Result<PathBuf, Fault> {
        let answer = self.base.call("project_file_read.get_song_file", json!({}))?;
        let file = answer
            .pointer("/song_file/file")
            .or_else(|| answer.get("file"))
            .and_then(Value::as_str);
        let folder = file.map(Path::new).and_then(Path::parent).filter(|folder| folder.is_dir());
        folder.map(Path::to_owned).ok_or_else(|| refused(&WorkflowError::NoFolder))
    }

    fn run_of(&self, args: &Value) -> Result<(PathBuf, Run, &'static Workflow), Fault> {
        let song = self.song()?;
        let run = match args["run"].as_u64() {
            Some(run) => kept::read(&song, run).ok_or(WorkflowError::NoSuchRun { run }),
            None => kept::runs(&song).pop().ok_or(WorkflowError::NoSuchRun { run: 1 }),
        };
        let run = run.map_err(|why| refused(&why))?;
        let workflow = the(&run.workflow)?;
        Ok((song, run, workflow))
    }

    fn mark(&self, name: String) -> Result<(), Fault> {
        self.base.call("project_history.mark_history", json!({ "name": name })).map(drop)
    }

    fn list(&self) -> Value {
        let workflows: Vec<Value> = shipped()
            .iter()
            .map(|workflow| {
                json!({
                    "name": workflow.name,
                    "says": workflow.says,
                    "args": workflow.args,
                    "steps": workflow.steps.iter().map(|step| &step.name).collect::<Vec<_>>(),
                    "waits_on": workflow.waits_on,
                })
            })
            .collect();
        // Without a song open there are none.
        let mut runs = self.song().map(|song| kept::runs(&song)).unwrap_or_default();
        runs.reverse();
        let runs: Vec<Value> = runs
            .iter()
            .take(LISTED)
            .map(|run| {
                let next = the(&run.workflow).ok().and_then(|workflow| run.next(workflow));
                json!({ "run": run.run, "workflow": run.workflow, "begun": run.begun, "next": next.map(|step| &step.name), "abandoned": run.abandoned.is_some() })
            })
            .collect();
        json!({ "workflows": workflows, "runs": runs })
    }

    fn get(name: &str) -> Result<Value, Fault> {
        let workflow = the(name)?;
        let mut answer = serde_json::to_value(workflow).map_err(|why| Fault::new(Class::Failed, why.to_string()))?;
        answer["opening"] = json!(words::opening(&workflow.guide));
        for step in answer["steps"].as_array_mut().into_iter().flatten() {
            let guide = words::section(&workflow.guide, step["name"].as_str().unwrap_or_default());
            step["guide"] = json!(guide);
        }
        Ok(answer)
    }

    fn begin(&self, args: &Value) -> Result<Value, Fault> {
        let workflow = the(args["name"].as_str().unwrap_or_default())?;
        if !workflow.waits_on.is_empty() {
            return Err(refused(&WorkflowError::Waits {
                name: workflow.name.clone(),
                on: workflow.waits_on.clone(),
            }));
        }
        let told = match &args["args"] {
            Value::Null => Default::default(),
            told => serde_json::from_value(told.clone()).map_err(|why| Fault::bad_arguments("workflow.begin", why))?,
        };
        let told = workflow.told(told).map_err(|why| refused(&why))?;
        let song = self.song()?;
        let run = Run {
            run: kept::runs(&song).last().map_or(1, |run| run.run + 1),
            workflow: workflow.name.clone(),
            args: told,
            begun: (self.now)(),
            done: Vec::new(),
            abandoned: None,
        };
        self.mark(run.mark(None))?;
        kept::write(&song, &run).map_err(|why| refused(&why))?;
        Ok(status(&run, workflow))
    }

    fn step_done(&self, args: &Value) -> Result<Value, Fault> {
        let (song, mut run, workflow) = self.run_of(args)?;
        let step = run
            .due(workflow, args["step"].as_str().unwrap_or_default())
            .map_err(|why| refused(&why))?;
        let left_out = args["leave_out"]
            .as_str()
            .map(str::trim)
            .filter(|why| !why.is_empty())
            .map(str::to_owned);
        let mut read = Vec::new();
        for check in step.checks.iter().filter(|_| left_out.is_none()) {
            for told in check.told(&run.args) {
                let mut with = filled(&check.with, &told);
                if with.is_null() {
                    with = json!({});
                }
                let answer = self.base.call(&check.read, with)?;
                read.push(check.holds(&step.name, &answer, &told).map_err(|why| refused(&why))?);
            }
        }
        self.mark(run.mark(Some(&step.name)))?;
        run.done.push(Done {
            step: step.name.clone(),
            at: (self.now)(),
            read,
            left_out,
        });
        kept::write(&song, &run).map_err(|why| refused(&why))?;
        Ok(status(&run, workflow))
    }

    fn abandon(&self, args: &Value) -> Result<Value, Fault> {
        let (song, mut run, workflow) = self.run_of(args)?;
        if run.next(workflow).is_none() {
            return Err(refused(&WorkflowError::Over { run: run.run }));
        }
        if args["restore"].as_bool() == Some(true) {
            let to = json!({ "mark": { "name": run.mark(None) } });
            self.base.call("project_history.restore_history", json!({ "to": to }))?;
        }
        run.abandoned = Some((self.now)());
        kept::write(&song, &run).map_err(|why| refused(&why))?;
        Ok(status(&run, workflow))
    }
}

impl Surface for Workflows {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        match self.op(op)?.name.as_str() {
            "workflow.list" => Ok(self.list()),
            "workflow.get" => Self::get(args["name"].as_str().unwrap_or_default()),
            "workflow.begin" => self.begin(&args),
            "workflow.step_done" => self.step_done(&args),
            "workflow.status" => self.run_of(&args).map(|(_, run, workflow)| status(&run, workflow)),
            "workflow.abandon" => self.abandon(&args),
            other => unreachable!("{other} is in the list"),
        }
    }
}
