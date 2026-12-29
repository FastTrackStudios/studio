//! The project's history, as values: every step the document was edited
//! by, who made it and with which action, the named steps that gather
//! several calls into one (an agent's `Agent: tighten snare`), the marks set
//! on it (`Before DRUMS_REQUANTIZE 2026-10-31 14:05`), the revision a caller
//! read, and going back to a step or a mark as one new step.
//!
//! - [`History`]: the steps oldest first, the marks, the named step open
//!   now, and the revision the document is at.
//! - [`HistoryAction`] and [`History::apply`]: what anyone can do to the
//!   history itself, and when it is refused. Undo and redo are `project`'s
//!   (`HistoryAction::{Undo, Redo}` there): this crate names its actions
//!   apart (`begin_history_step`, `restore_history`…).
//! - [`History::record`]: the rule a store follows for every step it keeps
//!   (its revision, the named step it joins).
//! - [`RunGuard`] and [`History::admit`]: a call made at a revision runs
//!   only if the document is still there (old `AGENT_RUN`'s `if_revision`).
//! - [`HistoryQuery`] and [`History::answer`]: the pages a reader asks for
//!   (old `SESSION_HISTORY`, `SESSION_CHANGES`).
//!
//! **The store is not here.** `session-history` keeps the document's Loro
//! updates in Turso and leaves branches, checkpoints and labels out on
//! purpose; whoever builds them stores a [`History`] beside the updates and
//! follows these rules. Branches of the file (checkpoints, alternatives)
//! are `project-file`'s, not this crate's: a mark names a point of this
//! history, a checkpoint is a version of the file.
//!
//! From old Studio (`6985ad98f`): the journal
//! (`engine-core/src/journal.rs`: `Change`, `KEPT`, `since`, `check`,
//! `page`), the agent's step (`engine-collab/src/agent.rs`: `STEP_TIMEOUT_S`
//! and its clamp, line 142 and 157), the marks (`engine-core/src/safety_net.rs`:
//! `name_for`, `is_automatic`) and `SESSION_HISTORY`'s moments
//! (`engine-core/src/history.rs`). Who made a step is the `session`
//! contract's `Author` as two numbers ([`By`]): an agent is a person of its
//! own there (`session::PersonKind::Agent`), so this crate needn't know.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How far the document has been edited: the number of the last step. 0 is
/// a document nobody has edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Revision(pub u64);

/// When something happened: seconds since 1970 (UTC). A reader shows it in
/// its own local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct When(pub i64);

/// Who made a step: `session::Author`'s person and device numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
pub struct By {
    pub person: u64,
    #[serde(default)]
    pub device: u64,
}

/// What a step changed, as a reader groups them (old journal's `kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Track,
    Fx,
    Send,
    Items,
    Marker,
    Mix,
    /// An undo, a redo or a restore.
    Undo,
    /// Anything else: the song as a whole.
    #[default]
    Song,
}

/// One step of the history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    /// The revision it moved the document to.
    pub revision: Revision,
    pub by: By,
    /// The stable name of the action that made it (`mixer.set_volume`), or
    /// none for a step a screen finished outside any action.
    #[serde(default)]
    pub action: Option<String>,
    /// What a person reads: the action's name, or the step's.
    pub label: String,
    #[serde(default)]
    pub kind: ChangeKind,
    /// The track it changed, by id, when it changed one.
    #[serde(default)]
    pub track: Option<u64>,
    /// The effect it changed, by name, when it changed one.
    #[serde(default)]
    pub block: Option<String>,
    /// The fields or parameters it set (`volume_db`, `band.3.gain`).
    #[serde(default)]
    pub fields: Vec<String>,
    pub when: When,
    /// The named step it is part of, undone and redone with it.
    #[serde(default)]
    pub named: Option<String>,
    /// Whether it can still be gone back to: false for a version from
    /// before the song joined a live set, and for a step a prune let go of
    /// (a checkpoint, `project-file`'s, is what survives a prune).
    #[serde(default = "yes")]
    pub restorable: bool,
    /// The step or mark it brought the document back to, for a restore.
    #[serde(default)]
    pub restored: Option<RestoreTo>,
}

fn yes() -> bool {
    true
}

