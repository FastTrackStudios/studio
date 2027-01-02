use std::sync::{Mutex, PoisonError};

use actions::{Action, CATALOG, Refusal, Request};
use architect_surface::{Class, Effect, Next, Surface};
use serde_json::json;
use session::Author;

use crate::{ActionSurface, NO_WINDOW, Runner, WINDOWS_OWN, fault_of, fault_of_batch, written};

/// A runner that keeps every request's name and answers like a document:
/// each document edit is a change, `watch.changes_since` says what came.
#[derive(Default)]
struct Fake {
    window: bool,
    alone: bool,
    /// Its person edits in every step, as a window says when one ends.
    others_edit: bool,
    /// Every step has closed by itself before it's ended.
    closes_early: bool,
    log: Mutex<Vec<String>>,
    changes: Mutex<Vec<String>>,
}

impl Runner for Fake {
    fn run(&self, request: Request) -> Result<Option<serde_json::Value>, Refusal> {
        let name = request.action.name().to_string();
        self.log.lock().unwrap_or_else(PoisonError::into_inner).push(name.clone());
        let mut changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        match &request.action {
            Action::Watch(changes::WatchQuery::ChangesSince { since }) => {
                let since = since.unwrap_or(changes.len() as u64) as usize;
                let steps: Vec<_> = changes
                    .iter()
                    .enumerate()
                    .skip(since)
                    .map(|(at, name)| json!({ "revision": at, "name": name }))
                    .collect();
                Ok(Some(json!({ "next": changes.len(), "actions": steps, "lost": false })))
            }
            // The project as its edits left it (the history's own step marks aren't edits).
            Action::Read(actions::read::ReadAction::GetProject) => Ok(Some(
                json!({ "edits": changes.iter().filter(|name| !name.starts_with("project_history.")).count() }),
            )),
            Action::ProjectHistoryRead(_) => Ok(Some(json!({ "changes": { "revision": changes.len() } }))),
            Action::ProjectHistory(history::HistoryAction::EndHistoryStep { name, .. }) if self.closes_early => {
                Err(Refusal::ProjectHistory(history::HistoryError::NoOpenStep { name: name.clone() }))
            }
            Action::ProjectHistory(history::HistoryAction::EndHistoryStep { .. }) if self.others_edit => {
                changes.push(name);
                Ok(Some(json!({ "undo_is_this_step": false })))
            }
            Action::Mixer(_) => Err(Refusal::Mixer(mixer::MixerError::NoSuchTrack { id: track::TrackId(4) })),
            action if action.is_document_edit() || matches!(action, Action::ProjectHistory(_) | Action::History(_)) => {
                changes.push(name);
                Ok(None)
            }
            _ => Ok(Some(json!({ "ran": name }))),
        }
    }

    fn has_window(&self) -> bool {
        self.window
    }
    fn edits_alone(&self) -> bool {
        self.alone
    }
}

#[test]
fn every_action_in_the_table_is_an_op_and_every_op_an_action() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    let ops: Vec<String> = surface.ops().iter().map(|op| op.name.clone()).collect();
    let table: Vec<String> = CATALOG.iter().map(|entry| entry.name.to_string()).collect();
    assert_eq!(ops, table);
    for (op, entry) in surface.ops().iter().zip(CATALOG) {
        assert_eq!(op.input["type"], "object", "{}", op.name);
        assert!(
            op.input["properties"].get("action").is_none(),
            "{} doesn't ask for its own name",
            op.name
        );
        let effect = match entry.effect {
            actions::Effect::Reads => Effect::Reads,
            actions::Effect::Changes => Effect::Changes,
            actions::Effect::Destroys => Effect::Destroys,
        };
        assert_eq!(op.effect, effect, "{}", op.name);
    }
}

