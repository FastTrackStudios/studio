//! What an agent runs from a shell to act on the Studio the owner is
//! looking at, through its control socket (`agent-socket`, served by
//! `crate::control`):
//!
//! ```text
//! studio mcp [--tools core,mix] [--socket <path> | --session <folder>] [--start] [--http 127.0.0.1:<port>]
//! studio mcp --offline [--session <folder>]   a headless engine of its own, no window
//! studio do <action> [field=value…] [--json '{…}'] [--window <n>]
//! studio look [--out picture.png] [--window <n>] [--width 1440] [--height 900]
//! ```
//!
//! `studio mcp` serves MCP on stdio (or streamable HTTP with `--http`)
//! against the running Studio: every action, the window's own included, and
//! `studio.windows`, `studio.use_window`, `studio.look` (a picture of the
//! window and its anchors). `studio do` runs one action and prints its
//! answer as JSON: exit 0 done, 2 refused (the refusal printed), 3 no Studio
//! running. Nothing binds a port unless `--http` asks.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use action_surface::ActionSurface;
use agent_socket::{Client, Look, Which};
use architect_surface::{Class, Effect, Fault, Joined, Op, Surface};
use base64::Engine as _;
use serde_json::{Value, json};

/// Exit codes the agent's commands answer with.
pub mod exit {
    pub const REFUSED: i32 = 2;
    pub const NO_STUDIO: i32 = 3;
}

/// Where to find the Studio, from `--socket` / `--session`.
fn which(args: &[String]) -> Which {
    let flag = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    match (flag("--socket"), flag("--session")) {
        (Some(socket), _) => Which::Socket(PathBuf::from(socket)),
        (None, Some(session)) => Which::Session(PathBuf::from(session)),
        (None, None) => Which::Newest,
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned()
}

/// Connect to the running Studio `which` names.
pub fn connect(which: &Which) -> Result<Arc<Client>, String> {
    let card = agent_socket::find(&agent_socket::runtime_path(), which)?;
    Client::connect(&card).map(Arc::new).map_err(|why| format!("Studio (process {}) refused the connection: {why}", card.pid))
}

/// The window's own ops beside the table: the windows, which one calls go
/// to, and a look.
pub struct Windows {
    client: Arc<Client>,
    ops: Vec<Op>,
}

impl Windows {
    pub fn new(client: Arc<Client>) -> Windows {
        let object = |properties: Value| json!({ "type": "object", "properties": properties, "additionalProperties": false });
        let ops = vec![
            Op::new(
                "studio.windows",
                Effect::Reads,
                "The windows open in this Studio: each one's number, person, screenset, selection and edit cursor.",
                object(json!({})),
            ),
            Op::new(
                "studio.use_window",
                Effect::Changes,
                "Send this connection's calls to window `window` (0 is the first) from now on; none: the first, or the engine for what no window runs.",
                object(json!({ "window": { "type": ["integer", "null"], "minimum": 0 } })),
            ),
            Op::new(
                "studio.look",
                Effect::Reads,
                "What a window shows, drawn off screen from its state: every element and anchor on screen (attributes, text, box) and, unless `picture` is false, a PNG of it. Look after acting to see what changed.",
                object(json!({
                    "window": { "type": "integer", "minimum": 0 },
                    "width": { "type": "integer", "minimum": 320, "maximum": 3840 },
                    "height": { "type": "integer", "minimum": 240, "maximum": 2160 },
                    "picture": { "type": "boolean" },
                    "elements": { "type": "boolean", "description": "Include the elements (default true)." },
                })),
            ),
        ];
        Windows { client, ops }
    }
}

impl Surface for Windows {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = self.op(op)?.name.clone();
        match name.as_str() {
            "studio.windows" => self.client.windows().map_err(|why| Fault::new(Class::Failed, why.to_string())),
            "studio.use_window" => {
                let window = args["window"].as_u64().map(|window| window as usize);
                self.client.use_window(window);
                Ok(json!({ "window": window }))
            }
            "studio.look" => {
                let before = self.client.window();
                if let Some(window) = args["window"].as_u64() {
                    self.client.use_window(Some(window as usize));
                }
                let look = Look {
                    width: args["width"].as_u64().map_or(1440, |w| w as u32),
                    height: args["height"].as_u64().map_or(900, |h| h as u32),
                    picture: args["picture"].as_bool().unwrap_or(true),
                };
                let seen = self.client.look(look);
                self.client.use_window(before);
                let mut seen = seen.map_err(|why| Fault::new(Class::Failed, why))?;
                if args["elements"] == json!(false) {
                    seen.as_object_mut().map(|fields| fields.remove("elements"));
                }
                if let Some(png) = seen.as_object_mut().and_then(|fields| fields.remove("png_base64")) {
                    seen[architect_mcp_images()] = json!([{ "data": png, "mimeType": "image/png" }]);
                }
                Ok(seen)
            }
            other => unreachable!("{other} is in the list"),
        }
    }
}

