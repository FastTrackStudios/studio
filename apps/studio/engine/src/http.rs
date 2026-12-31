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
//! POST /mcp       MCP, streamable HTTP (`studio-mcp`): the generic tools (actions, describe, run, batch,
//!                 watch, tools), every action a tool in its set (`core` by default; `all`), reads as
//!                 resources, refusals structured; `studio mcp` is the same server over stdio
//! ```

use song_template::SongTemplate as _;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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
    /// The file whose text every request brings as its bearer
    /// (`--token-file`). An address other computers can reach needs one.
    pub token_file: Option<std::path::PathBuf>,
    pub config: Config,
    /// Open the computer's MIDI ports (`--midi`): a clock or timecode to
    /// follow (`transport_link.follow_clock`), control surfaces.
    pub midi: bool,
    /// Host third-party plug-ins: CLAP ones found in these folders (`--plugins
    /// <folder>:<folder>`), VST3 ones in the system's VST3 folders, as the
    /// app does. None: every plug-in passes its sound through.
    pub plugins: Option<Vec<std::path::PathBuf>>,
}

impl Options {
    /// `--addr`, `--output card|offline`, `--block <frames>` (offline:
    /// [`studio_engine::OFFLINE_BLOCK_FRAMES`] unless said), `--dmx on`
    /// (the lighting outlet goes to the outputs' sender: sACN, Art-Net and
    /// USB serial ports, each universe once `dmx_output.add_output` patches
    /// it; `--dmx network`, its old name, still works), `--midi` (the
    /// computer's MIDI ports opened), `--plugins <folders>` (third-party
    /// plug-ins hosted, CLAP ones from these folders, joined as `PATH` is);
    /// `STUDIO_ENGINE_ADDR` when there's no `--addr`; `--token-file` for an
    /// address other computers can reach. Anything else is ignored.
    pub fn parse(args: &[String]) -> Options {
        let flag = |name: &str| args.iter().position(|arg| arg == name).and_then(|n| args.get(n + 1)).cloned();
        let mut config = Config::default();
        if flag("--output").as_deref() == Some("offline") {
            config.output = Output::Offline;
            config.block_frames = studio_engine::OFFLINE_BLOCK_FRAMES;
        }
        if matches!(flag("--dmx").as_deref(), Some("on" | "network")) {
            config.dmx = studio_engine::DmxOutput::Sender;
        }
        if let Some(frames) = flag("--block").and_then(|frames| frames.parse().ok()) {
            config.block_frames = frames;
        }
        let addr = flag("--addr")
            .or_else(|| std::env::var("STUDIO_ENGINE_ADDR").ok())
            .unwrap_or_else(|| crate::DEFAULT_ADDR.into());
        let plugins = flag("--plugins").map(|folders| std::env::split_paths(&folders).collect());
        Options {
            addr,
            token_file: flag("--token-file").map(Into::into),
            config,
            midi: args.iter().any(|arg| arg == "--midi"),
            plugins,
        }
    }
}