#[test]
fn every_windows_own_name_is_in_the_table_and_unavailable_without_a_window() {
    for own in WINDOWS_OWN {
        assert!(
            CATALOG
                .iter()
                .any(|entry| entry.name.to_string() == *own || entry.name.contract == *own),
            "{own} is in the table"
        );
    }
    let alone = ActionSurface::new(Fake::default(), Author::LOCAL);
    assert_eq!(
        alone.op("workspace.recall_screenset").unwrap().unavailable.as_deref(),
        Some(NO_WINDOW)
    );
    assert!(
        alone.op("timeline.set_edit_cursor").unwrap().is_available(),
        "presence runs without a window"
    );
    let windowed = ActionSurface::new(
        Fake {
            window: true,
            ..Fake::default()
        },
        Author::LOCAL,
    );
    assert!(windowed.ops().iter().all(|op| op.is_available()));
}

/// A macro is reached by its own name, as `run` of an MCP client has it.
#[test]
fn a_macros_own_name_runs_it_with_what_its_given() {
    let surface = ActionSurface::new(
        Fake {
            window: true,
            ..Fake::default()
        },
        Author::LOCAL,
    );
    assert_eq!(surface.op("macro.tighten-the-kit").unwrap().name, "macros.run_macro");
    let ran = surface.call("macro.tighten-the-kit", json!({ "strength": 0.5 }));
    assert_eq!(ran.unwrap(), json!({ "ran": "macros.run_macro" }));
    assert!(surface.op("macro.").is_err());
}

#[test]
fn a_call_runs_the_request_and_a_refusal_is_a_typed_fault_naming_its_contract() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    assert_eq!(
        surface.call("transport.play", json!({})).unwrap(),
        json!({ "ran": "transport.play" })
    );
    let fault = surface.call("mixer.set_volume", json!({ "id": 4, "gain": 0.5 })).unwrap_err();
    assert_eq!(
        (fault.class, fault.detail["contract"].clone(), fault.detail["error"].clone()),
        (Class::NotFound, json!("mixer"), json!("no_such_track"))
    );
    assert_eq!(fault.see, ["read.get_project"]);
    let fault = surface.call("play", json!({ "loudly": true })).unwrap_err();
    assert_eq!(fault.class, Class::BadCall);
    let fault = surface.call("mixer.set_volum", json!({})).unwrap_err();
    assert_eq!(fault.class, Class::NotFound);
    assert!(fault.see.contains(&"mixer.set_volume".to_owned()), "{:?}", fault.see);
}

#[test]
fn an_effect_or_a_parameter_that_isnt_there_is_not_found_with_what_there_is() {
    let why = signal::SignalError::UnknownParameter {
        block: "3".into(),
        kind: "reverb".into(),
        parameter: "decya".into(),
        nearest: ["decay".into()].into(),
        has: ["mix".into(), "decay".into()].into(),
    };
    let fault = fault_of(&Refusal::Effects(why.into()));
    assert_eq!(
        (fault.class, fault.detail["error"].clone(), fault.detail["nearest"].clone()),
        (Class::NotFound, json!("unknown_parameter"), json!(["decay"]))
    );
    assert!(fault.message.contains("did you mean decay?"), "{}", fault.message);
    assert_eq!(fault.see, ["effects_read.list_chains"]);
}

#[test]
fn a_refused_batch_is_classed_as_the_step_that_was_and_says_which() {
    let why = Refusal::Mixer(mixer::MixerError::NoSuchTrack { id: track::TrackId(4) });
    let fault = fault_of_batch(&actions::BatchError::Refused {
        step: 3,
        why: Box::new(why),
    });
    assert_eq!(
        (fault.class, fault.see.as_slice()),
        (Class::NotFound, ["read.get_project".to_owned()].as_slice())
    );
    assert_eq!(
        (&fault.detail["step"], &fault.detail["why"]["contract"]),
        (&json!(3), &json!("mixer"))
    );
    assert!(fault.message.contains("step 3"), "{}", fault.message);
}

