//! The relay: devices dial in and register, agents dial in and reach
//! them; a request goes only to a device of the **same user** (the
//! subject its bearer resolves to), never anyone else's. An unknown id and
//! another user's id answer the same `not_found`.
//!
//! The relay checks a device's consent too ([`crate::gate`], from the
//! effect the request names); the device checks again from what it knows.
//! Each request routed is one line in the audit log: when, user, agent,
//! device, the op or request kind, its effect, the outcome and how long it
//! took. Never its arguments or answer, which can carry content.

use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::{Access, Device, MAX_FRAME, Register, effect_of, fault, gate, now};

/// Who a bearer is: the fts-auth subject, or why not.
pub trait Verifier: Send + Sync {
    fn user_of(&self, token: &str) -> Result<String, String>;
}

/// Bearers known ahead: a relay on the tailnet or in a test. Each line of
/// its file is `<user> <token>`; the file must be its owner's alone.
#[derive(Default)]
pub struct Tokens(HashMap<String, String>);

impl Tokens {
    pub fn new<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Tokens {
        Tokens(pairs.into_iter().map(|(user, token)| (token.to_owned(), user.to_owned())).collect())
    }

    pub fn read(path: &Path) -> Result<Tokens, String> {
        private(path)?;
        let text = std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
        Ok(Tokens(
            text.lines()
                .filter_map(|line| line.trim().split_once(char::is_whitespace))
                .filter(|(user, _)| !user.starts_with('#'))
                .map(|(user, token)| (token.trim().to_owned(), user.to_owned()))
                .collect(),
        ))
    }
}

impl Verifier for Tokens {
    fn user_of(&self, token: &str) -> Result<String, String> {
        self.0.get(token).cloned().ok_or_else(|| "not a bearer this relay knows".to_owned())
    }
}

/// Refused unless `path` is readable by its owner alone.
pub fn private(path: &Path) -> Result<(), String> {
    crate::private_file(path)
}

/// How a relay runs.
pub struct Config {
    pub verifier: Arc<dyn Verifier>,
    /// Origins a browser may connect from (`https://ignition.fasttrackstudio.app`);
    /// `None`: any. A connection with no `Origin` (not a browser) is let in.
    pub origins: Option<Vec<String>>,
    /// Where the audit lines go (appended).
    pub audit: Option<PathBuf>,
    /// How long a device may take to answer.
    pub answer_within: Duration,
    /// How long a device gone offline is still listed.
    pub keep_seen: Duration,
}

impl Config {
    pub fn new(verifier: Arc<dyn Verifier>) -> Config {
        Config { verifier, origins: None, audit: None, answer_within: Duration::from_secs(30), keep_seen: Duration::from_secs(24 * 3600) }
    }
}

struct Entry {
    device: Device,
    tx: Option<mpsc::UnboundedSender<String>>,
    pending: HashMap<u64, oneshot::Sender<Value>>,
    /// Which connection registered it last.
    session: u64,
}

#[derive(Default)]
struct State {
    users: HashMap<String, HashMap<String, Entry>>,
}

struct Relay {
    config: Config,
    state: Mutex<State>,
    next: AtomicU64,
    audit: Mutex<Option<std::fs::File>>,
}