/// Build the engine and serve it until the process is stopped.
pub fn serve(options: Options, began: Instant) -> Result<(), String> {
    let token = options.token_file.as_deref().map(token_in).transpose()?;
    if token.is_none() && others_reach(&options.addr)? {
        return Err(format!(
            "other computers can reach {}: name a file with a token they bring (--token-file)",
            options.addr
        ));
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|why| why.to_string())?;
    runtime.block_on(async move {
        let engine =
            studio_engine::start_with_effects(options.config, studio_assembly::built_in_effects()).map_err(|why| why.to_string())?;
        for part in studio_assembly::engine_parts() {
            engine.register(part);
        }
        engine.register_import(studio_assembly::import());
        engine
            .register_video(studio_assembly::video())
            .map_err(|why| format!("the video reader couldn't start: {why}"))?;
        let engine = Arc::new(engine);
        let listener = tokio::net::TcpListener::bind(&options.addr)
            .await
            .map_err(|why| format!("listening on {}: {why}", options.addr))?;
        let address = listener.local_addr().map_err(|why| why.to_string())?;
        tracing::info!(
            { metric::ENGINE_STARTS } = 1_u64,
            { metric::ENGINE_START_MS } = began.elapsed().as_secs_f64() * 1_000.0,
            "engine started"
        );
        // Apart from the metrics: their fields are labels, sent with them.
        tracing::info!(%address, device = engine.device_name(), "engine listening");
        tokio::spawn(report(engine.clone()));
        if options.midi
            && let Err(why) = engine.open_system_midi()
        {
            tracing::warn!(%why, "the computer's MIDI didn't open: nothing is followed or heard over MIDI");
        }
        if let Some(folders) = options.plugins {
            engine.host_plugins(folders);
        }
        drive_devices(engine.clone());
        let is_private = address.ip().is_loopback();
        let named = options.addr.clone();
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
            .with_state(engine.clone())
            .merge(
                Router::new()
                    .route("/mcp", axum::routing::any(mcp))
                    .with_state(Arc::new(mcp_server(engine))),
            )
            .layer(axum::middleware::from_fn(
                move |request: axum::extract::Request, next: axum::middleware::Next| {
                    let is_let_in = (!is_private || is_from_here(request.headers(), &named))
                        && token.as_ref().is_none_or(|token| brings(request.headers(), token));
                    async move {
                        if is_let_in {
                            return next.run(request).await;
                        }
                        (
                            StatusCode::FORBIDDEN,
                            "this engine answers programs on this computer, or that bring its token",
                        )
                            .into_response()
                    }
                },
            ));
        axum::serve(listener, app).await.map_err(|why| why.to_string())
    })
}

/// Whether a request to an engine that listens on this computer alone was
/// meant for it: asked for by this computer's own name, and by no page of
/// another site (one can point its own name at 127.0.0.1 and ask as itself).
/// `named` is the address it was told to listen on: a name there is this computer's.
fn is_from_here(headers: &axum::http::HeaderMap, named: &str) -> bool {
    let is_here = |authority: &str| {
        if authority.eq_ignore_ascii_case(named) {
            return true;
        }
        let host = match authority.strip_prefix('[') {
            Some(rest) => rest.split(']').next(),
            None => authority.split(':').next(),
        };
        host.is_some_and(|host| host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()))
    };
    let host = headers.get(header::HOST).is_none_or(|host| host.to_str().is_ok_and(is_here));
    let origin = headers.get(header::ORIGIN).is_none_or(|origin| {
        let site = origin.to_str().ok().and_then(|origin| origin.split_once("://"));
        site.is_some_and(|(_, authority)| is_here(authority))
    });
    host && origin
}

/// Whether an engine that listens on `addr` is there for other computers too.
fn others_reach(addr: &str) -> Result<bool, String> {
    use std::net::ToSocketAddrs as _;
    let mut addresses = addr.to_socket_addrs().map_err(|why| format!("listening on {addr}: {why}"))?;
    Ok(addresses.any(|address| !address.ip().is_loopback()))
}

/// The token in `file`, which its owner alone may read.
pub(crate) fn token_in(file: &std::path::Path) -> Result<String, String> {
    let named = |why: &dyn std::fmt::Display| format!("the token in {}: {why}", file.display());
    let text = std::fs::read_to_string(file).map_err(|why| named(&why))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(file).map_err(|why| named(&why))?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(named(&"others can read it (chmod 600)"));
        }
    }
    let token = text.trim();
    if token.len() < SHORTEST_TOKEN {
        return Err(named(&format_args!("it needs {SHORTEST_TOKEN} letters or more")));
    }
    Ok(token.to_owned())
}

const SHORTEST_TOKEN: usize = 24;

