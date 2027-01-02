//! Studio's action table as an architect [`Surface`]: what MCP and Luau are
//! made from (studio#1147). One adapter over [`actions::CATALOG`], generic
//! over every entry, with nothing written per action:
//!
//! - each entry is an [`Op`] named as the table names it
//!   (`mixer.set_volume`), its effect the entry's, its input the variant of
//!   its contract's schema whose `action` is its name, with `action` taken
//!   out (what the engine's `/mcp` used to work out, kept);
//! - a call is an [`actions::Request`] by the surface's author, run by a
//!   [`Runner`]: the engine, or a window (which runs its own actions too);
//! - a refusal is a [`Fault`] whose `detail` is the [`actions::Refusal`]
//!   as the engine writes it (`{"contract": "mixer", "error": …}`), with
//!   a class and what to read ([`fault_of`]), the same over HTTP
//!   ([`written`]);
//! - a group is a history step (`project_history.begin_history_step`): one
//!   script run or one batch is one undo step, and a group discarded is
//!   undone whole, or left whole when somebody else edited meanwhile;
//! - `watch.changes` is a subscription to the document's changes.
//!
//! A window's own actions ([`WINDOWS_OWN`]) are listed always, and are
//! unavailable when the runner has no window, with the reason.

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

pub mod api;

use actions::{ActionError, Alias, BatchError, CATALOG, Entry, Refusal, Request};
use architect_surface::{Class, Effect, Fault, Next, Op, Retry, Subscription, Surface, Value};
use serde_json::json;
use session::Author;

/// What runs a request: the engine (`Engine::run`) or a window's run,
/// which also runs the window's own actions.
pub trait Runner: Send + Sync {
    fn run(&self, request: Request) -> Result<Option<serde_json::Value>, Refusal>;

    /// Whether a window is attached: its own actions run.
    fn has_window(&self) -> bool {
        false
    }

    /// Whether nobody but this caller edits the document, so a group in a
    /// step it opened may join that step: one that's refused part way is
    /// taken back by bringing the document to where it was, which would
    /// take anybody else's edits with it. `false`: a group in an open step
    /// is refused, as a conflict.
    fn edits_alone(&self) -> bool {
        false
    }
}

impl<R: Runner + ?Sized> Runner for std::sync::Arc<R> {
    fn run(&self, request: Request) -> Result<Option<serde_json::Value>, Refusal> {
        (**self).run(request)
    }
    fn has_window(&self) -> bool {
        (**self).has_window()
    }
    fn edits_alone(&self) -> bool {
        (**self).edits_alone()
    }
}

/// A window's own actions: a contract, or one action by its full name. Run
/// only where a window is; the engine refuses them as `windows_own` (the
/// sweep checks this list against it).
pub const WINDOWS_OWN: &[&str] = &[
    "workspace",
    "dock",
    "windows",
    "arrangement",
    // What a window's MIDI editor shows: its grid, snap, lane and camera.
    "midi_editor",
    // The audio editor shown: its keys, and what it shows.
    "audio_editor",
    "audio_editor_view",
    // The chart shown's keys (its selection, its input modes).
    "chart_view",
    // The 3D stage shown's camera (its presets, saved views, following cuts).
    "stage_camera",
    // Where the mixer's strips are scrolled.
    "mixer_view",
    "read.resolve_span",
    "timeline.set_zoom",
    "timeline.zoom_around",
    "timeline.scroll_to",
    "timeline.scroll_tracks",
    "timeline.set_rows",
    "timeline.fold_track",
    "timeline.apply_track_view",
    "timeline.set_track_height",
    "timeline.show_lanes",
    "timeline.show_takes_from",
    "timeline.show_mark_lane",
    "timeline.split_kinds",
    "timeline.show_all_automation",
    "timeline.show_master",
    "timeline.set_clock",
    "timeline.show_overview",
    "timeline.show_mark_lane",
    "timeline.show_last_touched",
    "timeline.edit_automation_item",
    "timeline.copy_envelope_points",
    "timeline.paste_envelope_points",
    "timeline.cycle_ripple",
    "timeline.set_snap",
    "timeline.set_grid",
    "timeline.set_snap_relative",
    "timeline.set_follow",
    "timeline.set_follow_mode",
    "timeline.set_snap_targets",
    "timeline.set_rulers",
    "timeline.set_group_follow",
    "timeline.set_track_filter",
    "timeline.confirm_track_removal",
    "timeline.set_concert_pitch",
    // The keymap's commands: what a key does in the window it's pressed in.
    "command",
    // The keymap as it stands is the window's (its files, with your changes over them).
    "key_bindings.list",
    "key_bindings.for_action",
    "key_bindings.conflicts",
    "key_bindings.list_mouse",
    // What's selected there is what a macro is done to.
    "macros.run_macro",
    "macros.record_macro",
    // A person's, who has its steps before them.
    "macros.review_macro",
];

