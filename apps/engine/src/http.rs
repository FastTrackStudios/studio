//! The engine over HTTP, each route a thin wrapper:
//!
//! ```text
//! POST /action    run any action (the body is the action as JSON, by its name: `mixer.set_volume`
//!                 or `set_volume`; `by` names who it's by); a read answers with what it read
//! POST /new       {"path": "Song"}: make a new session folder and open it
//! POST /open      {"path": "Song"}: open a session folder by its rules, answering {"session": "history"
//!                 | "history_and_text" | "text" | "new", "actions": n}; or {"path": "song.rpp"}: import a
//!                 REAPER project or a project description, as one step, answering {"not_carried": [...]}
//!                 A song old Studio saved is refused, nothing written: run the action
//!                 `project_file.import_old_session` {"from": old, "to": new folder} to import it
//! POST /save      {}: write the session's text, <folder>/<name>.session; answers {"file": …}
//! POST /import    {"path": "Song.session"}: import session text, its differences as one undo step;
//!                 answers {"actions": n}
//! GET  /status    the transport (and where the playhead is now), the project and the device
//! GET  /project   the project: its tracks and items, as a description
//! GET  /actions   every action: its name, contract, effect and the permission it needs
//! GET  /stats     every processor's meter
//! POST /render    {"seconds": n}: the next n seconds as a WAV file (offline output);
//!                 {}: the whole song, from 0 to where its last item ends
//! POST /mcp       MCP over HTTP: one tool per action (its bare name), `new`, `open`, `save`, `import` and `status`
//! ```

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use project::{Project, ProjectError, ProjectRefusal};
use serde_json::{Value, json};
use studio_engine::{Config, Engine, EngineError, Open, Output, SessionOpened};
use telemetry::metric;
use transport::Transport;

/// How `serve` was asked to run.
pub struct Options {
    pub addr: String,
    pub config: Config,
}

impl Options {
    /// `--addr`, `--output card|offline`, `--block <frames>`, `--dmx
    /// network` (the lighting outlet sends sACN/Art-Net, each universe once
    /// `dmx_output.add_output` patches it); `STUDIO_ENGINE_ADDR` when
    /// there's no `--addr`. Anything else is ignored.
    pub fn parse(args: &[String]) -> Options {
        let flag = |name: &str| args.iter().position(|arg| arg == name).and_then(|n| args.get(n + 1)).cloned();
        let mut config = Config::default();
        if flag("--output").as_deref() == Some("offline") {
            config.output = Output::Offline;
        }
        if flag("--dmx").as_deref() == Some("network") {
            config.dmx = studio_engine::DmxOutput::Network;
        }
        if let Some(frames) = flag("--block").and_then(|frames| frames.parse().ok()) {
            config.block_frames = frames;
        }
        let addr = flag("--addr")
            .or_else(|| std::env::var("STUDIO_ENGINE_ADDR").ok())
            .unwrap_or_else(|| crate::DEFAULT_ADDR.into());
        Options { addr, config }
    }
}

/// Build the engine and serve it until the process is stopped.
pub fn serve(options: Options, began: Instant) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|why| why.to_string())?;
    runtime.block_on(async move {
        let engine = Arc::new(studio_engine::start(options.config).map_err(|why| why.to_string())?);
        let listener = tokio::net::TcpListener::bind(&options.addr)
            .await
            .map_err(|why| format!("listening on {}: {why}", options.addr))?;
        let address = listener.local_addr().map_err(|why| why.to_string())?;
        tracing::info!(
            { metric::ENGINE_STARTS } = 1_u64,
            { metric::ENGINE_START_MS } = began.elapsed().as_secs_f64() * 1_000.0,
            %address,
            device = engine.device_name(),
            "engine listening"
        );
        tokio::spawn(report(engine.clone()));
        let app = Router::new()
            .route("/action", post(action))
            .route("/batch", post(batch))
            .route("/new", post(|state, body| session(state, body, made)))
            .route(
                "/open",
                post(|state, Json(body): Json<Value>| {
                    // `"prepare": true`: prepared with the golden template once open.
                    let command = if body["prepare"] == json!(true) { opened_prepared } else { opened };
                    session(state, Json(body), command)
                }),
            )
            .route("/save", post(|state, body| session(state, body, saved)))
            .route("/import", post(|state, body| session(state, body, imported)))
            .route("/status", get(status))
            .route(
                "/project",
                get(|State(engine): State<Arc<Engine>>| async move { Json(engine.project.state()) }),
            )
            .route("/actions", get(|| async { Json(studio_engine::catalog()) }))
            .route("/stats", get(stats))
            .route("/render", post(render))
            .route("/mcp", post(mcp))
            .with_state(engine);
        axum::serve(listener, app).await.map_err(|why| why.to_string())
    })
}

