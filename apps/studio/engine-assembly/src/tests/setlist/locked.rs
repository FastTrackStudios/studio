//! Show mode (#1038): the set checked and locked, by name as anybody asks.

use std::sync::Arc;

use serde_json::json;
use show_mode::{Mode, ShowModeError, ShowModeNow, check::Severity};

use super::{within::playing, *};

fn set_ready(engine: &Engine) {
    while !engine.setlist_ready().unwrap().done {
        std::thread::yield_now();
    }
}

fn now(engine: &Engine) -> ShowModeNow {
    engine.show_mode()
}

fn is_locked(answer: Result<Option<serde_json::Value>, actions::Refusal>) -> bool {
    matches!(answer, Err(actions::Refusal::Action(actions::ActionError::Locked { .. })))
}

#[test]
fn a_show_refuses_edits_and_background_work_until_it_is_left() {
    let (engine, _root) = playing(Some(0.25), false);
    set_ready(&engine);
    let run = |json| by_name(&engine, json);
    let rename = json!({"action": "rename_track", "id": 1, "name": "Other"});
    let analysis = json!({"action": "analyze_setlist"});
    let save = json!({"action": "save_session"});

    run(json!({"action": "show_mode.enter_show"})).unwrap();
    let entered = now(&engine);
    assert!(entered.mode.is_show() && !entered.checking);
    let report = entered.report.unwrap();
    assert_eq!(
        (report.set.as_str(), report.blocking().count()),
        ("Gig", 0),
        "{:?}",
        report.findings
    );
    assert!(report.headroom.is_some(), "each song was played through");

    for json in [&rename, &analysis, &save, &json!({"action": "history.undo"})] {
        let answer = run(json.clone());
        assert!(is_locked(answer.clone()), "{json}: {answer:?}");
    }
    let batch: action_call::Value = serde_json::from_value(json!({"actions": [rename.clone()]})).unwrap();
    let batch = actions::Batch::from_value(batch).unwrap();
    assert!(matches!(engine.run_batch(batch), Err(actions::BatchError::Refused { step: 0, .. })));
    let song: action_call::Value = serde_json::from_value(rename.clone()).unwrap();
    assert!(is_locked(engine.run_on("Two", actions::Request::from_value(song).unwrap())));

    run(json!({"action": "set_volume", "id": 1, "gain": 0.5})).unwrap();
    run(json!({"action": "vamp_section"})).unwrap();
    assert!(engine.writes_wait());
    run(json!({"action": "stop_setlist"})).unwrap();
    assert!(!engine.writes_wait());
    run(save).unwrap();
    assert!(is_locked(run(rename.clone())), "stopped, it's still the show");

    let refused = run(json!({"action": "show_mode.enter_show"})).unwrap_err();
    assert_eq!(refused, actions::Refusal::ShowMode(ShowModeError::AlreadyInShow));
    run(json!({"action": "show_mode.leave_show"})).unwrap();
    assert_eq!(now(&engine).mode, Mode::Rehearsal);
    run(rename).unwrap();
}

#[test]
fn a_set_with_a_recording_gone_cannot_start_its_show() {
    let (engine, root) = playing(Some(0.25), false);
    set_ready(&engine);
    std::fs::remove_file(root.path().join("Songs/Two/Media/tone.wav")).unwrap();
    let refused = by_name(&engine, json!({"action": "show_mode.enter_show"})).unwrap_err();
    let actions::Refusal::ShowMode(ShowModeError::CheckFailed { blocking }) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(blocking.len(), 1, "{blocking:?}");
    assert!(blocking[0].contains("tone.wav"), "{blocking:?}");
    let left = now(&engine);
    assert_eq!(left.mode, Mode::Rehearsal);
    let found = left.report.unwrap().findings;
    assert_eq!((found[0].severity, found[0].place.to_lowercase()), (Severity::Blocks, "two".into()));
    by_name(&engine, json!({"action": "rename_track", "id": 1, "name": "Other"})).unwrap();
}

#[test]
fn nothing_open_is_no_show() {
    let engine = engine();
    let report = engine.check_show().unwrap();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(report.findings[0].what, "no set is open");
}

