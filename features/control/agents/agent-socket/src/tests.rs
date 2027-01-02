use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    sync::{Arc, Mutex},
};

use action_surface::Runner;
use actions::{Action, ActionError, Refusal, Request};
use serde_json::{Value, json};

use crate::{ANSWER_WITHIN, Agent, Card, Client, Host, Look, Passes, PointStep, Pointing, Which, find, running, serve, waits_for};

/// Keeps what it was asked and answers like a window would.
#[derive(Default)]
struct Fake {
    /// What a window was asked.
    asked: Mutex<Vec<(Option<usize>, String, session::Author)>>,
    /// Every action, a window's or another song's, in order.
    ran: Mutex<Vec<String>>,
    passes: Arc<Passes>,
    /// Who acted, each time that changed.
    acted: Arc<Mutex<Vec<String>>>,
}

/// A window as one agent reaches it: says who did each action.
struct Acting {
    agent: Agent,
    acted: Arc<Mutex<Vec<String>>>,
}

impl Host for Acting {
    fn run(&self, _: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        self.acted
            .lock()
            .unwrap()
            .push(format!("{}: {}", self.agent.name, request.action.name()));
        Ok(None)
    }
    fn windows(&self) -> Value {
        json!([])
    }
    fn look(&self, _: Option<usize>, _: Look) -> Result<Value, String> {
        Ok(json!({ "looked": &*self.agent.name }))
    }
}

impl Host for Fake {
    fn passes(&self) -> Option<Arc<Passes>> {
        Some(self.passes.clone())
    }
    fn acting(&self, agent: &Agent) -> Option<Box<dyn Host>> {
        Some(Box::new(Acting {
            agent: agent.clone(),
            acted: self.acted.clone(),
        }))
    }
    fn run(&self, window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        let name = request.action.name().to_string();
        self.ran.lock().unwrap().push(name.clone());
        self.asked.lock().unwrap().push((window, name.clone(), request.by));
        match &request.action {
            Action::Mixer(_) => Err(Refusal::Mixer(mixer::MixerError::NoSuchTrack { id: track::TrackId(4) })),
            // A chain's own refusal, inside the effects'.
            Action::Effects(_) => {
                Err(serde_json::from_value(json!({ "contract": "effects", "error": "no_such_layer", "layer": "Nope" })).unwrap())
            }
            Action::Item(item) => Ok(Some(serde_json::to_value(item).unwrap())),
            _ => Ok(Some(json!({ "ran": name }))),
        }
    }
    fn run_on(&self, song: &str, request: Request) -> Result<Option<Value>, Refusal> {
        let name = request.action.name().to_string();
        self.ran.lock().unwrap().push(name.clone());
        Ok(Some(json!({ "ran": name, "on": song })))
    }
    fn windows(&self) -> Value {
        json!([{ "window": 0, "name": "You", "screenset": "Session" }])
    }
    fn look(&self, window: Option<usize>, look: Look) -> Result<Value, String> {
        Ok(json!({ "window": window, "anchor": look.anchor, "picture": look.picture }))
    }
    fn point(&self, window: Option<usize>, pointing: Pointing) -> Result<Value, String> {
        Ok(json!({ "window": window, "steps": pointing.steps.len(), "held": pointing.held }))
    }
}

fn serving() -> (tempfile::TempDir, Arc<Fake>, crate::Serving) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let host = Arc::new(Fake::default());
    let serving = serve(host.clone(), "Studio", dir.path(), Some(std::path::Path::new("/songs/Song"))).unwrap();
    (dir, host, serving)
}

#[test]
fn the_socket_and_its_card_are_this_users_alone_and_go_when_serving_stops() {
    let (dir, _, serving) = serving();
    let socket = serving.socket().to_owned();
    let card = Card::path_for(&socket);
    assert_eq!(std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&card).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(
        !format!("{:?}", Card::read(&card).unwrap()).contains("pass"),
        "a card's Debug leaves the pass out"
    );
    assert_eq!(running(dir.path()).len(), 1);
    drop(serving);
    assert!(!socket.exists() && !card.exists());
    assert!(find(dir.path(), &Which::Newest).unwrap_err().contains("no Studio is running"));
}