/// What a store hands [`History::record`] for a step it has kept.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NewStep {
    pub by: By,
    #[serde(default)]
    pub action: Option<String>,
    pub label: String,
    #[serde(default)]
    pub kind: ChangeKind,
    #[serde(default)]
    pub track: Option<u64>,
    #[serde(default)]
    pub block: Option<String>,
    #[serde(default)]
    pub fields: Vec<String>,
    pub when: When,
}

/// A name set on a point of the history, to go back to by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mark {
    pub name: String,
    /// The revision it names: the document as it was after that step.
    pub at: Revision,
    pub when: When,
}

impl Mark {
    /// Whether it was set before a rewrite (`Before <ACTION_ID> YYYY-MM-DD
    /// HH:MM`, maybe with ` 2`, ` 3` after it), not by a person.
    pub fn is_automatic(&self) -> bool {
        is_automatic(&self.name)
    }
}

/// A named step open now: every step recorded until it ends joins it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OpenStep {
    pub name: String,
    pub began: When,
    /// When a step last joined it (none yet: when it began).
    #[serde(default)]
    pub joined: Option<When>,
    /// Left this long with nothing joining it, whoever opened it has gone:
    /// it is closed, kept as the one step it is, its name saying
    /// [`UNFINISHED`].
    pub timeout_s: f64,
}

/// What a named step nobody ended says after its name.
pub const UNFINISHED: &str = " (unfinished)";

/// What to go back to: a step by its revision, a mark by its name, or the
/// song's file as it is on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RestoreTo {
    Step {
        revision: Revision,
    },
    Mark {
        name: String,
    },
    /// The song's own file: what was saved last, or what something else
    /// has written there since.
    SavedFile,
    /// A version its file keeps, by name; the version open stays the one open.
    Version {
        name: String,
    },
}

/// How long a named step stays open unless told (old `STEP_TIMEOUT_S`).
pub const STEP_TIMEOUT_S: f64 = 3700.0;
/// The shortest and longest a named step may be told to stay open.
pub const STEP_TIMEOUT_RANGE: (f64, f64) = (1.0, 86_400.0);
/// How many steps a reader is given at once, unless told.
pub const PAGE: usize = 50;
/// The most changes one page holds (old `SESSION_CHANGES`).
pub const MAX_CHANGES_PAGE: usize = 500;
/// How many steps a store keeps in memory for readers (old journal's
/// `KEPT`); older ones are [`History::forget_before`] and a reader is told
/// its page isn't complete.
pub const KEPT: usize = 2000;

/// The project's history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Description")]
pub struct History {
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    marks: Vec<Mark>,
    #[serde(default)]
    open: Option<OpenStep>,
    /// The last step forgotten: a reader asking from before it is told so.
    #[serde(default)]
    forgotten: Revision,
}

#[derive(Deserialize, JsonSchema)]
struct Description {
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    marks: Vec<Mark>,
    #[serde(default)]
    open: Option<OpenStep>,
    #[serde(default)]
    forgotten: Revision,
}

impl From<Description> for History {
    fn from(description: Description) -> History {
        History::from_parts(description.steps, description.marks, description.open, description.forgotten)
    }
}

impl History {
    /// A history from whatever a store holds: steps in revision order, a
    /// repeated revision keeps its first, a repeated mark name its first,
    /// marks in the order they name.
    pub fn from_parts(
        steps: impl IntoIterator<Item = Step>,
        marks: impl IntoIterator<Item = Mark>,
        open: Option<OpenStep>,
        forgotten: Revision,
    ) -> History {
        let mut history = History {
            open,
            forgotten,
            ..History::default()
        };
        for step in steps {
            if step.revision > forgotten && !history.steps.iter().any(|kept| kept.revision == step.revision) {
                history.steps.push(step);
            }
        }
        for mark in marks {
            if history.mark(&mark.name).is_none() {
                history.marks.push(mark);
            }
        }
        history.steps.sort_by_key(|step| step.revision);
        history.marks.sort_by(|a, b| a.at.cmp(&b.at).then(a.when.cmp(&b.when)));
        history
    }

    /// Where the document is: the last step's revision.
    pub fn revision(&self) -> Revision {
        self.steps.last().map_or(self.forgotten, |step| step.revision)
    }

