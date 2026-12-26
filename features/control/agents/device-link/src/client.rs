//! An agent's side: a relay's devices listed ([`RelayClient::devices`]),
//! and one reached as a surface ([`RemoteSurface`]), so the MCP server
//! runs on it as it runs on the local app.

use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use architect_surface::{Class, Fault, Op, Retry, Surface};
use serde_json::{Value, json};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::Device;

/// How long an answer may take before the agent hears the device didn't
/// answer (the relay says so first, at its own limit).
pub const ANSWER_WITHIN: Duration = Duration::from_secs(60);

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// A connection to a relay, as an agent: reconnected once when it drops.
pub struct RelayClient {
    url: String,
    token: String,
    name: String,
    socket: Mutex<Option<(Socket, u64)>>,
}

impl std::fmt::Debug for RelayClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayClient")
            .field("url", &self.url)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Opens a WebSocket to `url` and sends `first`; answers the first reply.
pub(crate) fn dial(url: &str, first: &Value, within: Duration) -> Result<(Socket, Value), String> {
    let (mut socket, _) = tungstenite::connect(url).map_err(|why| format!("{url}: {why}"))?;
    set_timeout(&socket, Some(within));
    socket
        .send(Message::text(first.to_string()))
        .map_err(|why| format!("{url}: {why}"))?;
    let answer = read_json(&mut socket).map_err(|why| format!("{url}: {why}"))?;
    if let Some(refused) = answer.get("refused") {
        return Err(format!("{url} refused: {}", refused.as_str().unwrap_or("no reason given")));
    }
    Ok((socket, answer))
}

pub(crate) fn set_timeout(socket: &Socket, within: Option<Duration>) {
    let stream = match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::Rustls(stream) => stream.get_ref(),
        _ => return,
    };
    let _ = stream.set_read_timeout(within);
}

/// The next text frame as JSON (pings answered on the way).
pub(crate) fn read_json(socket: &mut Socket) -> Result<Value, String> {
    next_json(socket)?.ok_or_else(|| "no answer in time".to_owned())
}

/// The next text frame as JSON, or `None` when the read timed out with
/// nothing (a partly read frame is kept for the next read).
pub(crate) fn next_json(socket: &mut Socket) -> Result<Option<Value>, String> {
    next_heard(socket, &mut || {})
}

/// [`next_json`], `heard` told of every frame, a ping's answer too.
pub(crate) fn next_heard(socket: &mut Socket, heard: &mut dyn FnMut()) -> Result<Option<Value>, String> {
    loop {
        let read = socket.read();
        if read.is_ok() {
            heard();
        }
        match read {
            Ok(Message::Text(text)) => {
                return serde_json::from_str(&text)
                    .map(Some)
                    .map_err(|why| format!("a frame that isn't JSON: {why}"));
            }
            Ok(Message::Close(_)) => return Err("the relay closed the connection".into()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(why)) if matches!(why.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                return Ok(None);
            }
            Err(why) => return Err(why.to_string()),
        }
    }
}

/// Whether the connection went while nothing was asked. What an answer given
/// up on left is read away.
fn dropped(socket: &mut Socket) -> bool {
    set_timeout(socket, Some(Duration::from_millis(1)));
    let gone = loop {
        match next_json(socket) {
            Ok(Some(_)) => {}
            Ok(None) => break false,
            Err(_) => break true,
        }
    };
    set_timeout(socket, Some(ANSWER_WITHIN));
    gone
}