/// Whether `entry` is a window's own.
pub fn is_windows_own(entry: &Entry) -> bool {
    let full = entry.name.to_string();
    WINDOWS_OWN.iter().any(|own| *own == full || *own == entry.name.contract)
}

/// Whether an action may change the project: not one that only reads, plays,
/// changes what a window shows, or marks where a step begins and ends.
fn may_edit(name: &str, effect: Effect) -> bool {
    let is_of = |contract: &str| {
        name.strip_prefix(contract)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    effect != Effect::Reads
        && !is_of("transport")
        && !is_of("project_history.begin_history_step")
        && !is_of("project_history.end_history_step")
        && !WINDOWS_OWN.iter().any(|own| is_of(own))
}

/// Why a window's own action can't run here.
pub const NO_WINDOW: &str =
    "a window's own: no window is attached. Run Studio with a window and connect to it (`studio mcp` attaches to the running Studio)";

/// The subscription to the document's changes: each applied step.
pub const CHANGES: &str = "watch.changes";

/// The table as a surface. See the crate's docs.
pub struct ActionSurface<R> {
    runner: std::sync::Arc<R>,
    by: Author,
    ops: Vec<Op>,
    /// The renamed actions, and each as an op under its old name: called by
    /// it, never listed.
    aliases: &'static [Alias],
    renamed: Vec<Op>,
    /// The open group.
    group: Mutex<Option<Group>>,
    /// What was done while it's open, reads and the transport aside, each once: what a
    /// group that can't be taken back says it left.
    ran: Mutex<Option<Vec<String>>>,
    /// The history step a caller opened itself through this surface
    /// (`project_history.begin_history_step`), by name: a group in it joins
    /// it.
    step: Mutex<Option<String>>,
}

/// A group open on the document.
struct Group {
    label: String,
    /// The project as it was when it opened.
    before: Value,
    /// Whether it's in a step the caller had open, not one of its own.
    joined: bool,
    /// The revision it opened at, where nobody else edits: to go back to if
    /// it is discarded and one undo isn't all of it and no more.
    revision: Option<Value>,
}

/// How long a group's history step stays open with nothing joining it: a
/// script or a batch that's still going makes edits far more often.
const GROUP_TIMEOUT_S: f64 = 300.0;

impl<R: Runner + 'static> ActionSurface<R> {
    /// Every action of the table, run by `runner` as `by`.
    pub fn new(runner: R, by: Author) -> ActionSurface<R> {
        ActionSurface::with_aliases(runner, by, actions::ALIASES)
    }

    /// [`new`](Self::new), answering to the old names in `aliases`.
    pub fn with_aliases(runner: R, by: Author, aliases: &'static [Alias]) -> ActionSurface<R> {
        let window = runner.has_window();
        let ops = ops(window);
        let old_name = |alias: &Alias| {
            let now = ops.iter().find(|op| op.name == alias.new)?;
            Some(Op {
                name: alias.old.to_owned(),
                ..now.clone()
            })
        };
        let renamed = aliases.iter().filter_map(old_name).collect();
        ActionSurface {
            runner: std::sync::Arc::new(runner),
            by,
            aliases,
            renamed,
            ops,
            group: Mutex::new(None),
            ran: Mutex::new(None),
            step: Mutex::new(None),
        }
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }
}