/// The real-time thread can't log. Every five seconds, say what each
/// processor did since last time, as metrics split by `processor`.
async fn report(engine: Arc<Engine>) {
    let mut every = tokio::time::interval(Duration::from_secs(5));
    loop {
        every.tick().await;
        engine.report();
    }
}

type Refused = (StatusCode, Json<EngineError>);

/// Every remote front end runs actions here, and here calls `run`. An
/// action nobody has is refused by name, and every refusal names its
/// contract (`actions::Refusal`).
async fn action(State(engine): State<Arc<Engine>>, Json(body): Json<action_call::Value>) -> Response {
    match ran(&engine, body) {
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Ok(Some(answer)) => Json(answer).into_response(),
        Err(why) => (StatusCode::UNPROCESSABLE_ENTITY, Json(why)).into_response(),
    }
}

/// Several actions as one step, all or nothing (`actions::Batch`):
/// answers the step's revision, or why it was refused and at which step.
async fn batch(State(engine): State<Arc<Engine>>, Json(body): Json<action_call::Value>) -> Response {
    match batched(&engine, body) {
        Ok(revision) => Json(json!({ "revision": revision })).into_response(),
        Err(why) => (StatusCode::UNPROCESSABLE_ENTITY, Json(why)).into_response(),
    }
}

fn batched(engine: &Engine, body: action_call::Value) -> Result<u64, actions::BatchError> {
    engine.run_batch(actions::Batch::from_value(body)?)
}

/// A request as a front end sends it, run.
fn ran(engine: &Engine, body: action_call::Value) -> Result<Option<Value>, actions::Refusal> {
    let request = actions::Request::from_value(body)?;
    engine.run(request)
}

/// A session's command (`new`, `open`, `save`, `import`) on a path on
/// the engine's machine. Reading files and loading media take a moment, so
/// on a thread that may block.
async fn session(
    State(engine): State<Arc<Engine>>,
    Json(body): Json<Value>,
    command: fn(&Engine, &std::path::Path) -> Result<Value, EngineError>,
) -> Result<Json<Value>, Refused> {
    let path = std::path::PathBuf::from(body["path"].as_str().unwrap_or_default());
    let done = tokio::task::spawn_blocking(move || command(&engine, &path)).await;
    let done = done.unwrap_or_else(|panicked| Err(ProjectError::Project(ProjectRefusal::Unreadable { why: panicked.to_string() }).into()));
    done.map(Json).map_err(|why| (StatusCode::UNPROCESSABLE_ENTITY, Json(why)))
}

/// How a session opened, and how many actions a text imported on top took.
fn session_answer(engine: &Engine, how: SessionOpened, actions: usize) -> Value {
    json!({ "session": how, "actions": actions, "folder": engine.session_folder() })
}

fn made(engine: &Engine, folder: &std::path::Path) -> Result<Value, EngineError> {
    let how = engine.new_session(folder)?;
    tracing::info!(folder = %folder.display(), "session made");
    Ok(session_answer(engine, how, 0))
}

/// Open `path`: a session folder, or a file imported, saying what wasn't
/// carried: each entry as it is, and in words.
fn opened(engine: &Engine, path: &std::path::Path) -> Result<Value, EngineError> {
    match engine.open(path)? {
        Open::Session(how, actions) => {
            tracing::info!(path = %path.display(), session = ?how, actions, "opened");
            Ok(session_answer(engine, how, actions))
        }
        Open::Imported(not_carried) => {
            tracing::info!(path = %path.display(), not_carried = not_carried.len(), "opened");
            let entries: Vec<Value> = not_carried
                .iter()
                .map(|entry| json!({ "place": entry.place, "what": entry.what, "said": entry.to_string() }))
                .collect();
            Ok(json!({ "not_carried": entries }))
        }
    }
}