/// Whether a request brings `token` as its bearer. Every letter is compared,
/// so how long it takes says nothing.
fn brings(headers: &axum::http::HeaderMap, token: &str) -> bool {
    let brought = headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok());
    brought.and_then(|text| text.strip_prefix("Bearer ")).is_some_and(|brought| {
        let differs = brought.bytes().zip(token.bytes()).fold(0, |differs, (a, b)| differs | (a ^ b));
        brought.len() == token.len() && differs == 0
    })
}

/// How often the devices are ticked, as the window does: what a followed
/// clock said, and the control surfaces.
const DEVICES_EVERY: Duration = Duration::from_millis(4);

/// The control surfaces and the transport link ticked on a thread of their
/// own for as long as the process runs (a song of the setlist gone to while
/// following may load a session, so not on the server's tasks).
fn drive_devices(engine: Arc<Engine>) {
    let spawned = std::thread::Builder::new().name("engine devices".into()).spawn(move || {
        loop {
            engine.surface_tick();
            engine.link_tick(engine.midi_now_us());
            std::thread::sleep(DEVICES_EVERY);
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "no thread for the devices: nothing is followed over MIDI");
    }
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
        Err(why) => refused(StatusCode::UNPROCESSABLE_ENTITY, &action_surface::fault_of(&why)),
    }
}

/// A refusal as every front end answers it (`architect_surface::Fault`):
/// its class, words, what to read and whether to try again, the refusal's
/// own fields beside them.
fn refused(status: StatusCode, fault: &architect_surface::Fault) -> Response {
    (status, Json(action_surface::written(fault))).into_response()
}

/// Several actions as one step, all or nothing (`actions::Batch`):
/// answers the step's revision, or why it was refused and at which step.
async fn batch(State(engine): State<Arc<Engine>>, Json(body): Json<action_call::Value>) -> Response {
    match batched(&engine, body) {
        Ok(revision) => Json(json!({ "revision": revision })).into_response(),
        Err(why) => refused(StatusCode::UNPROCESSABLE_ENTITY, &action_surface::fault_of_batch(&why)),
    }
}

fn batched(engine: &Engine, body: action_call::Value) -> Result<u64, actions::BatchError> {
    engine.run_batch(actions::Batch::from_value(body)?)
}

/// A request as a front end sends it, run.
fn ran(engine: &Engine, body: action_call::Value) -> Result<Option<Value>, actions::Refusal> {
    let request = actions::Request::from_value(body)?;
    engine.run_from_outside(request)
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
    let template = studio_assembly::song_template(engine.project.clone(), engine.media.clone());
    let options = song_template::PrepareOptions::beside(path.display().to_string()).titled(engine.song_title());
    let prepared = template.prepare(options).map_err(refused_preparing)?;
    tracing::info!(path = %path.display(), actions = prepared.actions, chart = ?prepared.chart, notes = prepared.notes.len(), "prepared");
    answer["prepared"] = json!(prepared);
    Ok(answer)
}