#[test]
fn jobs_wait_from_when_the_show_starts_to_when_it_is_left() {
    use jobs::Jobs as _;
    let (engine, _root) = playing(None, false);
    set_ready(&engine);
    let job = engine.jobs.start("Rendering".into(), 2, true);
    engine.enter_show().unwrap();
    let noted = now(&engine).report.unwrap().findings;
    assert!(noted.iter().any(|finding| finding.what.starts_with("Rendering")), "{noted:?}");
    let jobs = engine.jobs.clone();
    let work = std::thread::spawn(move || (jobs.is_cancelled(job), std::time::Instant::now()));
    let left = std::time::Instant::now();
    engine.leave_show().unwrap();
    let (cancelled, went_on) = work.join().unwrap();
    assert!(!cancelled && went_on > left);
}

/// Runs `json` as anybody asks, on a thread of its own, once it waits as a
/// job: that job with what comes of it.
fn waiting(
    engine: &Arc<Engine>,
    json: serde_json::Value,
) -> (
    jobs::Job,
    std::thread::JoinHandle<Result<Option<serde_json::Value>, actions::Refusal>>,
) {
    use jobs::Jobs as _;
    let asked = engine.clone();
    let answer = std::thread::spawn(move || by_name(&asked, json));
    loop {
        if let Some(job) = engine.jobs.list().into_iter().find(|job| job.label.starts_with("Waiting")) {
            return (job, answer);
        }
        assert!(!answer.is_finished(), "it didn't wait: {:?}", answer.join());
        std::thread::yield_now();
    }
}

#[test]
fn while_somebody_listens_a_measurement_waits_and_can_be_stopped() {
    use jobs::Jobs as _;
    let (engine, _root) = playing(None, false);
    let engine = Arc::new(engine);
    let measure = json!({"action": "listen.measure_sections"});
    by_name(&engine, json!({"action": "show_mode.start_listening"})).unwrap();
    let since = now(&engine).listening.unwrap();
    by_name(&engine, json!({"action": "show_mode.start_listening"})).unwrap();
    assert_eq!(now(&engine).listening, Some(since), "on already, it's as it was");

    let (job, answer) = waiting(&engine, measure.clone());
    assert!(job.cancellable && job.label.contains("listen.measure_sections"), "{job:?}");
    by_name(&engine, json!({"action": "jobs.cancel_job", "id": job.id})).unwrap();
    assert_eq!(
        answer.join().unwrap(),
        Err(actions::Refusal::Listen(render::ListenError::Cancelled))
    );
    // So does everything else that plays the mix before it answers.
    for asked in [
        json!({"action": "mix_check.check_mix", "listen": {"from": 0.0, "to": 1.0}}),
        json!({"action": "reference.match"}),
        json!({"action": "gain_staging.match_loudness", "tracks": [1]}),
    ] {
        let (job, answer) = waiting(&engine, asked);
        by_name(&engine, json!({"action": "jobs.cancel_job", "id": job.id})).unwrap();
        assert!(answer.join().unwrap().is_err());
    }

    let (_, answer) = waiting(&engine, measure);
    by_name(&engine, json!({"action": "show_mode.stop_listening"})).unwrap();
    let went_on = answer.join().unwrap();
    assert!(
        !is_locked(went_on.clone()) && went_on != Err(actions::Refusal::Listen(render::ListenError::Cancelled)),
        "{went_on:?}"
    );
    assert_eq!((now(&engine).listening, engine.jobs.list().len()), (None, 0));
}

#[test]
fn while_somebody_listens_only_agents_edits_are_held() {
    let (engine, _root) = playing(None, false);
    set_ready(&engine);
    assert_eq!(engine.held_from_agents("mixer.set_volume", None), None);
    engine.listening_now(true);
    let held = engine.held_from_agents("mixer.set_volume", None).unwrap();
    assert!(held.to_string().contains("somebody is listening"), "{held}");
    by_name(&engine, json!({"action": "add_track", "track": {"id": 2, "name": "Mine"}})).unwrap();
    by_name(&engine, json!({"action": "mixer.set_volume", "id": 2, "gain": 0.5})).unwrap();
    // A show begun and left leaves the listening as it was.
    engine.enter_show().unwrap();
    engine.leave_show().unwrap();
    assert!(engine.show_mode.jobs().is_paused());
    engine.listening_now(false);
    assert!(!engine.show_mode.jobs().is_paused());
}

/// `json` as an agent's request is done: held, or run as an agent's.
fn as_agent(engine: &Engine, json: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let call: action_call::Value = serde_json::from_value(json).unwrap();
    let request = actions::Request::from_value(call)?;
    let name = request.action.name().to_string();
    if !request.action.entry().leaves_the_sound()
        && let Some(why) = engine.held_from_agents(&name, Some(&request.action))
    {
        return Err(why);
    }
    engine.run_for_agent(None, request, |request| engine.run(request))
}