/// Open `path`, then prepare it with the golden template (one more undo
/// step), the chart beside it laid over it first: what opening said, and
/// `prepared`: how many actions preparing ran, what became of the chart,
/// and what it found and couldn't carry.
fn opened_prepared(engine: &Engine, path: &std::path::Path) -> Result<Value, EngineError> {
    let mut answer = opened(engine, path)?;
    let prepared = engine.prepare_with(studio_engine::PrepareOptions::beside(path))?;
    tracing::info!(path = %path.display(), actions = prepared.actions, chart = ?prepared.chart, notes = prepared.notes.len(), "prepared");
    answer["prepared"] = json!(prepared);
    Ok(answer)
}

/// Save: the path isn't needed, the session knows its folder.
fn saved(engine: &Engine, _: &std::path::Path) -> Result<Value, EngineError> {
    let file = engine.save()?;
    tracing::info!(file = %file.display(), "saved");
    Ok(json!({ "file": file }))
}

fn imported(engine: &Engine, file: &std::path::Path) -> Result<Value, EngineError> {
    let actions = engine.import(file)?;
    tracing::info!(file = %file.display(), actions, "imported");
    Ok(json!({ "actions": actions }))
}

fn status_of(engine: &Engine) -> Value {
    let (state, now, project) = (engine.transport.state(), engine.transport.now(), engine.project.state());
    let position = state.position_at(now);
    json!({
        "transport": state,
        "now": now,
        "position_seconds": state.rate.seconds(position).0,
        "position_beats": state.beats(position).0,
        "project": { "tracks": project.tracks.len(), "items": project.items.all().len() },
        "device": { "name": engine.device_name(), "status": engine.device_status() },
    })
}

async fn status(State(engine): State<Arc<Engine>>) -> Json<Value> {
    Json(status_of(&engine))
}

async fn stats(State(engine): State<Arc<Engine>>) -> Json<Value> {
    Json(json!({ "processors": engine.meters(), "sample_rate": engine.config.rate.hz(), "block_frames": engine.config.block_frames }))
}

/// Render on a thread that may block: it runs the whole graph, as fast as it can.
async fn render(State(engine): State<Arc<Engine>>, Json(body): Json<Value>) -> Response {
    let rate = f64::from(engine.config.rate.hz());
    let seconds = match body.get("seconds") {
        None => None,
        Some(seconds) => match seconds.as_f64().filter(|seconds| seconds.is_finite() && *seconds > 0.0) {
            Some(seconds) => Some(seconds),
            None => return (StatusCode::BAD_REQUEST, "give {\"seconds\": n}, more than 0, or nothing for the whole song").into_response(),
        },
    };
    let began = Instant::now();
    let rendered = tokio::task::spawn_blocking(move || match seconds {
        Some(seconds) => engine.render_wav((seconds * rate) as u64).map(|wav| (wav, seconds)),
        None => engine.render_song_wav().map(|(wav, frames)| (wav, frames as f64 / rate)),
    })
    .await;
    let took = began.elapsed();
    match rendered {
        Ok(Ok((wav, seconds))) => {
            tracing::info!(
                seconds,
                render_ms = took.as_secs_f64() * 1_000.0,
                realtime_factor = seconds / took.as_secs_f64(),
                "rendered"
            );
            (
                [
                    (header::CONTENT_TYPE, "audio/wav".to_string()),
                    (
                        "x-render-micros".parse().expect("a valid header name"),
                        took.as_micros().to_string(),
                    ),
                    ("x-render-seconds".parse().expect("a valid header name"), seconds.to_string()),
                ],
                wav,
            )
                .into_response()
        }
        Ok(Err(why)) => (StatusCode::CONFLICT, why.to_string()).into_response(),
        Err(panicked) => (StatusCode::INTERNAL_SERVER_ERROR, panicked.to_string()).into_response(),
    }
}

// ── MCP ─────────────────────────────────────────────────────────────────