/// Why preparing was refused, as the engine's refusals read: the
/// project's own, or the template's as an unreadable project.
fn refused_preparing(why: song_template::TemplateError) -> EngineError {
    match why {
        song_template::TemplateError::Refused(refused) => EngineError::Project(refused),
        other @ song_template::TemplateError::Template { .. } => {
            EngineError::Project(project::ProjectError::Project(project::ProjectRefusal::Unreadable {
                why: other.to_string(),
            }))
        }
    }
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

/// Whether a render's asker is still there: false once the request is dropped.
struct Wanted(Arc<AtomicBool>);

impl Drop for Wanted {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// Render on a thread that may block: it runs the whole graph, as fast as it can.
async fn render(State(engine): State<Arc<Engine>>, Json(body): Json<Value>) -> Response {
    let rate = f64::from(engine.config.rate.hz());
    let seconds = match body.get("seconds") {
        None => None,
        Some(seconds) => match seconds.as_f64().filter(|seconds| seconds.is_finite() && *seconds > 0.0) {
            Some(seconds) => Some(seconds),
            None => {
                let why = "give {\"seconds\": n}, more than 0, or nothing for the whole song";
                return refused(
                    StatusCode::BAD_REQUEST,
                    &architect_surface::Fault::new(architect_surface::Class::BadCall, why),
                );
            }
        },
    };
    let began = Instant::now();
    // Dropped with this request (its connection closed): the render stops
    // at its next chunk rather than running the song on unheard.
    let wanted = Wanted(Arc::new(AtomicBool::new(true)));
    let still = wanted.0.clone();
    let rendered = tokio::task::spawn_blocking(move || match seconds {
        Some(seconds) => engine
            .render_wav_while((seconds * rate) as u64, || still.load(Ordering::Relaxed))
            .map(|wav| (wav, seconds)),
        None => engine.render_song_wav().map(|(wav, frames)| (wav, frames as f64 / rate)),
    })
    .await;
    drop(wanted);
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
        Ok(Err(why)) => refused(
            StatusCode::CONFLICT,
            &architect_surface::Fault::new(architect_surface::Class::Conflict, why.to_string()),
        ),
        Err(panicked) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            &architect_surface::Fault::new(architect_surface::Class::Failed, panicked.to_string()),
        ),
    }
}

// ── MCP ─────────────────────────────────────────────────────────────────

/// The engine as the action surface's runner: every request through
/// `run_from_outside`.
struct Engined(Arc<Engine>);

impl action_surface::Runner for Engined {
    fn run(&self, request: actions::Request) -> Result<Option<Value>, actions::Refusal> {
        self.0.run_from_outside(request)
    }
}

/// What this binary does that no action does yet, as ops beside the
/// actions: opening a REAPER project or a description (and preparing it),
/// importing session text, running an offline engine on (`render`), and
/// the status line. Each is what its HTTP
/// route runs. They belong in `project_file` as actions; until they are,
/// an agent reaches them here.
struct Commands {
    engine: Arc<Engine>,
    ops: Vec<architect_surface::Op>,
}

impl Commands {
    fn new(engine: Arc<Engine>) -> Commands {
        use architect_surface::{Effect, Op};
        let path = |more: Value| {
            let mut properties = json!({ "path": { "type": "string", "description": "A path on the engine's machine." } });
            if let (Some(into), Some(from)) = (properties.as_object_mut(), more.as_object()) {
                into.extend(from.clone());
            }
            json!({ "type": "object", "properties": properties, "required": ["path"], "additionalProperties": false })
        };
        let ops = vec![
            Op::new(
                "engine.open",
                Effect::Changes,
                "Open a session folder (its history, with its .session text imported on top if it was edited since), or import a REAPER project (.rpp) or a project description (.json) as one step, answering what the file holds that the project can't yet. With `prepare`, then prepare it with the golden template as one more undo step.",
                path(json!({ "prepare": { "type": "boolean" } })),
            ),
            Op::new(
                "engine.import",
                Effect::Changes,
                "Import session text (a .session file): its differences from the project now, as one undo step.",
                path(json!({})),
            ),
            Op::new(
                "engine.render",
                Effect::Changes,
                "Run the engine `seconds` on (more than 0, at most an hour) as fast as it can, from where it is, as the offline output renders: an offline engine's time moves only while it renders, so play and render to hear or light what's programmed (`lights_read.frame` then reads the lights). The audio isn't returned; `/render` gives it as a WAV.",
                json!({ "type": "object", "properties": { "seconds": { "type": "number", "exclusiveMinimum": 0, "maximum": 3600 } }, "required": ["seconds"], "additionalProperties": false }),
            ),
            Op::new(
                "engine.status",
                Effect::Reads,
                "Where the playhead is, whether it's playing, the tempo, the loop, the project's size, and the audio device.",
                json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            ),
        ];
        Commands { engine, ops }
    }
}