#[test]
fn written_for_http_a_fault_is_what_mcp_answers_with_the_refusals_own_fields_beside_it() {
    let fault = fault_of(&Refusal::Mixer(mixer::MixerError::NoSuchTrack { id: track::TrackId(4) }));
    let http = written(&fault);
    for (field, value) in serde_json::to_value(&fault).unwrap().as_object().unwrap() {
        assert_eq!(&http[field], value, "{field}");
    }
    assert_eq!(
        (&http["contract"], &http["error"], &http["id"]),
        (&json!("mixer"), &json!("no_such_track"), &json!(4))
    );
}

#[test]
fn arguments_an_action_wont_take_point_at_the_action_and_busy_says_how_long() {
    let bad = fault_of(&Refusal::Action(actions::ActionError::BadArguments {
        name: "mixer.set_volume".into(),
        why: "no gain".into(),
    }));
    assert_eq!(
        (bad.class, bad.see.as_slice()),
        (Class::BadCall, ["mixer.set_volume".to_owned()].as_slice())
    );
    let busy = fault_of(&Refusal::Transport(transport::TransportError::Busy));
    assert!(
        matches!(busy.retry, architect_surface::Retry::Later { after_ms } if after_ms > 0),
        "{busy:?}"
    );
}

#[test]
fn a_window_refusal_says_no_window_is_attached() {
    let fault = fault_of(&Refusal::Action(actions::ActionError::WindowsOwn {
        name: "dock.toggle_dock".into(),
    }));
    assert_eq!(fault.class, Class::Unavailable);
    assert!(fault.message.contains("no window is attached"), "{}", fault.message);
}

#[test]
fn a_group_is_a_history_step_and_a_discarded_one_is_undone_only_if_it_changed_something() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    surface.begin_group("Script: a").unwrap();
    surface
        .call("track.add_track", json!({ "track": { "id": 1, "name": "Kick" } }))
        .unwrap();
    surface.end_group("Script: a", false).unwrap();
    let log = surface.runner().log.lock().unwrap().clone();
    assert_eq!(log.last().map(String::as_str), Some("history.undo"));
    assert!(log.contains(&"project_history.begin_history_step".to_owned()) && log.contains(&"project_history.end_history_step".to_owned()));
    surface.begin_group("Script: b").unwrap();
    surface.end_group("Script: b", false).unwrap();
    let log = surface.runner().log.lock().unwrap().clone();
    assert_eq!(
        log.iter().filter(|name| *name == "history.undo").count(),
        1,
        "nothing changed: nothing undone"
    );
    assert_eq!(surface.end_group("Script: c", true).unwrap_err().class, Class::Conflict);
}

#[test]
fn watch_changes_gives_each_step_from_now_on() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    surface
        .call("track.add_track", json!({ "track": { "id": 1, "name": "Kick" } }))
        .unwrap();
    let mut changes = surface.subscribe("watch.changes", json!({})).unwrap();
    surface
        .call("track.add_track", json!({ "track": { "id": 2, "name": "Snare" } }))
        .unwrap();
    let Next::Event(step) = changes.next_within(std::time::Duration::from_millis(100)) else {
        panic!("a step")
    };
    assert_eq!(step["name"], "track.add_track");
    assert_eq!(changes.next_within(std::time::Duration::ZERO), Next::Quiet);
}