impl Relay {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn audit(&self, line: Value) {
        let mut audit = self.audit.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(file) = audit.as_mut() {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// A relay running on a thread of its own; dropped, it stops.
pub struct Running {
    pub addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The relay on `listen` (`127.0.0.1:0` for any port), on a thread and a
/// runtime of its own.
pub fn spawn(listen: &str, config: Config) -> Result<Running, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|why| why.to_string())?;
    let listener = runtime.block_on(TcpListener::bind(listen)).map_err(|why| format!("{listen}: {why}"))?;
    let addr = listener.local_addr().map_err(|why| why.to_string())?;
    let (stop, stopped) = oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("device relay".into())
        .spawn(move || {
            runtime.block_on(async move {
                tokio::select! {
                    () = serve(listener, config) => {}
                    _ = stopped => {}
                }
            });
            runtime.shutdown_timeout(Duration::from_secs(1));
        })
        .map_err(|why| why.to_string())?;
    Ok(Running { addr, stop: Some(stop), thread: Some(thread) })
}

/// Serve the relay on `listener` until the task is dropped.
pub async fn serve(listener: TcpListener, config: Config) {
    let audit = config.audit.as_ref().and_then(|path| std::fs::OpenOptions::new().create(true).append(true).open(path).ok());
    let relay = Arc::new(Relay { config, state: Mutex::new(State::default()), next: AtomicU64::new(1), audit: Mutex::new(audit) });
    loop {
        let Ok((stream, _)) = listener.accept().await else { continue };
        let _ = stream.set_nodelay(true);
        tokio::spawn(connection(stream, relay.clone()));
    }
}

fn allowed_origin(origins: &Option<Vec<String>>, request: &Request) -> bool {
    match (origins, request.headers().get("origin").and_then(|origin| origin.to_str().ok())) {
        (Some(list), Some(origin)) => list.iter().any(|allowed| allowed == origin),
        _ => true,
    }
}

async fn connection(stream: TcpStream, relay: Arc<Relay>) {
    let origins = relay.config.origins.clone();
    #[allow(clippy::result_large_err, reason = "the type tungstenite's handshake callback answers")]
    let check = move |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        if allowed_origin(&origins, request) {
            Ok(response)
        } else {
            let mut refused = ErrorResponse::new(Some("this origin may not reach the relay".into()));
            *refused.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
            Err(refused)
        }
    };
    let config = WebSocketConfig::default().max_message_size(Some(MAX_FRAME)).max_frame_size(Some(MAX_FRAME));
    let Ok(socket) = tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(config)).await else { return };
    let (mut sink, mut source) = socket.split();
    // The first frame, within 5 s: who this is.
    let first = match tokio::time::timeout(Duration::from_secs(5), source.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<Value>(&text).unwrap_or(Value::Null),
        _ => return,
    };
    let token = first["device"]["token"].as_str().or(first["agent"]["token"].as_str()).unwrap_or_default().to_owned();
    let verifier = relay.config.verifier.clone();
    let user = match tokio::task::spawn_blocking(move || verifier.user_of(&token)).await {
        Ok(Ok(user)) => user,
        Ok(Err(why)) => {
            let _ = sink.send(Message::text(json!({ "refused": format!("not signed in: {why}") }).to_string())).await;
            return;
        }
        Err(_) => return,
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::text(text)).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    if first.get("device").is_some() {
        device(&relay, &user, &first, tx, &mut source).await;
    } else if first.get("agent").is_some() {
        agent(&relay, &user, &first, tx, &mut source).await;
    } else {
        let _ = tx.send(json!({ "refused": "the first frame is {device: …} or {agent: …}" }).to_string());
        drop(tx);
    }
    let _ = writer.await;
}

type Source = futures_util::stream::SplitStream<tokio_tungstenite::WebSocketStream<TcpStream>>;

async fn device(relay: &Arc<Relay>, user: &str, first: &Value, tx: mpsc::UnboundedSender<String>, source: &mut Source) {
    let mut registered: Register = match serde_json::from_value(first["device"].clone()) {
        Ok(registered) => registered,
        Err(why) => {
            let _ = tx.send(json!({ "refused": format!("a device that doesn't read: {why}") }).to_string());
            return;
        }
    };
    if registered.device.access == Access::Off {
        let _ = tx.send(json!({ "refused": "a device whose access is off doesn't link" }).to_string());
        return;
    }
    let session = relay.next.fetch_add(1, Ordering::Relaxed);
    let id = registered.device.id.clone();
    registered.device.online = true;
    registered.device.seen = now();
    {
        let mut state = relay.state();
        let devices = state.users.entry(user.to_owned()).or_default();
        // The same device linking again: its old link's waiting requests end.
        devices.insert(id.clone(), Entry { device: registered.device, tx: Some(tx.clone()), pending: HashMap::new(), session });
    }
    let _ = tx.send(json!({ "registered": { "id": id, "user": user } }).to_string());
    while let Some(Ok(message)) = source.next().await {
        let Message::Text(text) = message else { continue };
        let Ok(frame) = serde_json::from_str::<Value>(&text) else { continue };
        let mut state = relay.state();
        let Some(entry) = state.users.get_mut(user).and_then(|devices| devices.get_mut(&id)).filter(|entry| entry.session == session) else { break };
        entry.device.seen = now();
        if let Some(open) = frame.get("open") {
            entry.device.open = open.clone();
        } else if let Some(n) = frame["id"].as_u64()
            && let Some(waiting) = entry.pending.remove(&n)
        {
            let _ = waiting.send(frame);
        }
    }
    let mut state = relay.state();
    if let Some(entry) = state.users.get_mut(user).and_then(|devices| devices.get_mut(&id)).filter(|entry| entry.session == session) {
        entry.tx = None;
        entry.device.online = false;
        entry.device.seen = now();
        entry.pending.clear();
    }
}

