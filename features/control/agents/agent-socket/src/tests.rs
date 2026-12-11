use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    sync::{Arc, Mutex},
};

use action_surface::Runner;
use actions::{Action, Refusal, Request};
use serde_json::{Value, json};

use crate::{Card, Client, Host, Look, Which, find, running, serve};

/// Keeps what it was asked and answers like a window would.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<(Option<usize>, String, session::Author)>>,
}

impl Host for Fake {
    fn run(&self, window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        let name = request.action.name().to_string();
        self.asked.lock().unwrap().push((window, name.clone(), request.by));
        match &request.action {
            Action::Mixer(_) => Err(Refusal::Mixer(mixer::MixerError::NoSuchTrack { id: track::TrackId(4) })),
            Action::Item(item) => Ok(Some(serde_json::to_value(item).unwrap())),
            _ => Ok(Some(json!({ "ran": name }))),
        }
    }
    fn run_on(&self, song: &str, request: Request) -> Result<Option<Value>, Refusal> {
        Ok(Some(json!({ "ran": request.action.name().to_string(), "on": song })))
    }
    fn windows(&self) -> Value {
        json!([{ "window": 0, "name": "You", "screenset": "Session" }])
    }
    fn look(&self, window: Option<usize>, look: Look) -> Result<Value, String> {
        Ok(json!({ "window": window, "anchor": look.anchor, "picture": look.picture }))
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
    assert!(!format!("{:?}", Card::read(&card).unwrap()).contains("pass"), "a card's Debug leaves the pass out");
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
    let played = client.run(Request { by: session::Author::LOCAL, action: Action::from_value(serde_json::from_value(json!({ "action": "transport.play" })).unwrap()).unwrap() });
    assert_eq!(played.unwrap(), Some(json!({ "ran": "transport.play" })));
    let refused = client.run(Request { by: session::Author::LOCAL, action: Action::from_value(serde_json::from_value(json!({ "action": "mixer.set_mute", "id": 4, "muted": true })).unwrap()).unwrap() });
    assert!(matches!(refused, Err(Refusal::Mixer(_))), "{refused:?}");
    client.use_window(Some(0));
    // An action with a field called `by` of its own crosses whole.
    let slip = Action::from_value(serde_json::from_value(json!({ "action": "item.slip_item", "id": 1, "by": 0.5 })).unwrap()).unwrap();
    let answer = client.run(Request { by: session::Author::LOCAL, action: slip }).unwrap().unwrap();
    assert_eq!(answer["by"], 0.5);
    let asked = host.asked.lock().unwrap().clone();
    assert_eq!(asked.last().map(|(window, name, _)| (*window, name.clone())), Some((Some(0), "item.slip_item".to_owned())));
    assert_eq!(client.look(Look { anchor: Some("[data-anchor=mixer]".into()), ..Look::default() }).unwrap(), json!({ "window": 0, "anchor": "[data-anchor=mixer]", "picture": true }));
    assert_eq!(client.windows().unwrap()[0]["screenset"], "Session");
}

#[test]
fn the_action_surface_over_a_client_is_the_whole_table() {
    let (dir, _host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let surface = action_surface::ActionSurface::new(client, session::Author::LOCAL);
    use architect_surface::Surface;
    assert_eq!(surface.ops().len(), actions::CATALOG.len());
    assert!(surface.ops().iter().all(|op| op.is_available()), "a window is there: its own actions are too");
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
    for name in [format!("control-{gone}.sock"), format!("control-{gone}.json"), format!("control-{}.json", std::process::id()), "control-x.sock".into(), "session-1-0.sock".into()] {
        std::fs::write(dir.path().join(&name), b"").unwrap();
    }
    assert_eq!(crate::clear_dead(dir.path()), 2);
    let mut left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, [format!("control-{}.json", std::process::id()), "control-x.sock".into(), "session-1-0.sock".to_owned()]);
}

#[test]
fn a_client_pointed_at_a_song_runs_there_until_pointed_back() {
    let (dir, host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    let play = || Request { by: session::Author::LOCAL, action: Action::from_value(serde_json::from_value(json!({ "action": "transport.play" })).unwrap()).unwrap() };
    assert_eq!(client.use_song(Some("She's American".into())), None);
    assert_eq!(client.run(play()).unwrap(), Some(json!({ "ran": "transport.play", "on": "She's American" })));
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
    let card = Card { app: "Studio".into(), pid: 1, socket: socket.clone(), folder: None, started: u64::MAX, pass: "p".into() };
    std::fs::write(Card::path_for(&socket), serde_json::to_vec(&card).unwrap()).unwrap();
    std::fs::set_permissions(Card::path_for(&socket), std::fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(find(dir.path(), &Which::Newest).unwrap().app, "Studio", "the newest is the Studio");
    let found = find(dir.path(), &Which::NewestOf("Ignition".into())).unwrap();
    assert_eq!((found.app.as_str(), found.socket.as_path()), ("Ignition", ignition.socket()));
    let none = find(dir.path(), &Which::NewestOf("Session".into())).unwrap_err();
    assert!(none.contains("no Session is running") && none.contains("Studio (process 1") && none.contains("session mcp --start"), "{none}");
}

#[test]
fn the_effect_library_is_the_apps_whatever_song_calls_are_pointed_at() {
    let (dir, host, _serving) = serving();
    let client = Client::connect(&find(dir.path(), &Which::Newest).unwrap()).unwrap();
    client.use_song(Some("For You".into()));
    let list = Request { by: session::Author::LOCAL, action: Action::from_value(serde_json::from_value(json!({ "action": "effect_library.list_effect_files" })).unwrap()).unwrap() };
    assert_eq!(client.run(list).unwrap(), Some(json!({ "ran": "effect_library.list_effect_files" })), "run by the app, not on the song");
    assert_eq!(host.asked.lock().unwrap().len(), 1);
    let play = Request { by: session::Author::LOCAL, action: Action::from_value(serde_json::from_value(json!({ "action": "transport.play" })).unwrap()).unwrap() };
    assert_eq!(client.run(play).unwrap(), Some(json!({ "ran": "transport.play", "on": "For You" })), "the rest still on the song");
}