/// `architect_mcp::IMAGES`, by its value: a look's picture goes as an image.
fn architect_mcp_images() -> &'static str {
    "_images"
}

/// The surface an agent drives the running Studio through: every action,
/// and the windows' own ops.
pub fn surface(client: Arc<Client>) -> Arc<dyn Surface> {
    let actions: Arc<dyn Surface> = Arc::new(ActionSurface::new(client.clone(), session::Author::LOCAL));
    let windows: Arc<dyn Surface> = Arc::new(Windows::new(client));
    Arc::new(Joined::new(vec![actions, windows]))
}

/// `studio mcp …`.
pub fn mcp(args: &[String]) -> Result<(), String> {
    let sets: Vec<String> = flag(args, "--tools").map(|sets| sets.split(',').map(str::to_owned).collect()).unwrap_or_else(|| studio_mcp::DEFAULT_SETS.iter().map(|set| (*set).to_owned()).chain(["window".to_owned()]).collect());
    let surface: Arc<dyn Surface> = if args.iter().any(|arg| arg == "--offline") {
        offline(flag(args, "--session").map(PathBuf::from))?
    } else {
        let which = which(args);
        let client = match connect(&which) {
            Ok(client) => client,
            Err(_) if args.iter().any(|arg| arg == "--start") => start(flag(args, "--session").map(PathBuf::from))?,
            Err(why) => return Err(why),
        };
        eprintln!("studio mcp: attached to Studio, process {} ({} windows)", client.hello()["pid"], client.hello()["windows"].as_array().map_or(0, Vec::len));
        surface(client)
    };
    let server = studio_mcp::server(surface, None);
    if let Some(address) = flag(args, "--http") {
        return http(&server, &address);
    }
    let mut session = studio_mcp::Session::with_sets(sets);
    server.serve_stdio(std::io::stdin().lock(), std::io::stdout().lock(), &mut session).map_err(|why| format!("stdio: {why}"))
}

/// A headless engine of this process's own, no window: what `--offline`
/// serves (tests, a machine with no Studio open).
fn offline(session: Option<PathBuf>) -> Result<Arc<dyn Surface>, String> {
    struct Engined(Arc<studio_engine::Engine>);
    impl action_surface::Runner for Engined {
        fn run(&self, request: actions::Request) -> Result<Option<Value>, actions::Refusal> {
            self.0.run(request)
        }
    }
    let engine = Arc::new(
        studio_engine::start(studio_engine::Config {
            output: studio_engine::Output::Offline,
            ..studio_engine::Config::default()
        })
        .map_err(|why| why.to_string())?,
    );
    if let Some(folder) = session {
        engine.open(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    }
    Ok(Arc::new(ActionSurface::new(Engined(engine), session::Author::LOCAL)))
}

/// `--start`: a headless Studio of its own started (on `session`, if
/// given), and attached to once its control socket answers.
fn start(session: Option<PathBuf>) -> Result<Arc<Client>, String> {
    let me = std::env::current_exe().map_err(|why| why.to_string())?;
    let mut command = std::process::Command::new(me);
    command.args(["--headless", "--keep", "--offline"]);
    if let Some(session) = &session {
        command.arg(session);
    }
    let child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|why| format!("starting a headless Studio: {why}"))?;
    let socket = agent_socket::runtime_path().join(format!("control-{}.sock", child.id()));
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        if let Ok(client) = connect(&Which::Socket(socket.clone())) {
            eprintln!("studio mcp: started a headless Studio, process {}", child.id());
            return Ok(client);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("the headless Studio (process {}) didn't open its control socket within a minute", child.id()))
}

/// Streamable HTTP on `address`: each request answered by the server (the
/// same as stdio's). A small HTTP/1.1 reader: one request a connection.
fn http(server: &studio_mcp::Server, address: &str) -> Result<(), String> {
    let listener = std::net::TcpListener::bind(address).map_err(|why| format!("--http {address}: {why}"))?;
    if !listener.local_addr().is_ok_and(|bound| bound.ip().is_loopback()) {
        eprintln!("studio mcp: {address} isn't this machine's loopback: anyone who can reach it can act on Studio");
    }
    eprintln!("studio mcp: MCP over streamable HTTP at http://{}/mcp", listener.local_addr().map_err(|why| why.to_string())?);
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if let Err(why) = http_one(server, stream) {
            tracing::debug!(%why, "an HTTP request went wrong");
        }
    }
    Ok(())
}