    /// The steps kept, oldest first.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn step(&self, revision: Revision) -> Option<&Step> {
        self.steps.iter().find(|step| step.revision == revision)
    }

    /// The marks, in the order of the points they name.
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn mark(&self, name: &str) -> Option<&Mark> {
        self.marks.iter().find(|mark| mark.name == name)
    }

    /// The named step open now.
    pub fn open_step(&self) -> Option<&OpenStep> {
        self.open.as_ref()
    }

    /// The steps that joined the named step `name`, oldest first.
    pub fn steps_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Step> + 'a {
        self.steps.iter().filter(move |step| step.named.as_deref() == Some(name))
    }

    /// The history once the store has kept `step`: it moves the document on
    /// by one revision and joins the named step open now (one left open
    /// past its time is closed first), which stays open from then for its
    /// time again.
    pub fn record(&self, step: NewStep) -> History {
        let mut next = self.joined(step.when);
        let revision = Revision(next.revision().0 + 1);
        next.steps.push(Step {
            revision,
            by: step.by,
            action: step.action,
            label: step.label,
            kind: step.kind,
            track: step.track,
            block: step.block,
            fields: step.fields,
            when: step.when,
            named: next.open.as_ref().map(|open| open.name.clone()),
            restorable: true,
            restored: None,
        });
        next
    }

    /// The history once an edit made at `when` has joined the named step open
    /// then, for who keeps no steps of their own (a window).
    #[must_use]
    pub fn joined(&self, when: When) -> History {
        let mut next = self.expire(when);
        if let Some(open) = &mut next.open {
            open.joined = Some(when);
        }
        next
    }

    /// Whether the named step has been left open past its time at `now`:
    /// nothing joined it since. Anybody's edits join it, so it never stays
    /// open longer than [`STEP_TIMEOUT_S`] in all (or its own time, if that
    /// is longer), however busy the song is.
    pub fn is_abandoned(&self, now: When) -> bool {
        self.open.as_ref().is_some_and(|open| {
            let since = |then: When| (now.0 - then.0) as f64;
            since(open.joined.unwrap_or(open.began)) > open.timeout_s || since(open.began) > open.timeout_s.max(STEP_TIMEOUT_S)
        })
    }

    /// The history with the named step closed if it was left open past its
    /// time at `now` ([`is_abandoned`](Self::is_abandoned)): still one
    /// step to undo, called what it was and [`UNFINISHED`].
    pub fn expire(&self, now: When) -> History {
        let mut next = self.clone();
        if self.is_abandoned(now) {
            next.close_unfinished();
        }
        next
    }

    /// Close the named step open now as one nobody ended.
    fn close_unfinished(&mut self) {
        let Some(open) = self.open.take() else { return };
        let called = format!("{}{UNFINISHED}", open.name);
        // Its own: a step ended earlier may have had the name.
        for step in self
            .steps
            .iter_mut()
            .rev()
            .take_while(|step| step.named.as_deref() == Some(&open.name))
        {
            step.named = Some(called.clone());
        }
    }

    /// The history with every step up to `revision` forgotten (a store
    /// keeps [`KEPT`] in memory). Marks are kept: they still name a version
    /// the store can bring back.
    pub fn forget_before(&self, revision: Revision) -> History {
        let mut next = self.clone();
        let revision = revision.min(self.revision());
        next.steps.retain(|step| step.revision > revision);
        next.forgotten = next.forgotten.max(revision);
        next
    }

    /// The steps after `since`, oldest first, and whether they are all of
    /// them: not when older steps were forgotten, nor when `since` is past
    /// where the document is (a reader from before a restart).
    pub fn since(&self, since: Revision) -> (&[Step], bool) {
        let from = self.steps.partition_point(|step| step.revision <= since);
        let complete = since >= self.forgotten && since <= self.revision();
        (&self.steps[from..], complete)
    }

    /// Whether a call read at `want` may run now, or why not.
    pub fn check_revision(&self, want: Revision) -> Result<(), HistoryError> {
        let now = self.revision();
        if want == now {
            Ok(())
        } else if want > now {
            Err(HistoryError::Ahead { want, now })
        } else {
            Err(HistoryError::Stale {
                want,
                now,
                edits: self.since(want).0.len() as u64,
            })
        }
    }

    /// The history once a guarded call is let in: refused when the document
    /// has moved on from its revision, or when it names a step and another
    /// is open; a step it names and nobody opened is opened for it.
    pub fn admit(&self, guard: &RunGuard, when: When) -> Result<History, HistoryError> {
        if let Some(want) = guard.if_revision {
            self.check_revision(want)?;
        }
        match &guard.step {
            Some(name) => self.apply(
                &HistoryAction::BeginHistoryStep {
                    name: name.clone(),
                    timeout_s: None,
                },
                By::default(),
                when,
            ),
            None => Ok(self.expire(when)),
        }
    }

    /// The history after `action` by `by` at `when`, or why it's refused.
    pub fn apply(&self, action: &HistoryAction, by: By, when: When) -> Result<History, HistoryError> {
        let mut next = self.expire(when);
        match action {
            HistoryAction::BeginHistoryStep { name, timeout_s } => {
                check_name(name)?;
                match &next.open {
                    Some(open) if open.name == *name => {}
                    Some(open) => {
                        return Err(HistoryError::StepOpen { name: open.name.clone() });
                    }
                    None => {
                        let (least, most) = STEP_TIMEOUT_RANGE;
                        let timeout_s = timeout_s.unwrap_or(STEP_TIMEOUT_S);
                        if !timeout_s.is_finite() {
                            return Err(HistoryError::NotATimeout { timeout_s });
                        }
                        next.open = Some(OpenStep {
                            name: name.clone(),
                            began: when,
                            joined: None,
                            timeout_s: timeout_s.clamp(least, most),
                        });
                    }
                }
            }
            HistoryAction::EndHistoryStep { name, unfinished, .. } => match &next.open {
                Some(open) if open.name == *name && *unfinished => next.close_unfinished(),
                Some(open) if open.name == *name => next.open = None,
                _ => return Err(HistoryError::NoOpenStep { name: name.clone() }),
            },
            HistoryAction::MarkHistory { name } => {
                check_name(name)?;
                if next.mark(name).is_some() {
                    return Err(HistoryError::MarkExists { name: name.clone() });
                }
                next.marks.push(Mark {
                    name: name.clone(),
                    at: next.revision(),
                    when,
                });
            }
            HistoryAction::RemoveHistoryMark { name } => {
                if next.mark(name).is_none() {
                    return Err(HistoryError::NoSuchMark { name: name.clone() });
                }
                next.marks.retain(|mark| mark.name != *name);
            }
            HistoryAction::RestoreHistory { to } => {
                let label = match to {
                    // Before the first step: the song as it opened.
                    RestoreTo::Step { revision: Revision(0) } => String::from("Back to as it opened"),
                    RestoreTo::Step { revision } => {
                        let step = next.step(*revision).ok_or(HistoryError::NoSuchStep { revision: *revision })?;
                        if !step.restorable {
                            return Err(HistoryError::NotRestorable { revision: *revision });
                        }
                        format!("Back to step {}: {}", revision.0, step.label)
                    }
                    RestoreTo::Mark { name } => {
                        let mark = next.mark(name).ok_or_else(|| HistoryError::NoSuchMark { name: name.clone() })?;
                        if next.step(mark.at).is_some_and(|step| !step.restorable) {
                            return Err(HistoryError::NotRestorable { revision: mark.at });
                        }
                        format!("Back to {name}")
                    }
                    RestoreTo::Version { name } => format!("Back to {name}"),
                    RestoreTo::SavedFile => String::from("Back to the saved file"),
                };
                next = next.record(NewStep {
                    by,
                    action: Some(String::from("history.restore_history")),
                    label,
                    kind: ChangeKind::Undo,
                    when,
                    ..NewStep::default()
                });
                if let Some(step) = next.steps.last_mut() {
                    step.restored = Some(to.clone());
                }
            }
        }
        Ok(next)
    }

    /// What a reader asked for.
    pub fn answer(&self, query: &HistoryQuery) -> HistoryAnswer {
        match query {
            HistoryQuery::ListHistory { offset, limit } => HistoryAnswer::History(self.moments(*offset, limit.unwrap_or(PAGE))),
            HistoryQuery::ListChanges { since, offset, limit } => {
                let (steps, complete) = self.since(*since);
                let limit = limit.unwrap_or(PAGE).min(MAX_CHANGES_PAGE);
                let start = (*offset).min(steps.len());
                let end = start.saturating_add(limit).min(steps.len());
                HistoryAnswer::Changes(Changes {
                    revision: self.revision(),
                    since: *since,
                    complete,
                    total: steps.len(),
                    offset: start,
                    changes: steps[start..end].to_vec(),
                    next: (end < steps.len()).then_some(end),
                })
            }
        }
    }

    /// The steps and marks, newest first; a mark comes before the step it
    /// names (it was set after it).
    fn moments(&self, offset: usize, limit: usize) -> Moments {
        let mut all: Vec<Moment> = self
            .steps
            .iter()
            .map(|step| Moment::Step {
                revision: step.revision,
                label: step.label.clone(),
                action: step.action.clone(),
                when: step.when,
                restorable: step.restorable,
            })
            .chain(self.marks.iter().map(|mark| Moment::Mark {
                name: mark.name.clone(),
                at: mark.at,
                when: mark.when,
            }))
            .collect();
        all.sort_by_key(|moment| core::cmp::Reverse(moment.order()));
        let total = all.len();
        let moments = all.into_iter().skip(offset).take(limit).collect();
        Moments { moments, total }
    }
}