/// MCP over HTTP, the smallest correct form: each POST is one JSON-RPC
/// message answered with one JSON response (notifications get 202 and no
/// body). The tools are the actions, from the same schema `/actions` serves,
/// plus `status`; calling an action's tool calls `execute` with it.
async fn mcp(State(engine): State<Arc<Engine>>, Json(request): Json<Value>) -> Response {
    let Some(id) = request.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let result = match request["method"].as_str().unwrap_or_default() {
        "initialize" => Ok(json!({
            "protocolVersion": request["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "studio-engine", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" if request["params"]["name"] == "render" => {
            // It runs the whole graph: on a thread that may block, as `/render`.
            let params = request["params"].clone();
            let engine = engine.clone();
            Ok(tokio::task::spawn_blocking(move || rendered_tool(&engine, &params))
                .await
                .unwrap_or_else(|panicked| json!({ "content": [{ "type": "text", "text": panicked.to_string() }], "isError": true })))
        }
        "tools/call" => Ok(call(&engine, &request["params"])),
        other => Err(json!({ "code": -32601, "message": format!("unknown method {other}") })),
    };
    let reply = match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    };
    Json(reply).into_response()
}

/// One tool per action in the catalog (its bare name, which one contract
/// has; its fields the input, from its contract's schema; whether it reads
/// or destroys as MCP's hints), and `new`, `open`, `save`, `import`,
/// `batch`, `render` and `status`.
fn tools() -> Vec<Value> {
    let mut tools: Vec<Value> = actions::CATALOG
        .iter()
        .filter_map(|entry| {
            let schema = serde_json::to_value((entry.schema)()).unwrap_or_default();
            let mut variants = Vec::new();
            collect_variants(&schema, &mut variants);
            let mut input = variants
                .into_iter()
                .find(|variant| variant["properties"]["action"]["const"] == entry.name.action)?;
            input["properties"].as_object_mut()?.remove("action");
            if let Some(required) = input["required"].as_array_mut() {
                required.retain(|field| field != "action");
            }
            let description = input.as_object_mut()?.remove("description").unwrap_or_default();
            // Fields that name a shared type (a track, an item) point into these.
            input["$defs"] = schema.get("$defs").cloned().unwrap_or_else(|| json!({}));
            Some(json!({
                "name": entry.name.action,
                "title": entry.name.to_string(),
                "description": description,
                "inputSchema": input,
                "annotations": {
                    "readOnlyHint": entry.effect == actions::Effect::Reads,
                    "destructiveHint": entry.effect == actions::Effect::Destroys,
                },
            }))
        })
        .collect();
    let path = json!({ "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] });
    tools.push(json!({
        "name": "new",
        "description": "Make a new, empty session folder at a path on the engine's machine, and open it.",
        "inputSchema": path,
    }));
    tools.push(json!({
        "name": "open",
        "description": "Open a session folder (its history, with its .session text imported on top if it was edited since the last save), or import a REAPER project (.rpp) or a project description (.json) as one step, answering what the file holds that the project can't yet. With `prepare`, then prepare it with the golden template (old Studio's prepare on open: tracks filed into the template's folders and buses, chains, returns, levels found by listening) as one more undo step.",
        "inputSchema": { "type": "object", "properties": { "path": { "type": "string" }, "prepare": { "type": "boolean" } }, "required": ["path"] },
    }));
    tools.push(json!({
        "name": "save",
        "description": "Write the open session's text, <folder>/<name>.session, from its history.",
        "inputSchema": { "type": "object", "properties": {} },
    }));
    tools.push(json!({
        "name": "import",
        "description": "Import session text (a .session file): its differences from the project now, applied as one undo step.",
        "inputSchema": path,
    }));
    tools.push(json!({
        "name": "batch",
        "description": "Several actions as one undo step, all or nothing: each checked against what the ones before leave; if one is refused none is applied and the answer names its step. At most 64. `if_revision` (from changes_since) runs it only if the document hasn't moved on.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "actions": { "type": "array", "items": { "type": "object" }, "maxItems": actions::MAX_BATCH },
                "label": { "type": "string" },
                "if_revision": { "type": "integer", "minimum": 0 }
            },
            "required": ["actions"]
        },
    }));
    tools.push(json!({
        "name": "render",
        "description": "Run the engine `seconds` on (more than 0, at most an hour) as fast as it can, from where it is, as the offline output renders: time moves on an offline engine only while it renders, so play and render to hear or light what's programmed (`lights_read.frame` then reads the lights). The audio isn't returned; `/render` gives it as a WAV.",
        "inputSchema": { "type": "object", "properties": { "seconds": { "type": "number", "exclusiveMinimum": 0, "maximum": 3600 } }, "required": ["seconds"] },
    }));
    tools.push(json!({
        "name": "status",
        "description": "Where the playhead is, whether it's playing, the tempo, the loop, the project's size, and the audio device.",
        "inputSchema": { "type": "object", "properties": {} },
    }));
    tools
}

/// The `render` tool: `seconds` of the engine run (its audio dropped),
/// answered with how long that took.
fn rendered_tool(engine: &Engine, params: &Value) -> Value {
    let rate = f64::from(engine.config.rate.hz());
    let Some(seconds) = params["arguments"]["seconds"].as_f64().filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds <= 3600.0) else {
        return json!({ "content": [{ "type": "text", "text": "give {\"seconds\": n}, more than 0 and at most 3600" }], "isError": true });
    };
    let began = Instant::now();
    match engine.render_wav((seconds * rate) as u64) {
        Ok(_) => {
            let answer = json!({ "seconds": seconds, "render_ms": began.elapsed().as_secs_f64() * 1_000.0 });
            json!({ "content": [{ "type": "text", "text": answer.to_string() }], "structuredContent": answer, "isError": false })
        }
        Err(why) => json!({ "content": [{ "type": "text", "text": why.to_string() }], "isError": true }),
    }
}

/// Every object in `schema` with a constant `action` property.
fn collect_variants(schema: &Value, into: &mut Vec<Value>) {
    match schema {
        Value::Object(fields)
            if fields
                .get("properties")
                .and_then(|p| p.get("action"))
                .and_then(|a| a.get("const"))
                .is_some() =>
        {
            into.push(schema.clone());
        }
        Value::Object(fields) => fields.values().for_each(|value| collect_variants(value, into)),
        Value::Array(values) => values.iter().for_each(|value| collect_variants(value, into)),
        _ => {}
    }
}

fn call(engine: &Engine, params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or_default();
    if name == "status" {
        return json!({ "content": [{ "type": "text", "text": status_of(engine).to_string() }], "isError": false });
    }
    if name == "batch" {
        let ran = serde_json::from_value::<action_call::Value>(params["arguments"].clone())
            .map_err(|why| why.to_string())
            .and_then(|body| batched(engine, body).map_err(|why| why.to_string()));
        return match ran {
            Ok(revision) => json!({ "content": [{ "type": "text", "text": json!({ "revision": revision }).to_string() }], "isError": false }),
            Err(why) => json!({ "content": [{ "type": "text", "text": why }], "isError": true }),
        };
    }
    let command: Option<fn(&Engine, &std::path::Path) -> Result<Value, EngineError>> = match name {
        "new" => Some(made),
        "open" if params["arguments"]["prepare"] == json!(true) => Some(opened_prepared),
        "open" => Some(opened),
        "save" => Some(saved),
        "import" => Some(imported),
        _ => None,
    };
    if let Some(command) = command {
        let path = std::path::PathBuf::from(params["arguments"]["path"].as_str().unwrap_or_default());
        return match command(engine, &path) {
            Ok(answer) => json!({ "content": [{ "type": "text", "text": answer.to_string() }], "structuredContent": answer, "isError": false }),
            Err(why) => json!({ "content": [{ "type": "text", "text": why.to_string() }], "isError": true }),
        };
    }
    let mut action = params["arguments"].as_object().cloned().unwrap_or_default();
    action.insert("action".into(), json!(name));
    let outcome = serde_json::from_value::<action_call::Value>(Value::Object(action))
        .map_err(|why| why.to_string())
        .and_then(|body| ran(engine, body).map_err(|why| why.to_string()));
    match outcome {
        Ok(None) => json!({ "content": [{ "type": "text", "text": "done" }], "isError": false }),
        Ok(Some(answer)) => {
            let mut result = json!({ "content": [{ "type": "text", "text": answer.to_string() }], "isError": false });
            // MCP's structured content is an object; a list goes as text only.
            if answer.is_object() {
                result["structuredContent"] = answer;
            }
            result
        }
        Err(why) => json!({ "content": [{ "type": "text", "text": why }], "isError": true }),
    }
}