fn http_one(server: &studio_mcp::Server, mut stream: std::net::TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let method = line.split_whitespace().next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_lowercase(), value.trim().to_owned()));
        }
    }
    let length = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, value)| value.parse::<usize>().ok()).unwrap_or(0).min(16 * 1024 * 1024);
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let reply = server.handle_http(studio_mcp::HttpRequest { method, headers, body });
    write!(stream, "HTTP/1.1 {} OK\r\ncontent-length: {}\r\nconnection: close\r\n", reply.status, reply.body.len())?;
    for (name, value) in &reply.headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    write!(stream, "\r\n")?;
    stream.write_all(&reply.body)?;
    stream.flush()
}

/// `field=value` arguments as an object: each value JSON where it reads as
/// JSON, else text.
pub fn fields(args: &[String]) -> Value {
    let mut fields = serde_json::Map::new();
    for arg in args {
        if let Some((name, value)) = arg.split_once('=') {
            fields.insert(name.to_owned(), serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_owned())));
        }
    }
    Value::Object(fields)
}

/// `studio do <action> [field=value…] [--json '{…}'] [--window n]`: the
/// answer as JSON on stdout; the exit code says what happened.
pub fn act(args: &[String]) -> i32 {
    let Some(name) = args.first().filter(|name| !name.starts_with("--")) else {
        eprintln!("studio do <action> [field=value…] [--json '{{…}}'] [--window <n>]   e.g. studio do mixer.set_volume id=1 gain=0.5");
        return exit::REFUSED;
    };
    let client = match connect(&which(args)) {
        Ok(client) => client,
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    if let Some(window) = flag(args, "--window").and_then(|window| window.parse().ok()) {
        client.use_window(Some(window));
    }
    let skip_flags: Vec<String> = {
        let mut kept = Vec::new();
        let mut rest = args[1..].iter();
        while let Some(arg) = rest.next() {
            if matches!(arg.as_str(), "--json" | "--window" | "--socket" | "--session") {
                rest.next();
            } else {
                kept.push(arg.clone());
            }
        }
        kept
    };
    let arguments = match flag(args, "--json") {
        Some(json) => match serde_json::from_str(&json) {
            Ok(value) => value,
            Err(why) => {
                eprintln!("studio do: --json isn't JSON: {why}");
                return exit::REFUSED;
            }
        },
        None => fields(&skip_flags),
    };
    match surface(client).call(name, arguments) {
        Ok(answer) => {
            println!("{}", answer_without_pictures(answer));
            0
        }
        Err(fault) => {
            println!("{}", serde_json::to_value(&fault).unwrap_or(Value::Null));
            eprintln!("studio do: {fault}");
            if fault.message.contains("didn't answer") { exit::NO_STUDIO } else { exit::REFUSED }
        }
    }
}

fn answer_without_pictures(mut answer: Value) -> Value {
    answer.as_object_mut().map(|fields| fields.remove(architect_mcp_images()));
    answer
}

/// `studio look [--out picture.png] [--window n] [--width w] [--height h]`:
/// what a window shows: its elements as JSON on stdout, its picture to `--out`.
pub fn look(args: &[String]) -> i32 {
    let client = match connect(&which(args)) {
        Ok(client) => client,
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    if let Some(window) = flag(args, "--window").and_then(|window| window.parse().ok()) {
        client.use_window(Some(window));
    }
    let out = flag(args, "--out");
    let look = Look {
        width: flag(args, "--width").and_then(|w| w.parse().ok()).unwrap_or(1440),
        height: flag(args, "--height").and_then(|h| h.parse().ok()).unwrap_or(900),
        picture: out.is_some(),
    };
    match client.look(look) {
        Ok(mut seen) => {
            if let (Some(out), Some(png)) = (&out, seen.as_object_mut().and_then(|fields| fields.remove("png_base64"))) {
                let bytes = base64::engine::general_purpose::STANDARD.decode(png.as_str().unwrap_or_default()).unwrap_or_default();
                if let Err(why) = std::fs::write(out, bytes) {
                    eprintln!("studio look: {out}: {why}");
                    return exit::REFUSED;
                }
            }
            println!("{seen}");
            0
        }
        Err(why) => {
            eprintln!("studio look: {why}");
            exit::REFUSED
        }
    }
}