fn check_name(name: &str) -> Result<(), HistoryError> {
    if name.trim().is_empty() {
        Err(HistoryError::NoName)
    } else {
        Ok(())
    }
}

/// Whether `name` is a mark set before a rewrite (`Before <ACTION_ID>
/// YYYY-MM-DD HH:MM`, maybe ` 2`, ` 3` after it): never one a person named,
/// nor a live set's `Before joining …` (old `safety_net::is_automatic`).
pub fn is_automatic(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Before ") else {
        return false;
    };
    let Some((action, rest)) = rest.split_once(' ') else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let id = action.starts_with(|c: char| c.is_ascii_uppercase())
        && action.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let mut words = rest.split(' ');
    let date = words.next().is_some_and(|d| {
        let mut parts = d.split('-');
        (0..3).all(|_| parts.next().is_some_and(digits)) && parts.next().is_none()
    });
    let time = words
        .next()
        .is_some_and(|t| t.split_once(':').is_some_and(|(h, m)| digits(h) && digits(m)));
    let tail = words.next().is_none_or(digits) && words.next().is_none();
    id && date && time && tail
}

/// `wanted`, or with ` 2`, ` 3`, … after it when a mark is already called
/// that: two rewrites in one minute leave two ways back (old
/// `safety_net::name_for`).
pub fn unique_mark_name(wanted: &str, taken: &[&str]) -> String {
    if !taken.contains(&wanted) {
        return String::from(wanted);
    }
    (2_u32..)
        .map(|n| format!("{wanted} {n}"))
        .find(|name| !taken.contains(&name.as_str()))
        .unwrap_or_else(|| String::from(wanted))
}