/// Every op of the table, a window's own unavailable unless `window`.
pub fn ops(window: bool) -> Vec<Op> {
    let mut schemas: Vec<(&str, serde_json::Value)> = Vec::new();
    CATALOG
        .iter()
        .map(|entry| {
            let contract = entry.name.contract;
            let schema = match schemas.iter().find(|(name, _)| *name == contract) {
                Some((_, schema)) => schema.clone(),
                None => {
                    let schema = serde_json::to_value((entry.schema)()).unwrap_or_default();
                    schemas.push((contract, schema.clone()));
                    schema
                }
            };
            let (input, description) = input_of(&schema, entry.name.action);
            let effect = match entry.effect {
                actions::Effect::Reads => Effect::Reads,
                actions::Effect::Changes => Effect::Changes,
                actions::Effect::Destroys => Effect::Destroys,
            };
            let description = if description.is_empty() {
                entry.name.to_string()
            } else {
                description
            };
            let mut op = Op::new(entry.name.to_string(), effect, description, input);
            // What a tool list shows: its first line may end mid-sentence.
            op.summary = api::sentence(&op.description);
            if !window && is_windows_own(entry) {
                op.unavailable = Some(NO_WINDOW.to_owned());
            }
            op
        })
        .collect()
}

/// The input schema of `action` in its contract's `schema` (the variant
/// whose `action` is it, `action` taken out, the shared definitions beside
/// it), and its description.
pub fn input_of(schema: &serde_json::Value, action: &str) -> (serde_json::Value, String) {
    let mut variants = Vec::new();
    collect_variants(schema, &mut variants);
    let Some(mut input) = variants
        .into_iter()
        .find(|variant| variant["properties"]["action"]["const"] == action)
    else {
        // A contract whose actions aren't tagged objects: take anything.
        return (json!({ "type": "object" }), String::new());
    };
    // Fields beside the choice (a contract whose actions are flattened into
    // a struct with fields of its own: comping's `owner`): the root's.
    if schema["properties"]["action"].is_null() {
        if let (Some(root), Some(own)) = (
            schema.get("properties").and_then(serde_json::Value::as_object),
            input.get_mut("properties").and_then(serde_json::Value::as_object_mut),
        ) {
            for (name, field) in root {
                own.entry(name.clone()).or_insert_with(|| field.clone());
            }
        }
        if let Some(root) = schema.get("required").and_then(serde_json::Value::as_array).cloned() {
            let required = input["required"].as_array_mut();
            match required {
                Some(required) => required.extend(root.into_iter().filter(|name| name != "action")),
                None => input["required"] = serde_json::Value::Array(root),
            }
        }
    }
    if let Some(properties) = input["properties"].as_object_mut() {
        properties.remove("action");
    }
    if let Some(required) = input["required"].as_array_mut() {
        required.retain(|field| field != "action");
    }
    let description = input
        .as_object_mut()
        .and_then(|fields| fields.remove("description"))
        .and_then(|text| text.as_str().map(str::to_owned))
        .unwrap_or_default();
    if let Some(defs) = schema.get("$defs").and_then(serde_json::Value::as_object) {
        // Only the definitions it points into, directly or through each other.
        let mut kept = serde_json::Map::new();
        let mut waiting = references(&input);
        while let Some(name) = waiting.pop() {
            if kept.contains_key(&name) {
                continue;
            }
            if let Some(def) = defs.get(&name) {
                waiting.extend(references(def));
                kept.insert(name, def.clone());
            }
        }
        if !kept.is_empty() {
            input["$defs"] = serde_json::Value::Object(kept);
        }
    }
    input["type"] = json!("object");
    (input, description)
}

/// The definitions `schema` points into (`"$ref": "#/$defs/<name>"`).
fn references(schema: &serde_json::Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![schema];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::Object(fields) => {
                if let Some(name) = fields
                    .get("$ref")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|r| r.strip_prefix("#/$defs/"))
                {
                    found.push(name.to_owned());
                }
                stack.extend(fields.values());
            }
            serde_json::Value::Array(values) => stack.extend(values),
            _ => {}
        }
    }
    found
}

/// Every object in `schema` with a constant `action` property.
fn collect_variants(schema: &serde_json::Value, into: &mut Vec<serde_json::Value>) {
    match schema {
        serde_json::Value::Object(fields)
            if fields
                .get("properties")
                .and_then(|p| p.get("action"))
                .and_then(|a| a.get("const"))
                .is_some() =>
        {
            into.push(schema.clone());
        }
        serde_json::Value::Object(fields) => fields.values().for_each(|value| collect_variants(value, into)),
        serde_json::Value::Array(values) => values.iter().for_each(|value| collect_variants(value, into)),
        _ => {}
    }
}