#[test]
fn a_client_without_the_pass_is_refused_before_anything_runs() {
    let (_dir, host, serving) = serving();
    let mut stream = UnixStream::connect(serving.socket()).unwrap();
    writeln!(stream, "{}", json!({ "hello": { "pass": "guess" } })).unwrap();
    // The socket may be closed already (refused): the write may fail, and that's the point.
    let _ = writeln!(stream, "{}", json!({ "id": 1, "run": { "action": "transport.play" } }));
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    assert!(line.contains("refused"), "{line}");
    assert!(host.asked.lock().unwrap().is_empty());
}

#[test]
fn a_client_found_by_its_session_runs_actions_and_gets_answers_and_refusals_back() {
    let (dir, host, _serving) = serving();
    let card = find(dir.path(), &Which::Session("/songs/Song".into())).unwrap();
    let client = Client::connect(&card).unwrap();
    assert_eq!(client.hello()["app"], "Studio");
    assert!(client.has_window());
    let played = client.run(Request {
        by: session::Author::LOCAL,
        action: Action::from_value(serde_json::from_value(json!({ "action": "transport.play" })).unwrap()).unwrap(),
    });
    assert_eq!(played.unwrap(), Some(json!({ "ran": "transport.play" })));
    let refused = client.run(Request {
        by: session::Author::LOCAL,
        action: Action::from_value(serde_json::from_value(json!({ "action": "mixer.set_mute", "id": 4, "muted": true })).unwrap()).unwrap(),
    });
    assert!(matches!(refused, Err(Refusal::Mixer(_))), "{refused:?}");
    // One contract's refusal inside another's crosses as its words, not as one that doesn't read.
    let effects = json!({ "action": "effects.bypass_chain", "owner": "master", "bypass": true });
    let refused = client
        .run(Request {
            by: session::Author::LOCAL,
            action: Action::from_value(serde_json::from_value(effects).unwrap()).unwrap(),
        })
        .unwrap_err();
    assert!(matches!(refused, Refusal::Effects(_)), "{refused:?}");
    assert_eq!(refused.to_string(), "there's no layer Nope");
    client.use_window(Some(0));
    // An action with a field called `by` of its own crosses whole.
    let slip = Action::from_value(serde_json::from_value(json!({ "action": "item.slip_item", "id": 1, "by": 0.5 })).unwrap()).unwrap();
    let answer = client
        .run(Request {
            by: session::Author::LOCAL,
            action: slip,
        })
        .unwrap()
        .unwrap();
    assert_eq!(answer["by"], 0.5);
    let asked = host.asked.lock().unwrap().clone();
    assert_eq!(
        asked.last().map(|(window, name, _)| (*window, name.clone())),
        Some((Some(0), "item.slip_item".to_owned()))
    );
    assert_eq!(
        client
            .look(Look {
                anchor: Some("[data-anchor=mixer]".into()),
                ..Look::default()
            })
            .unwrap(),
        json!({ "window": 0, "anchor": "[data-anchor=mixer]", "picture": true })
    );
    assert_eq!(client.windows().unwrap()[0]["screenset"], "Session");
}

#[test]
fn the_action_surface_over_a_client_is_the_whole_table() {
    let (dir, _host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let surface = action_surface::ActionSurface::new(client, session::Author::LOCAL);
    use architect_surface::Surface;
    assert_eq!(surface.ops().len(), actions::CATALOG.len());
    assert!(
        surface.ops().iter().all(|op| op.is_available()),
        "a window is there: its own actions are too"
    );
    assert_eq!(surface.call("play", json!({})).unwrap(), json!({ "ran": "transport.play" }));
    let fault = surface.call("mixer.set_mute", json!({ "id": 4, "muted": true })).unwrap_err();
    assert_eq!(fault.detail["error"], "no_such_track");
}

#[test]
fn files_left_by_a_process_that_is_gone_are_cleared_and_others_left() {
    let dir = tempfile::tempdir().unwrap();
    // A pid no process has (above the system's highest), and this one's.
    let gone = 4_194_000 + std::process::id() % 1000;
    assert!(!crate::alive(gone), "{gone} isn't running");
    for name in [
        format!("control-{gone}.sock"),
        format!("control-{gone}.json"),
        format!("control-{}.json", std::process::id()),
        "control-x.sock".into(),
        "session-1-0.sock".into(),
    ] {
        std::fs::write(dir.path().join(&name), b"").unwrap();
    }
    assert_eq!(crate::clear_dead(dir.path()), 2);
    let mut left: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            format!("control-{}.json", std::process::id()),
            "control-x.sock".into(),
            "session-1-0.sock".to_owned()
        ]
    );
}