fn is_held(answer: &Result<Option<serde_json::Value>, actions::Refusal>) -> bool {
    matches!(answer, Err(actions::Refusal::Action(actions::ActionError::SomebodyListens { .. })))
}

#[test]
fn an_agent_ends_only_a_listening_an_agent_began() {
    let (engine, _root) = playing(None, false);
    let (start, stop) = (
        json!({"action": "show_mode.start_listening"}),
        json!({"action": "show_mode.stop_listening"}),
    );
    // The owner's, from the window or by name: an agent's "start" doesn't
    // make it the agent's.
    for by_name_too in [false, true] {
        if by_name_too {
            by_name(&engine, start.clone()).unwrap();
        } else {
            engine.listening_now(true);
        }
        as_agent(&engine, start.clone()).unwrap();
        let refused = as_agent(&engine, stop.clone());
        assert!(is_held(&refused), "{refused:?}");
        let said = refused.unwrap_err().to_string();
        assert!(said.contains("the owner switches that off"), "{said}");
        assert!(now(&engine).listening.is_some_and(|listening| !listening.by_agent));
        by_name(&engine, stop.clone()).unwrap();
        assert_eq!(now(&engine).listening, None);
    }

    // An agent's own, until the owner says that they listen too.
    as_agent(&engine, start.clone()).unwrap();
    assert!(now(&engine).listening.unwrap().by_agent);
    as_agent(&engine, stop.clone()).unwrap();
    assert_eq!(now(&engine).listening, None);
    as_agent(&engine, start).unwrap();
    engine.listening_now(true);
    assert!(is_held(&as_agent(&engine, stop)));
    engine.listening_now(false);
}

#[test]
fn while_somebody_listens_an_agent_cancels_only_what_an_agent_began() {
    use jobs::Jobs as _;
    let (engine, root) = playing(None, false);
    set_ready(&engine);
    engine.listening_now(true);
    let bounce = |folder: &str| json!({"action": "listen.start_bounce", "tail_ms": 0, "folder": root.path().join(folder)});
    let render = json!({"action": "listen.start_render", "request": {}});
    let cancel_job = |id: &serde_json::Value| json!({"action": "jobs.cancel_job", "id": id});
    let cancel_render = |id: &serde_json::Value| json!({"action": "listen.cancel_render", "id": id});

    // Exports wait for the listening: the owner's stays, whoever asks by
    // whichever name.
    let owners = by_name(&engine, bounce("Owner")).unwrap().unwrap()["job"].clone();
    assert!(owners.is_u64(), "{owners}");
    assert!(is_held(&as_agent(&engine, cancel_job(&owners))));
    assert!(engine.jobs.list().iter().any(|job| json!(job.id) == owners), "it's waiting still");
    by_name(&engine, cancel_job(&owners)).unwrap();
    engine.bounces.wait();

    let agents = as_agent(&engine, bounce("Agent")).unwrap().unwrap()["job"].clone();
    as_agent(&engine, cancel_job(&agents)).unwrap();
    engine.bounces.wait();

    let owners = by_name(&engine, render.clone()).unwrap().unwrap()["id"].clone();
    assert!(is_held(&as_agent(&engine, cancel_render(&owners))));
    assert_eq!(by_name(&engine, cancel_render(&owners)).unwrap(), Some(json!(true)));
    let phase = |id: &serde_json::Value| {
        let report = by_name(&engine, json!({"action": "listen.read_render", "id": id}));
        report.unwrap().unwrap()["phase"]["phase"].clone()
    };
    let stopped = |id: &serde_json::Value| {
        while phase(id) == "running" {
            std::thread::yield_now();
        }
        assert_eq!(phase(id), "cancelled");
    };
    stopped(&owners);
    let agents = as_agent(&engine, render).unwrap().unwrap()["id"].clone();
    assert_eq!(as_agent(&engine, cancel_render(&agents)).unwrap(), Some(json!(true)));
    stopped(&agents);

    // Nobody listening, an agent cancels anything, as before.
    engine.listening_now(false);
    let job = engine.jobs.start("Rendering".into(), 2, true);
    as_agent(&engine, cancel_job(&json!(job))).unwrap();
}