/// The first of `args` that `input` doesn't name, when its fields are all
/// named (no `oneOf`/`anyOf`/`allOf`/`$ref` at its root): a contract's serde
/// lets an unknown field through, so a mistyped name would be ignored.
fn unknown_field(input: &serde_json::Value, args: &serde_json::Map<String, Value>) -> Option<String> {
    let known = input.get("properties")?.as_object()?;
    if ["oneOf", "anyOf", "allOf", "$ref"].iter().any(|key| input.get(*key).is_some())
        || input.get("additionalProperties").is_some_and(|more| more != &json!(false))
    {
        return None;
    }
    args.keys().find(|key| !known.contains_key(*key)).cloned()
}

/// An answer to a call by an old name: the action's, saying what to call it
/// now (`{"deprecated": {"use": "mixer.set_volume", "removed_in": 2}}`
/// beside its fields, or beside `result` when it isn't an object).
fn noticed(answer: Value, alias: Option<&Alias>) -> Value {
    let Some(alias) = alias else { return answer };
    let mut noticed = match answer {
        Value::Object(fields) => Value::Object(fields),
        Value::Null => json!({}),
        other => json!({ "result": other }),
    };
    noticed["deprecated"] = json!({ "use": alias.new, "removed_in": alias.removed_in });
    noticed
}

/// A refusal as a fault: its class, whether trying again can work and what
/// to read from the one table of refusals ([`Refusal::reason`]), its words,
/// and the refusal itself (`{"contract": …, "error": …}`) as detail.
pub fn fault_of(refusal: &Refusal) -> Fault {
    let message = match refusal {
        Refusal::Action(ActionError::WindowsOwn { name }) => format!("{name} is {NO_WINDOW}"),
        _ => refusal.to_string(),
    };
    let mut fault = fault(refusal.reason(), message, serde_json::to_value(refusal));
    // Arguments an action won't take: what it does take.
    if let Refusal::Action(ActionError::BadArguments { name, .. }) = refusal
        && actions::is_action(name)
    {
        fault.see = vec![name.clone()];
    }
    fault
}

/// A refused batch as a fault: a refused step's is the step's own, which
/// step it was in its words and in the detail (`{"error": "refused",
/// "step": 2, "why": {…}}`).
pub fn fault_of_batch(refusal: &BatchError) -> Fault {
    fault(refusal.reason(), refusal.to_string(), serde_json::to_value(refusal))
}

/// A fault as HTTP answers it: what MCP answers as its structured content,
/// and beside it the refusal's own fields (`contract`, `error`, …), as
/// `/action` and `/batch` answered alone before.
pub fn written(fault: &Fault) -> serde_json::Value {
    let mut written = fault.detail.as_object().cloned().unwrap_or_default();
    if let Ok(serde_json::Value::Object(fields)) = serde_json::to_value(fault) {
        written.extend(fields);
    }
    serde_json::Value::Object(written)
}

fn fault(reason: actions::Reason, message: String, detail: Result<serde_json::Value, serde_json::Error>) -> Fault {
    use actions::{Class as C, Retry as R};
    let class = match reason.class {
        C::BadCall => Class::BadCall,
        C::NotFound => Class::NotFound,
        C::Refused => Class::Refused,
        C::Conflict => Class::Conflict,
        C::NotAllowed => Class::NotAllowed,
        C::Busy => Class::Busy,
        C::NotServed => Class::NotServed,
        C::Unavailable => Class::Unavailable,
        C::Limit => Class::Limit,
        C::Failed => Class::Failed,
    };
    let retry = match reason.retry {
        R::Never => Retry::Never,
        R::AfterReading => Retry::AfterReading,
        R::Later { after_ms } => Retry::Later { after_ms },
    };
    Fault::new(class, message)
        .with_detail(detail.unwrap_or_default())
        .with_retry(retry)
        .with_see(reason.see.iter().copied())
}

/// Why the discarded group `label` is still there, and what of it is.
fn left_in_place(label: &str, ran: &[String], others_edits: bool) -> Fault {
    let (error, why) = if others_edits {
        (
            "edited_meanwhile",
            "somebody else edited the project meanwhile, and undoing it would undo that too",
        )
    } else {
        (
            "closed_early",
            "it took so long that its history step closed before its end, and one undo isn't all of it",
        )
    };
    let message = format!(
        "{label} stopped part way and couldn't be taken back: {why}. Still in place: {}",
        ran.join(", ")
    );
    Fault::new(Class::Conflict, message)
        .with_detail(json!({ "error": error, "left_in_place": ran }))
        .with_retry(Retry::AfterReading)
        .with_see(["read.get_project"])
}