#[test]
fn an_old_name_runs_the_new_action_and_says_what_to_call_it() {
    const RENAMED: &[actions::Alias] = &[
        actions::Alias {
            old: "transport.start",
            new: "transport.play",
            since: actions::API_VERSION,
            removed_in: 2,
        },
        actions::Alias {
            old: "track.put_track",
            new: "track.add_track",
            since: actions::API_VERSION,
            removed_in: 2,
        },
    ];
    let surface = ActionSurface::with_aliases(Fake::default(), Author::LOCAL, RENAMED);
    let deprecated = json!({ "use": "transport.play", "removed_in": 2 });
    assert_eq!(
        surface.call("transport.start", json!({})).unwrap(),
        json!({ "ran": "transport.play", "deprecated": deprecated })
    );
    // One that answers nothing answers the notice.
    let added = surface
        .call("track.put_track", json!({ "track": { "id": 1, "name": "Kick" } }))
        .unwrap();
    assert_eq!(added, json!({ "deprecated": { "use": "track.add_track", "removed_in": 2 } }));
    // Its arguments are the new one's, checked as they are.
    assert_eq!(
        surface.call("transport.start", json!({ "loudly": true })).unwrap_err().class,
        Class::BadCall
    );
    // Never listed, and the new name says nothing.
    assert!(surface.ops().iter().all(|op| op.name != "transport.start"));
    assert_eq!(
        surface.call("transport.play", json!({})).unwrap(),
        json!({ "ran": "transport.play" })
    );
    assert_eq!(surface.call("transport.begin", json!({})).unwrap_err().class, Class::NotFound);
}

#[test]
fn a_group_in_a_step_the_caller_opened_joins_it_and_a_discarded_one_goes_back_to_where_it_began() {
    let surface = ActionSurface::new(
        Fake {
            alone: true,
            ..Fake::default()
        },
        Author::LOCAL,
    );
    let add = |id: u64| {
        surface
            .call("track.add_track", json!({ "track": { "id": id, "name": "Kick" } }))
            .unwrap()
    };
    let count = |name: &str| surface.runner().log.lock().unwrap().iter().filter(|ran| *ran == name).count();
    surface
        .call("project_history.begin_history_step", json!({ "name": "Agent: a" }))
        .unwrap();
    for id in 1..=3 {
        surface.begin_group("Batch").unwrap();
        add(id);
        surface.end_group("Batch", true).unwrap();
    }
    // Each asks for the step by its name again, which changes nothing while it is open.
    assert_eq!(
        (
            count("project_history.begin_history_step"),
            count("project_history.end_history_step")
        ),
        (4, 0),
        "one step, still open"
    );
    surface.begin_group("Batch").unwrap();
    add(4);
    surface.end_group("Batch", false).unwrap();
    assert_eq!(
        (count("project_history.restore_history"), count("history.undo")),
        (1, 0),
        "its own part alone is taken back"
    );
    surface
        .call("project_history.end_history_step", json!({ "name": "Agent: a" }))
        .unwrap();
    // The step ended: the next group is a step of its own again.
    surface.begin_group("Batch").unwrap();
    surface.end_group("Batch", true).unwrap();
    assert_eq!(
        (
            count("project_history.begin_history_step"),
            count("project_history.end_history_step")
        ),
        (6, 2)
    );
}

/// Two people in one song: what the other changed while a script ran is
/// theirs, so a script that failed having changed nothing takes nothing
/// back (it took back the step made here before it).
#[test]
fn a_discarded_group_takes_back_nothing_when_only_somebody_else_changed_something() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    let count = |name: &str| surface.runner().log.lock().unwrap().iter().filter(|ran| *ran == name).count();
    let theirs = || surface.runner().changes.lock().unwrap().push("mixer.set_volume".to_owned());
    surface
        .call("track.add_track", json!({ "track": { "id": 1, "name": "Kick" } }))
        .unwrap();
    surface.begin_group("Script: a").unwrap();
    theirs();
    surface.call("read.get_project", json!({})).unwrap();
    surface.call("transport.play", json!({})).unwrap();
    surface.end_group("Script: a", false).unwrap();
    assert_eq!(count("history.undo"), 0, "the track added before the script stays");
    surface.begin_group("Script: b").unwrap();
    theirs();
    surface
        .call("track.add_track", json!({ "track": { "id": 2, "name": "Snare" } }))
        .unwrap();
    surface.end_group("Script: b", false).unwrap();
    assert_eq!(count("history.undo"), 1, "its own step is taken back");
}