async fn agent(relay: &Arc<Relay>, user: &str, first: &Value, tx: mpsc::UnboundedSender<String>, source: &mut Source) {
    let name = first["agent"]["name"].as_str().unwrap_or("an agent").to_owned();
    let _ = tx.send(json!({ "welcome": { "user": user } }).to_string());
    while let Some(Ok(message)) = source.next().await {
        let Message::Text(text) = message else { continue };
        let frame = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
        let (relay, user, name, tx) = (relay.clone(), user.to_owned(), name.clone(), tx.clone());
        tokio::spawn(async move {
            let answer = handle(&relay, &user, &name, frame).await;
            let _ = tx.send(answer.to_string());
        });
    }
}

async fn handle(relay: &Relay, user: &str, agent: &str, frame: Value) -> Value {
    let id = frame["id"].clone();
    if frame.get("devices").is_some() {
        let keep = relay.config.keep_seen.as_secs();
        let mut state = relay.state();
        let devices = state.users.entry(user.to_owned()).or_default();
        devices.retain(|_, entry| entry.device.online || now().saturating_sub(entry.device.seen) < keep);
        let mut listed: Vec<Device> = devices.values().map(|entry| entry.device.clone()).collect();
        listed.sort_by(|a, b| b.online.cmp(&a.online).then(a.name.cmp(&b.name)));
        return json!({ "id": id, "ok": listed });
    }
    let (Some(to), Some(request)) = (frame["to"].as_str(), frame.get("request")) else {
        return json!({ "id": id, "fault": fault("bad_call", "a frame is {devices: {}} or {to, request}") });
    };
    let started = Instant::now();
    let effect = effect_of(request).to_owned();
    let what = request["op"]["name"].as_str().map(str::to_owned).or_else(|| request.as_object().and_then(|fields| fields.keys().next().cloned())).unwrap_or_default();
    let outcome = route(relay, user, to, request, &effect, &what).await;
    let answered = match outcome {
        Ok(mut reply) => {
            reply["id"] = id;
            reply
        }
        Err(fault) => json!({ "id": id, "fault": fault }),
    };
    let result = if answered.get("ok").is_some() { "ok".to_owned() } else { answered["fault"]["class"].as_str().unwrap_or("failed").to_owned() };
    relay.audit(json!({ "at": now(), "user": user, "agent": agent, "device": to, "what": what, "effect": effect, "outcome": result, "ms": started.elapsed().as_millis() as u64 }));
    answered
}

async fn route(relay: &Relay, user: &str, to: &str, request: &Value, effect: &str, what: &str) -> Result<Value, Value> {
    let n = relay.next.fetch_add(1, Ordering::Relaxed);
    let waiting = {
        let mut state = relay.state();
        let Some(entry) = state.users.get_mut(user).and_then(|devices| devices.get_mut(to)) else {
            return Err(fault("not_found", format!("no device {to} (studio.devices lists them)")));
        };
        if let Some(refused) = gate(entry.device.access, effect, what) {
            return Err(refused);
        }
        let Some(tx) = entry.tx.clone() else {
            let mut offline = fault("unavailable", format!("{} is offline (last heard from {} s ago)", entry.device.name, now().saturating_sub(entry.device.seen)));
            offline["retry"] = json!({ "when": "later", "after_ms": 5000 });
            return Err(offline);
        };
        let (answered, waiting) = oneshot::channel();
        entry.pending.insert(n, answered);
        let mut sent = request.clone();
        sent["id"] = json!(n);
        if tx.send(sent.to_string()).is_err() {
            entry.pending.remove(&n);
            return Err(fault("unavailable", format!("{} went offline", entry.device.name)));
        }
        waiting
    };
    match tokio::time::timeout(relay.config.answer_within, waiting).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(_)) => Err(fault("unavailable", format!("{to} went offline before it answered"))),
        Err(_) => {
            if let Some(entry) = relay.state().users.get_mut(user).and_then(|devices| devices.get_mut(to)) {
                entry.pending.remove(&n);
            }
            Err(fault("unavailable", format!("{to} didn't answer within {} s", relay.config.answer_within.as_secs())))
        }
    }
}

/// A relay for one owner's devices on a network of their own (a venue's
/// LAN, no internet): every device and agent bringing `token` is that
/// owner, nobody else is let in. The relay an app hosts itself (Signal on
/// the stage computer, `--hub`).
///
/// # Errors
/// An empty token, or the port won't open.
pub fn hub(listen: &str, token: &str) -> Result<Running, String> {
    if token.trim().is_empty() {
        return Err("a hub needs a pass to let devices in".to_owned());
    }
    spawn(listen, Config::new(Arc::new(Tokens::new([("owner", token.trim())]))))
}