#[test]
fn a_client_pointed_at_a_song_runs_there_until_pointed_back() {
    let (dir, host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let play = || Request {
        by: session::Author::LOCAL,
        action: Action::from_value(serde_json::from_value(json!({ "action": "transport.play" })).unwrap()).unwrap(),
    };
    assert_eq!(client.use_song(Some("She's American".into())), None);
    assert_eq!(
        client.run(play()).unwrap(),
        Some(json!({ "ran": "transport.play", "on": "She's American" }))
    );
    assert!(host.asked.lock().unwrap().is_empty(), "never a window's");
    assert_eq!(client.use_song(None), Some("She's American".into()));
    assert_eq!(client.run(play()).unwrap(), Some(json!({ "ran": "transport.play" })));
}

#[test]
fn the_newest_of_one_app_is_found_past_a_newer_app_of_another() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let ignition = serve(Arc::new(Fake::default()), "Ignition", dir.path(), None).unwrap();
    // A Studio started after it on the same machine (Voyager runs both):
    // a socket of its own that answers, and its card.
    let socket = dir.path().join("control-1.sock");
    let _listening = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let card = Card {
        app: "Studio".into(),
        pid: 1,
        socket: socket.clone(),
        folder: None,
        started: u64::MAX,
        pass: "p".into(),
        agent: None,
    };
    std::fs::write(Card::path_for(&socket), serde_json::to_vec(&card).unwrap()).unwrap();
    std::fs::set_permissions(Card::path_for(&socket), std::fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(find(dir.path(), &Which::Newest).unwrap().app, "Studio", "the newest is the Studio");
    let found = find(dir.path(), &Which::NewestOf("Ignition".into())).unwrap();
    assert_eq!((found.app.as_str(), found.socket.as_path()), ("Ignition", ignition.socket()));
    let none = find(dir.path(), &Which::NewestOf("Session".into())).unwrap_err();
    assert!(
        none.contains("no Session is running") && none.contains("Studio (process 1") && none.contains("session mcp --start"),
        "{none}"
    );
}

#[test]
fn the_effect_library_is_the_apps_whatever_song_calls_are_pointed_at() {
    let (dir, host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    client.use_song(Some("For You".into()));
    let list = Request {
        by: session::Author::LOCAL,
        action: Action::from_value(serde_json::from_value(json!({ "action": "effect_library.list_effect_files" })).unwrap()).unwrap(),
    };
    assert_eq!(
        client.run(list).unwrap(),
        Some(json!({ "ran": "effect_library.list_effect_files" })),
        "run by the app, not on the song"
    );
    assert_eq!(host.asked.lock().unwrap().len(), 1);
    let play = Request {
        by: session::Author::LOCAL,
        action: Action::from_value(serde_json::from_value(json!({ "action": "transport.play" })).unwrap()).unwrap(),
    };
    assert_eq!(
        client.run(play).unwrap(),
        Some(json!({ "ran": "transport.play", "on": "For You" })),
        "the rest still on the song"
    );
}

fn args(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

#[test]
fn a_point_goes_to_the_window_named_and_answers_what_it_did() {
    let (dir, _host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    client.use_window(Some(1));
    let pointing = Pointing::from_args(&args("--held ctrl --drag t=1,track=2 t=3,track=2")).unwrap();
    assert_eq!(
        client.point(&pointing).unwrap(),
        json!({ "window": 1, "steps": 3, "held": ["ctrl"] })
    );
}

#[test]
fn a_command_lines_pointer_steps_are_in_its_order_each_flag_changing_the_step_before() {
    let pointing = Pointing::from_args(&args("--held shift,Ctrl --press item:110 --clicks 2 --move t=12,track=5 --steps 20 --ms 300 --release --wheel -1,0.5 --over 640,380 --wait 50 --window 0")).unwrap();
    assert_eq!(pointing.held, ["shift", "ctrl"]);
    assert_eq!(
        pointing.steps,
        [
            PointStep::Press {
                at: "item:110".into(),
                button: None,
                clicks: 2
            },
            PointStep::Move {
                to: "t=12,track=5".into(),
                steps: Some(20),
                ms: 300
            },
            PointStep::Release { at: None },
            PointStep::Wheel {
                at: Some("640,380".into()),
                lines: -1.0,
                across: 0.5
            },
            PointStep::Wait { ms: 50 },
        ]
    );
}

#[test]
fn a_drags_steps_and_ms_are_its_moves_and_a_release_may_say_where() {
    let pointing = Pointing::from_args(&args("--drag 10,10 200,10 --ms 400 --press 5,5 --button right --release 9,9")).unwrap();
    assert_eq!(
        pointing.steps[1],
        PointStep::Move {
            to: "200,10".into(),
            steps: None,
            ms: 400
        }
    );
    assert_eq!(
        pointing.steps[3],
        PointStep::Press {
            at: "5,5".into(),
            button: Some("right".into()),
            clicks: 1
        }
    );
    assert_eq!(pointing.steps[4], PointStep::Release { at: Some("9,9".into()) });
    assert_eq!(PointStep::moves(None, 400), 25, "a move a frame");
    assert_eq!(PointStep::moves(Some(0), 0), 1);
}

#[test]
fn a_pointer_command_line_that_doesnt_read_is_refused_with_the_usage() {
    assert!(Pointing::from_args(&args("--press")).unwrap_err().contains("needs a value"));
    assert!(
        Pointing::from_args(&args("--steps 4"))
            .unwrap_err()
            .contains("changes the step before")
    );
    assert!(
        Pointing::from_args(&args("--press 1,1 --steps 4"))
            .unwrap_err()
            .contains("follows the step it changes")
    );
    assert!(Pointing::from_args(&args("--fly 1,1")).unwrap_err().contains("--fly?"));
    assert!(Pointing::from_args(&[]).unwrap_err().contains("nothing to do"));
}

/// A client that goes with a history step open has it ended for it, where
/// it was opened; one that ended its own has nothing left to end.
#[test]
fn a_step_left_open_is_closed_when_its_client_leaves() {
    let (dir, host, _serving) = serving();
    let step = |name: &str, fields: Value| {
        let mut value = fields;
        value["action"] = json!(name);
        Request {
            by: session::Author::LOCAL,
            action: Action::from_value(serde_json::from_value(value).unwrap()).unwrap(),
        }
    };
    let ran = || host.ran.lock().unwrap().clone();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    client
        .run(step("project_history.begin_history_step", json!({ "name": "Agent: a" })))
        .unwrap();
    client
        .run(step("project_history.end_history_step", json!({ "name": "Agent: a" })))
        .unwrap();
    client
        .run(step("project_history.begin_history_step", json!({ "name": "Agent: b" })))
        .unwrap();
    // One in another song too, and one there begun and ended since: each its own.
    client.use_song(Some("Other".into()));
    client
        .run(step("project_history.begin_history_step", json!({ "name": "Agent: c" })))
        .unwrap();
    drop(client);
    // The server hears of it on its own thread: asked until it has.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while ran().len() < 6 && std::time::Instant::now() < until {
        std::thread::yield_now();
    }
    let (begin, end) = (
        "project_history.begin_history_step".to_owned(),
        "project_history.end_history_step".to_owned(),
    );
    assert_eq!(ran(), [begin.clone(), end.clone(), begin.clone(), begin, end.clone(), end]);
}

/// A whole song exported on a busy computer took more than two minutes: the
/// agent that asked was told Studio didn't answer, and the export was let go.
#[test]
fn an_export_is_waited_for_as_long_as_an_album_and_a_fader_is_not() {
    let run = |action: &str| waits_for(&json!({ "run": { "action": action }, "id": 1 }));
    for long in ["listen.render_mix", "mix_read.compare_mixes"] {
        assert_eq!(run(long), waits_for(&json!({ "deliver_album": {} })), "{long}");
        assert!(run(long) > Some(ANSWER_WITHIN));
    }
    assert_eq!(run("mixer.set_volume"), Some(ANSWER_WITHIN));
    assert_eq!(waits_for(&json!({ "windows": {} })), Some(ANSWER_WITHIN));
    assert_eq!(run("project_file.save_session"), None, "a save, as long as it takes");
}

fn run(client: &Client, action: Value) -> Result<Option<Value>, Refusal> {
    let action = Action::from_value(serde_json::from_value(action).unwrap()).unwrap();
    client.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// A client let in with the card of the pass `person` had made.
fn let_in_with(person: &Client, make: Value) -> Client {
    let made = person.ask(json!({ "passes": { "make": make } })).unwrap();
    let card = std::path::PathBuf::from(made["ok"]["card"].as_str().unwrap_or_else(|| panic!("{made}")));
    let mode = std::fs::metadata(&card).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "this user's alone");
    Client::connect(&Card::read(&card).unwrap()).unwrap()
}

#[test]
fn an_agent_let_in_by_a_pass_does_what_the_pass_says_under_its_name() {
    let (dir, host, _serving) = serving();
    let person = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let agent = let_in_with(&person, json!({ "agent": "Mix", "scope": "play" }));
    assert_eq!(running(dir.path()).len(), 1, "its card is nobody's Studio");

    // Whatever it calls itself, it's the one its pass was made for.
    agent.called(Some("Someone else".into()));
    run(&agent, json!({ "action": "transport.play" })).expect("it may play");
    assert_eq!(*host.acted.lock().unwrap(), ["Mix: transport.play"]);
    let refused = run(&agent, json!({ "action": "mixer.set_volume", "id": 1, "gain": 0.5 })).expect_err("it may not edit");
    assert_eq!(
        refused.to_string(),
        "mixer.set_volume: Mix's pass is to play, and this needs one to edit"
    );
    assert_eq!(agent.look(serde_json::from_value(json!({})).unwrap()).unwrap()["looked"], "Mix");
    let point = agent.ask(json!({ "point": { "steps": [] } })).unwrap();
    assert_eq!(point["error"], "Mix's pass is to play, and this needs one to edit");
    let more = agent
        .ask(json!({ "passes": { "make": { "agent": "Mix", "scope": "all" } } }))
        .unwrap();
    assert!(more["error"].is_string(), "{more}");
    assert_eq!(host.acted.lock().unwrap().len(), 1, "nothing refused was run");
}

#[test]
fn a_stopped_agents_next_call_is_refused_and_its_card_is_gone() {
    let (dir, host, _serving) = serving();
    let person = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let agent = let_in_with(&person, json!({ "agent": "Mix", "scope": "all", "lasts_s": 3600 }));
    run(&agent, json!({ "action": "transport.play" })).unwrap();
    person.ask(json!({ "passes": { "stop": "Mix" } })).unwrap();
    let refused = run(&agent, json!({ "action": "transport.play" })).expect_err("stopped");
    assert!(refused.to_string().contains("Mix was stopped"), "{refused}");
    let cards = std::fs::read_dir(dir.path()).unwrap().filter(|entry| {
        let name = entry.as_ref().unwrap().file_name();
        name.to_string_lossy().starts_with("agent-")
    });
    assert_eq!(cards.count(), 0);

    // With the app's own card too, by the name it's called; and a person's
    // command line, which has none, goes on.
    let named = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    named.called(Some("Mix".into()));
    assert!(run(&named, json!({ "action": "transport.play" })).is_err());
    run(&person, json!({ "action": "transport.play" })).expect("a person's own");
    host.passes.let_in("Mix");
    run(&named, json!({ "action": "transport.play" })).expect("let in again");
}

/// A host where somebody listens: edits are held, and what ran is kept.
#[derive(Default)]
struct Listened {
    ran: Mutex<Vec<String>>,
}

impl Host for Listened {
    fn held(&self, name: &str, action: Option<&actions::Action>) -> Option<Refusal> {
        // The one thing here an agent began.
        if name == "jobs.cancel_job" && format!("{action:?}").contains("JobId(7)") {
            return None;
        }
        Some(Refusal::Action(ActionError::SomebodyListens { name: name.to_owned() }))
    }
    fn run(&self, _: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        self.ran.lock().unwrap().push(request.action.name().to_string());
        Ok(None)
    }
    fn freeze(&self, _: Option<usize>, _: u64, _: Option<f64>) -> Result<Value, String> {
        self.ran.lock().unwrap().push("freeze".into());
        Ok(json!({}))
    }
    fn windows(&self) -> Value {
        json!([])
    }
    fn look(&self, _: Option<usize>, _: Look) -> Result<Value, String> {
        Ok(json!({ "looked": true }))
    }
}

#[test]
fn while_somebody_listens_an_agent_reads_and_its_edits_say_why_not() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let host = Arc::new(Listened::default());
    let _serving = serve(host.clone(), "Studio", dir.path(), None).unwrap();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    for allowed in [
        json!({ "action": "read.get_project" }),
        json!({ "action": "listen.measure_sections" }),
        // Of what an agent began, the app knows: it's shown the whole action.
        json!({ "action": "jobs.cancel_job", "id": 7 }),
        // Begun before, it may be ended.
        json!({ "action": "project_history.end_history_step", "name": "Balance" }),
    ] {
        run(&client, allowed.clone()).unwrap_or_else(|why| panic!("{allowed}: {why}"));
    }
    let before = host.ran.lock().unwrap().len();
    let refused = run(&client, json!({ "action": "track.rename_track", "id": 1, "name": "Other" })).unwrap_err();
    assert_eq!(
        refused,
        Refusal::Action(ActionError::SomebodyListens {
            name: "track.rename_track".into()
        })
    );
    let said = refused.to_string();
    assert!(
        said.contains("somebody is listening") && said.contains("the owner switches that off"),
        "{said}"
    );
    assert!(!said.contains("stop_listening"), "an agent isn't shown the way round it: {said}");
    for the_owners in [
        json!({ "action": "show_mode.stop_listening" }),
        json!({ "action": "jobs.cancel_job", "id": 8 }),
        json!({ "action": "listen.cancel_render", "id": 7 }),
    ] {
        let refused = run(&client, the_owners.clone()).expect_err("the owner's");
        assert!(
            matches!(refused, Refusal::Action(ActionError::SomebodyListens { .. })),
            "{the_owners}: {refused}"
        );
    }
    let frozen = client.ask(json!({ "freeze_track": 1, "tail": 0.0 })).unwrap();
    assert!(frozen["error"].as_str().unwrap().contains("freeze_track"), "{frozen}");
    assert_eq!(host.ran.lock().unwrap().len(), before, "nothing held was run");
    client.look(Look::default()).unwrap();
}

/// Every action there is, asked for over the socket: none that changes
/// anything gets to the app but the few named here, which change nothing
/// anybody hears. One added later is held until it's named too.
#[test]
fn while_somebody_listens_no_action_that_changes_anything_gets_through() {
    const MAY: &[&str] = &[
        "show_mode.start_listening",
        "project_file.save_session",
        "project_file.checkpoint_session",
        "project_history.end_history_step",
    ];
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let host = Arc::new(Listened::default());
    let _serving = serve(host.clone(), "Studio", dir.path(), None).unwrap();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let mut changing = 0;
    for entry in actions::CATALOG {
        let name = entry.name.to_string();
        if entry.effect == actions::Effect::Reads || MAY.contains(&name.as_str()) {
            continue;
        }
        changing += 1;
        let answer = client.ask(json!({ "run": { "action": name } })).unwrap();
        let held = Refusal::Action(ActionError::SomebodyListens { name: name.clone() });
        assert_eq!(answer["refused"], serde_json::to_value(held).unwrap(), "{name}");
    }
    assert!(changing > 900, "{changing} actions change something");
    assert!(host.ran.lock().unwrap().is_empty());
}