/// Where others edit too, taking a group back would take their edits with
/// it: it asks for a step of its own, which the history refuses while one
/// is open.
#[test]
fn a_group_where_others_edit_never_joins_a_step() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    surface
        .call("project_history.begin_history_step", json!({ "name": "Agent: a" }))
        .unwrap();
    surface.begin_group("Batch").unwrap();
    surface.end_group("Batch", false).unwrap();
    let ran = |name: &str| surface.runner().log.lock().unwrap().iter().filter(|ran| *ran == name).count();
    assert_eq!(
        (ran("project_history.begin_history_step"), ran("project_history.restore_history")),
        (2, 0)
    );
}

/// A group discarded by `runner`, with the fault it gave and what ran: of
/// one track added, or of nothing, and an edit of the owner's in it.
fn discarded(runner: Fake, adds: bool) -> (Result<(), architect_surface::Fault>, Vec<String>) {
    let surface = ActionSurface::new(runner, Author::LOCAL);
    surface.begin_group("Batch").unwrap();
    if adds {
        surface
            .call("track.add_track", json!({ "track": { "id": 1, "name": "Kick" } }))
            .unwrap();
    }
    surface.runner().changes.lock().unwrap().push("mixer.set_volume".into());
    let ended = surface.end_group("Batch", false);
    let log = surface.runner().log.lock().unwrap().clone();
    (ended, log)
}

#[test]
fn a_discarded_group_somebody_else_edited_in_is_never_undone() {
    let edited = || Fake {
        others_edit: true,
        ..Fake::default()
    };
    let (ended, log) = discarded(edited(), true);
    let fault = ended.unwrap_err();
    assert_eq!(
        (fault.class, &fault.detail),
        (
            Class::Conflict,
            &json!({ "error": "edited_meanwhile", "left_in_place": ["track.add_track"] })
        )
    );
    assert!(fault.message.contains("track.add_track"), "{}", fault.message);
    assert!(!log.contains(&"history.undo".to_owned()), "{log:?}");
    // One that did nothing left nothing: the owner's edit is theirs.
    let (ended, log) = discarded(edited(), false);
    assert_eq!(ended, Ok(()));
    assert!(!log.contains(&"history.undo".to_owned()), "{log:?}");
}

#[test]
fn a_discarded_group_whose_step_closed_early_goes_back_whole_or_says_it_didnt() {
    let closed = |alone| Fake {
        alone,
        closes_early: true,
        ..Fake::default()
    };
    let (ended, log) = discarded(closed(true), true);
    assert_eq!(ended, Ok(()));
    assert_eq!(log.last().map(String::as_str), Some("project_history.restore_history"));
    let (ended, log) = discarded(closed(false), true);
    assert_eq!(
        ended.unwrap_err().detail,
        json!({ "error": "closed_early", "left_in_place": ["track.add_track"] })
    );
    assert!(!log.contains(&"history.undo".to_owned()), "{log:?}");
}

#[test]
fn comparing_a_mix_is_qualified_and_editing_keeps_the_short_name() {
    let surface = ActionSurface::new(Fake::default(), Author::LOCAL);
    assert_eq!(surface.op("compare").unwrap().name, "edit_read.compare");
    let mix = surface.op("listen.compare").unwrap();
    assert_eq!(mix.effect, Effect::Reads);
    for field in ["span", "source", "change", "inline"] {
        assert!(mix.input["properties"].get(field).is_some(), "missing {field}");
    }
}

/// What a list of tools shows of an action is its whole first sentence, not
/// its first line (#2970).
#[test]
fn a_summary_is_a_whole_sentence() {
    let ops = crate::ops(true);
    let of = |name: &str| ops.iter().find(|op| op.name == name).unwrap();
    for name in ["listen.compare", "listen.compare_sounds", "listen.start_bounce"] {
        let op = of(name);
        assert!(op.summary.ends_with('.'), "{name}: {}", op.summary);
        let all = op.description.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(all.starts_with(&op.summary), "{name}: {}", op.summary);
    }
}