impl RelayClient {
    /// An agent called `name` on the relay at `url`, with the owner's `token`.
    pub fn connect(url: &str, token: &str, name: &str) -> Result<RelayClient, String> {
        let client = RelayClient {
            url: url.to_owned(),
            token: token.to_owned(),
            name: name.to_owned(),
            socket: Mutex::new(None),
        };
        client.ensure(&mut client.socket.lock().unwrap_or_else(PoisonError::into_inner))?;
        Ok(client)
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    fn ensure(&self, slot: &mut Option<(Socket, u64)>) -> Result<(), String> {
        if slot.is_none() {
            let (socket, _welcome) = dial(
                &self.url,
                &json!({ "agent": { "token": self.token, "name": self.name } }),
                ANSWER_WITHIN,
            )?;
            *slot = Some((socket, 0));
        }
        Ok(())
    }

    /// One frame sent and its answer, on a connection made again once if
    /// the old one dropped. A change that went out and wasn't answered isn't
    /// sent again: it may be done (`next song`, twice).
    fn ask(&self, mut frame: Value) -> Result<Value, String> {
        let mut slot = self.socket.lock().unwrap_or_else(PoisonError::into_inner);
        let reads = frame.get("request").is_none_or(|request| crate::effect_of(request) == "reads");
        for attempt in 0..2 {
            if slot.as_mut().is_some_and(|(socket, _)| dropped(socket)) {
                *slot = None;
            }
            self.ensure(&mut slot)?;
            let (socket, next) = slot.as_mut().expect("ensured");
            *next += 1;
            let id = *next;
            frame["id"] = json!(id);
            let mut sent = false;
            let asked = socket
                .send(Message::text(frame.to_string()))
                .map_err(|why| why.to_string())
                .and_then(|()| {
                    sent = true;
                    loop {
                        let answer = read_json(socket)?;
                        if answer["id"] == json!(id) {
                            break Ok(answer);
                        }
                    }
                });
            match asked {
                Ok(answer) => return Ok(answer),
                Err(why) if sent && !reads => {
                    *slot = None;
                    return Err(format!("{}: {why}; it may have been done all the same", self.url));
                }
                Err(why) if attempt == 1 => return Err(format!("{}: {why}", self.url)),
                Err(_) => *slot = None,
            }
        }
        unreachable!("the second attempt answers")
    }

    /// Every device of this user the relay knows, online or seen lately.
    pub fn devices(&self) -> Result<Vec<Device>, String> {
        let answer = self.ask(json!({ "devices": {} }))?;
        serde_json::from_value(answer["ok"].clone()).map_err(|why| format!("{}: a device list that doesn't read: {why}", self.url))
    }

    /// `request` sent to device `to`: its answer (`ok` or `fault`).
    pub fn request(&self, to: &str, request: Value) -> Result<Value, String> {
        self.ask(json!({ "to": to, "request": request }))
    }
}

/// A fault from the wire's JSON; a reply with neither `ok` nor `fault` is
/// one of its own.
fn fault_of(reply: &Value) -> Fault {
    serde_json::from_value(reply["fault"].clone())
        .unwrap_or_else(|_| Fault::new(Class::Failed, format!("an answer that doesn't read: {reply}")))
}

/// A device reached through a relay, as a surface. Its ops are the
/// agent's own (the action table it was built with); the device answers
/// each by name, and says when it doesn't serve one.
pub struct RemoteSurface {
    client: Arc<RelayClient>,
    device: String,
    ops: Vec<Op>,
}

impl RemoteSurface {
    pub fn new(client: Arc<RelayClient>, device: impl Into<String>, ops: Vec<Op>) -> RemoteSurface {
        RemoteSurface {
            client,
            device: device.into(),
            ops,
        }
    }

    fn send(&self, request: Value) -> Result<Value, Fault> {
        let reads = crate::effect_of(&request) == "reads";
        let reply = self.client.request(&self.device, request).map_err(|why| {
            let fault = Fault::new(Class::Unavailable, format!("the relay didn't answer: {why}"));
            if reads {
                fault.with_retry(Retry::Later { after_ms: 2000 })
            } else {
                fault
            }
        })?;
        match reply.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(fault_of(&reply)),
        }
    }

    /// The ops the device itself serves.
    pub fn served(&self) -> Result<Value, Fault> {
        self.send(json!({ "ops": {} }))
    }
}

impl Surface for RemoteSurface {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let (name, effect) = match architect_surface::resolve(&self.ops, op) {
            Ok(found) => (found.name.clone(), found.effect),
            Err(_) => (op.to_owned(), architect_surface::Effect::Changes),
        };
        let effect = serde_json::to_value(effect).unwrap_or(json!("changes"));
        self.send(json!({ "op": { "name": name, "args": args, "effect": effect } }))
    }

    fn begin_group(&self, label: &str) -> Result<(), Fault> {
        self.send(json!({ "group": { "begin": label } })).map(drop)
    }

    fn end_group(&self, label: &str, keep: bool) -> Result<(), Fault> {
        self.send(json!({ "group": { "end": label, "keep": keep } })).map(drop)
    }
}