/// What a call to run an action carries besides the action (old
/// `AGENT_RUN`): the revision its caller read, and the named step it joins.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct RunGuard {
    #[serde(default)]
    pub if_revision: Option<Revision>,
    #[serde(default)]
    pub step: Option<String>,
}

/// Everything anyone can do to the history itself. As JSON an action is
/// `{"action": "begin_history_step", "name": "Agent: tighten snare"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HistoryAction {
    /// From now, every step joins one named step until it ends: one undo.
    /// Another is refused while one is open. With nothing joining it for
    /// `timeout_s` (3700), it is closed as it is, called unfinished.
    BeginHistoryStep {
        name: String,
        #[serde(default)]
        timeout_s: Option<f64>,
    },
    /// End the named step open now.
    EndHistoryStep {
        name: String,
        // Left by whoever opened it, and named so: said by what serves them
        // when they go, so no caller is told of it.
        #[serde(default, skip_serializing_if = "core::ops::Not::not")]
        #[schemars(skip)]
        unfinished: bool,
        // End and undo an exclusive agent step in one window turn.
        #[serde(default, skip_serializing_if = "core::ops::Not::not")]
        #[schemars(skip)]
        discard_if_exclusive: bool,
    },
    /// Name the point the document is at now, to go back to by name.
    MarkHistory { name: String },
    /// Take a mark's name away; the steps stay.
    RemoveHistoryMark { name: String },
    /// Bring the document back to how it was after a step or at a mark, as
    /// one new step: nothing of the history is rewritten, and undo takes it
    /// back (old `SESSION_HISTORY_RESTORE`).
    RestoreHistory { to: RestoreTo },
}