impl<R: Runner + 'static> Surface for ActionSurface<R> {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// As the table resolves a name: the keymap's commands answer only to
    /// their whole name (`command.play`), so a bare `play` is the transport's.
    fn op(&self, name: &str) -> Result<&Op, Fault> {
        let name = if macros::called(name).is_some() { "macros.run_macro" } else { name };
        let actions_only: Vec<&Op> = self
            .ops
            .iter()
            .filter(|op| op.short() == name && !op.name.starts_with("command.") && op.name != "listen.compare")
            .collect();
        match actions_only.as_slice() {
            [op] if !name.contains('.') => Ok(op),
            _ => {
                architect_surface::resolve(&self.ops, name).or_else(|unknown| self.renamed.iter().find(|op| op.name == name).ok_or(unknown))
            }
        }
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        // A macro by its own name, its parameters as arguments.
        if let Some(name) = macros::called(op) {
            let with = if args.is_null() { json!({}) } else { args };
            return self.call("macros.run_macro", json!({ "name": name, "with": with }));
        }
        let found = self.op(op)?;
        let name = found.name.clone();
        let mut call = match args {
            Value::Null => serde_json::Map::new(),
            Value::Object(fields) => fields,
            _ => return Err(Fault::bad_arguments(&name, "arguments are an object")),
        };
        if let Some(unknown) = unknown_field(&found.input, &call) {
            return Err(Fault::bad_arguments(&name, format!("there's no argument `{unknown}`")));
        }
        let alias = actions::alias_in(self.aliases, &name);
        let now_called = alias.map_or(name.as_str(), |alias| alias.new);
        let edits = may_edit(now_called, found.effect);
        call.insert("action".into(), json!(now_called));
        let value: action_call::Value = serde_json::from_value(Value::Object(call)).map_err(|why| Fault::bad_arguments(&name, why))?;
        // The action alone, its author beside it: an action may have a field
        // called `by` of its own (`item.slip_item`), which a request read
        // whole would take for its author.
        let action = actions::Action::from_value(value).map_err(|why| fault_of(&Refusal::Action(why)))?;
        let step = match &action {
            actions::Action::ProjectHistory(step) => Some(step.clone()),
            _ => None,
        };
        let request = Request { by: self.by, action };
        match self.runner.run(request) {
            Ok(answer) => {
                let mut open = self.step.lock().unwrap_or_else(PoisonError::into_inner);
                match step {
                    Some(history::HistoryAction::BeginHistoryStep { name, .. }) => *open = Some(name),
                    Some(history::HistoryAction::EndHistoryStep { .. }) => *open = None,
                    _ => {}
                }
                if edits
                    && let Some(ran) = &mut *self.ran.lock().unwrap_or_else(PoisonError::into_inner)
                    && !ran.contains(&name)
                {
                    ran.push(name);
                }
                Ok(noticed(answer.unwrap_or(Value::Null), alias))
            }
            Err(refusal) => Err(fault_of(&refusal)),
        }
    }

    /// A step of its own, or, in one the caller has open
    /// (`project_history.begin_history_step`), part of that one: many
    /// batches, with reads and listening between, are one undo.
    fn begin_group(&self, label: &str) -> Result<(), Fault> {
        let mut group = self.group.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Group { label: open, .. }) = &*group {
            return Err(Fault::new(Class::Conflict, format!("the step {open} is open: end it first")));
        }
        // The project as the runner holds it (a window's own copy, or the
        // engine's): what a discarded group is compared with.
        let before = self.call("read.get_project", json!({}))?;
        let step = self.step.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let alone = self.runner.edits_alone();
        let revision = if alone {
            Some(self.call("project_history_read.list_changes", json!({ "limit": 1 }))?["changes"]["revision"].clone())
        } else {
            None
        };
        let joined = if let Some(name) = step.filter(|_| alone) {
            // Beginning the one open again changes nothing; one closed since
            // (left too long, another song) is begun anew.
            self.call("project_history.begin_history_step", json!({ "name": name }))?;
            true
        } else {
            self.call(
                "project_history.begin_history_step",
                json!({ "name": label, "timeout_s": GROUP_TIMEOUT_S }),
            )?;
            // The group's, not one the caller opened.
            *self.step.lock().unwrap_or_else(PoisonError::into_inner) = None;
            false
        };
        *self.ran.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
        *group = Some(Group {
            label: label.to_owned(),
            before,
            joined,
            revision,
        });
        Ok(())
    }

    /// Discarded, its edits are taken back only when nothing of anybody
    /// else's goes with them: otherwise they stay, and the fault names them.
    fn end_group(&self, label: &str, keep: bool) -> Result<(), Fault> {
        let mut group = self.group.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Group {
            label: open,
            before,
            joined,
            revision,
        }) = group.take()
        else {
            return Err(Fault::new(Class::Conflict, format!("no step {label} is open")));
        };
        let ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default();
        // Read before the step ends: a big project takes a while, and what
        // somebody does between its end and the undo, the undo takes back.
        let after = (!keep && !ran.is_empty()).then(|| self.call("read.get_project", json!({})));
        let mut others_edits = false;
        let mut closed_early = false;
        if !joined {
            let discard_if_exclusive = matches!(&after, Some(Ok(state)) if state != &before);
            let end = history::HistoryAction::EndHistoryStep {
                name: open.clone(),
                unfinished: false,
                discard_if_exclusive,
            };
            let request = Request {
                by: self.by,
                action: actions::Action::ProjectHistory(end),
            };
            match self.runner.run(request).map_err(|why| fault_of(&why)) {
                // A window says when its person edited in the step too, or
                // nobody did (the project changed from elsewhere).
                Ok(Some(answer)) if answer["discarded"] == true => return Ok(()),
                Ok(Some(answer)) => others_edits = answer["undo_is_this_step"].as_bool() == Some(false),
                Ok(None) => {}
                // Left too long, it closed by itself: what came after it is
                // in steps of its own.
                Err(fault) if fault.detail["error"] == "no_open_step" => closed_early = true,
                Err(fault) => return Err(fault),
            }
        }
        // Taken back only if the group changed the project: undoing a
        // group that did nothing would undo the step before it.
        let Some(after) = after else { return Ok(()) };
        if after? == before {
            return Ok(());
        }
        match revision {
            // A caller's step stays open, as it was before this group.
            Some(revision) if joined || closed_early => {
                self.call(
                    "project_history.restore_history",
                    json!({ "to": { "step": { "revision": revision } } }),
                )?;
            }
            _ if others_edits || closed_early => {
                // Nothing of the group's: what changed is somebody else's.
                if !ran.is_empty() {
                    return Err(left_in_place(&open, &ran, others_edits));
                }
            }
            _ => {
                self.call("history.undo", json!({}))?;
            }
        }
        Ok(())
    }

    /// `watch.changes`: each step applied to the document from now on, as
    /// `watch.changes_since` writes it, read by asking every few
    /// milliseconds on the subscriber's thread (no thread of its own).
    fn subscribe(&self, op: &str, _args: Value) -> Result<Subscription, Fault> {
        if op != CHANGES && op != "changes" {
            return Err(Fault::new(Class::NotServed, format!("{op} isn't a subscription; there is one: {CHANGES}")).with_see([CHANGES]));
        }
        let (runner, by) = (self.runner.clone(), self.by);
        let since = move |since: Option<u64>| -> Result<Value, Fault> {
            let request = Request {
                by,
                action: actions::Action::Watch(changes::WatchQuery::ChangesSince { since }),
            };
            runner
                .run(request)
                .map(|answer| answer.unwrap_or(Value::Null))
                .map_err(|refusal| fault_of(&refusal))
        };
        let mut next = since(None)?["next"].as_u64().unwrap_or(0);
        let mut waiting: std::collections::VecDeque<Value> = std::collections::VecDeque::new();
        Ok(Subscription::new(move |within| {
            let until = Instant::now() + within;
            loop {
                if let Some(step) = waiting.pop_front() {
                    return Next::Event(step);
                }
                match since(Some(next)) {
                    Ok(happened) => {
                        next = happened["next"].as_u64().unwrap_or(next);
                        waiting.extend(happened["actions"].as_array().cloned().unwrap_or_default());
                    }
                    Err(_) => return Next::Ended,
                }
                if waiting.is_empty() {
                    let now = Instant::now();
                    if now >= until {
                        return Next::Quiet;
                    }
                    std::thread::sleep((until - now).min(Duration::from_millis(5)));
                }
            }
        }))
    }
}

#[cfg(test)]
mod tests;