impl architect_surface::Surface for Commands {
    fn ops(&self) -> &[architect_surface::Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, architect_surface::Fault> {
        let name = self.op(op)?.name.clone();
        let path = std::path::PathBuf::from(args["path"].as_str().unwrap_or_default());
        let done = match name.as_str() {
            "engine.status" => return Ok(status_of(&self.engine)),
            "engine.render" => return rendered_op(&self.engine, &args),
            "engine.open" if args["prepare"] == json!(true) => opened_prepared(&self.engine, &path),
            "engine.open" => opened(&self.engine, &path),
            "engine.import" => imported(&self.engine, &path),
            other => unreachable!("{other} is in the list"),
        };
        done.map_err(|why| architect_surface::Fault::refused(&why))
    }
}

/// The `engine.render` op: `seconds` of the engine run (its audio
/// dropped), answered with how long that took.
fn rendered_op(engine: &Engine, args: &Value) -> Result<Value, architect_surface::Fault> {
    let rate = f64::from(engine.config.rate.hz());
    let seconds = args["seconds"]
        .as_f64()
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds <= 3600.0)
        .ok_or_else(|| architect_surface::Fault::refused(&"give {\"seconds\": n}, more than 0 and at most 3600"))?;
    let began = Instant::now();
    engine
        .render_wav((seconds * rate) as u64)
        .map_err(|why| architect_surface::Fault::refused(&why.to_string()))?;
    Ok(json!({ "seconds": seconds, "render_ms": began.elapsed().as_secs_f64() * 1_000.0 }))
}

/// Studio's MCP server over this engine (`studio-mcp`): every action a
/// tool in a set, search, describe, run, batch (one undo step), watch,
/// reads as resources, refusals structured; and this binary's commands.
pub fn mcp_server(engine: Arc<Engine>) -> studio_mcp::Server {
    let actions: Arc<dyn architect_surface::Surface> =
        Arc::new(action_surface::ActionSurface::new(Engined(engine.clone()), session::Author::LOCAL));
    let commands: Arc<dyn architect_surface::Surface> = Arc::new(Commands::new(engine));
    let lighting: Arc<dyn architect_surface::Surface> = Arc::new(lighting_lens::Lens::new(actions.clone()));
    studio_mcp::server(Arc::new(architect_surface::Joined::new(vec![actions, commands, lighting])), None)
}