/// What a reader can ask of the history. Reads change nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HistoryQuery {
    /// Every step and mark, newest first, a page at a time (old
    /// `SESSION_HISTORY`).
    ListHistory {
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        limit: Option<usize>,
    },
    /// The steps after revision `since`, oldest first, a page at a time (50,
    /// 500 at most: old `SESSION_CHANGES`).
    ListChanges {
        #[serde(default)]
        since: Revision,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        limit: Option<usize>,
    },
}

/// One step or mark, as a list of the history shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Moment {
    Step {
        revision: Revision,
        label: String,
        action: Option<String>,
        when: When,
        restorable: bool,
    },
    Mark {
        name: String,
        at: Revision,
        when: When,
    },
}

impl Moment {
    /// Oldest to newest: by revision, a mark after the step it names.
    fn order(&self) -> (Revision, u8) {
        match self {
            Moment::Step { revision, .. } => (*revision, 0),
            Moment::Mark { at, .. } => (*at, 1),
        }
    }
}

/// A page of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Moments {
    pub moments: Vec<Moment>,
    pub total: usize,
}

/// A page of the steps since a revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Changes {
    /// Where the document is now.
    pub revision: Revision,
    pub since: Revision,
    /// False when older steps were forgotten, or `since` is from before a
    /// restart.
    pub complete: bool,
    pub total: usize,
    pub offset: usize,
    pub changes: Vec<Step>,
    /// The offset of the next page, when there is one.
    pub next: Option<usize>,
}

/// What [`History::answer`] gives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HistoryAnswer {
    History(Moments),
    Changes(Changes),
}

/// Why a history action or a guarded call was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum HistoryError {
    #[error("the document moved on from revision {} to {} ({edits} edits since): nothing was run", want.0, now.0)]
    Stale { want: Revision, now: Revision, edits: u64 },
    #[error("the document is at revision {}, not {}: it restarted since that was read", now.0, want.0)]
    Ahead { want: Revision, now: Revision },
    #[error("the step {name:?} is open: end it first")]
    StepOpen { name: String },
    #[error("no step called {name:?} is open")]
    NoOpenStep { name: String },
    #[error("a step or mark needs a name")]
    NoName,
    #[error("{timeout_s} isn't a number of seconds")]
    NotATimeout { timeout_s: f64 },
    #[error("there's already a mark called {name:?}")]
    MarkExists { name: String },
    #[error("there's no mark called {name:?}")]
    NoSuchMark { name: String },
    #[error("there's no step {} kept", revision.0)]
    NoSuchStep { revision: Revision },
    #[error("step {} can't be gone back to: the song as it was then isn't kept", revision.0)]
    NotRestorable { revision: Revision },
    #[error("the song has no version called {name:?}")]
    NoSuchVersion { name: String },
    #[error("the song's saved file can't be gone back to: {why}")]
    NoSavedFile { why: String },
}

/// The history as a store keeps it beside the document: every step kept as
/// it happens, the history's own actions (a restore moves the document
/// back as one new step), and the reads. `history-fake` keeps it in
/// memory; `session-history` beside the document's updates.
#[architect::service(fake)]
pub trait HistoryStore {
    /// Keep a step the document was just moved by; its revision.
    fn record(&self, step: NewStep) -> Revision;

    /// Do `action` by `by` at `when`: a restore brings the document back
    /// as one new step. The revision the history is at after it.
    fn apply(&self, action: HistoryAction, by: By, when: When) -> Result<Revision, HistoryError>;

    /// Close the named step if nothing has joined it for its time
    /// ([`History::is_abandoned`]), before anything new could: what comes
    /// next is a step of its own. Whether it did. Asked with the time by
    /// whoever moves the document, before each step.
    fn close_abandoned(&self, now: When) -> bool;

    /// What a reader asked for.
    fn answer(&self, query: HistoryQuery) -> HistoryAnswer;
}

impl History {
    /// The history with every step up to `revision` kept but no longer
    /// restorable: what a prune that let go of their changes leaves.
    pub fn unrestorable_upto(&self, revision: Revision) -> History {
        let mut next = self.clone();
        for step in next.steps.iter_mut().filter(|step| step.revision <= revision) {
            step.restorable = false;
        }
        next
    }
}

/// The JSON Schema of [`HistoryAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(HistoryAction)
}

/// The JSON Schema of [`HistoryQuery`].
pub fn query_schema() -> schemars::Schema {
    schemars::schema_for!(HistoryQuery)
}

#[cfg(test)]
mod tests;