/// Streamable HTTP at `/mcp`: each POST one JSON-RPC message answered with
/// JSON (`Mcp-Session-Id` kept), a web page's origin refused. The server
/// runs the engine's calls on a blocking thread.
async fn mcp(
    State(server): State<Arc<studio_mcp::Server>>,
    method: axum::http::Method,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let request = studio_mcp::HttpRequest {
        method: method.to_string(),
        headers: headers
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned())))
            .collect(),
        body: body.to_vec(),
    };
    let reply = match tokio::task::spawn_blocking(move || server.handle_http(request)).await {
        Ok(reply) => reply,
        Err(panicked) => return (StatusCode::INTERNAL_SERVER_ERROR, panicked.to_string()).into_response(),
    };
    let mut response = (
        StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        reply.body,
    )
        .into_response();
    for (name, value) in reply.headers {
        if let (Ok(name), Ok(value)) = (axum::http::HeaderName::try_from(name), axum::http::HeaderValue::try_from(value)) {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::{Options, brings, is_from_here, others_reach, token_in};
    use axum::http::{HeaderMap, HeaderName, header};
    use std::path::PathBuf;

    fn parsed(args: &[&str]) -> Options {
        Options::parse(&args.iter().map(ToString::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn plugins_are_hosted_from_the_folders_named_and_not_without_them() {
        let joined = std::env::join_paths(["/a/clap", "/b/clap"]).expect("no separator in them");
        let hosting = parsed(&["--output", "offline", "--plugins", joined.to_str().expect("text")]);
        assert_eq!(hosting.plugins, Some(vec![PathBuf::from("/a/clap"), PathBuf::from("/b/clap")]));
        assert_eq!(parsed(&["--output", "offline"]).plugins, None);
    }

    #[test]
    fn an_offline_engine_plays_in_the_offline_block_unless_told_another() {
        assert_eq!(
            parsed(&["--output", "offline"]).config.block_frames,
            studio_engine::OFFLINE_BLOCK_FRAMES
        );
        assert_eq!(parsed(&["--output", "offline", "--block", "256"]).config.block_frames, 256);
        assert_eq!(
            parsed(&[]).config.block_frames,
            studio_engine::Config::default().block_frames,
            "live: as it was"
        );
    }

    #[test]
    fn it_listens_on_this_computer_alone_unless_told_another_address() {
        assert_eq!(others_reach(crate::DEFAULT_ADDR), Ok(false));
        assert_eq!(others_reach("0.0.0.0:0"), Ok(true));
        assert_eq!(others_reach("[::1]:0"), Ok(false));
    }

    #[test]
    fn an_address_others_can_reach_is_served_only_with_a_token() {
        let why = super::serve(parsed(&["--output", "offline", "--addr", "0.0.0.0:0"]), std::time::Instant::now());
        assert!(why.expect_err("no token was named").contains("--token-file"));
    }

    #[test]
    fn a_token_is_brought_whole_or_not_at_all() {
        let token = "a-made-up-token-of-some-length";
        let bearer = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, value.parse().expect("a header"));
            brings(&headers, token)
        };
        assert!(bearer(&format!("Bearer {token}")));
        for other in [token, "Bearer ", "Bearer a-made-up-token", "Bearer a-made-up-token-of-some-lengtH"] {
            assert!(!bearer(other), "{other}");
        }
        assert!(!bearer(&format!("Bearer {token}s")));
        assert!(!brings(&HeaderMap::new(), token));
    }

    #[cfg(unix)]
    #[test]
    fn a_token_is_read_from_a_file_of_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let file = std::env::temp_dir().join(format!("studio-engine-token-{}", std::process::id()));
        let token = "a-made-up-token-of-some-length";
        let keep = |text: &str, mode| {
            std::fs::write(&file, text).expect("written");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).expect("its mode");
            token_in(&file)
        };
        assert_eq!(keep(&format!("{token}\n"), 0o600).as_deref(), Ok(token));
        let others = keep(token, 0o644).expect_err("others can read it");
        assert!(!others.contains(token), "what's wrong is said without the token");
        assert!(keep("short", 0o600).is_err());
        std::fs::remove_file(&file).expect("removed");
        assert!(token_in(&file).is_err());
    }

    #[test]
    fn a_page_of_another_site_is_not_from_here() {
        let asked = |what: &[(HeaderName, &str)]| {
            let headers = what.iter().map(|(name, value)| (name.clone(), value.parse().expect("a header")));
            is_from_here(&headers.collect::<HeaderMap>(), "studio-rack:7410")
        };
        for host in ["127.0.0.1:7410", "localhost:7410", "[::1]:7410", "LOCALHOST", "studio-rack:7410"] {
            assert!(asked(&[(header::HOST, host)]), "{host}");
        }
        assert!(asked(&[
            (header::HOST, "localhost:7410"),
            (header::ORIGIN, "http://localhost:8080")
        ]));
        // Its own name pointed at this computer, and one asking across sites.
        assert!(!asked(&[(header::HOST, "elsewhere.example:7410")]));
        assert!(!asked(&[(header::HOST, "127.0.0.1.elsewhere.example")]));
        for origin in ["https://elsewhere.example", "null"] {
            assert!(!asked(&[(header::HOST, "localhost:7410"), (header::ORIGIN, origin)]), "{origin}");
        }
    }
}
