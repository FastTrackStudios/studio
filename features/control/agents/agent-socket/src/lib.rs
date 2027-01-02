//! A running Studio, reached from outside its process (#1062's wire): the
//! control socket an agent's tools act through, on the session the owner is
//! looking at.
//!
//! **Where.** Each Studio that serves it lays, in the user's private runtime
//! folder (`$XDG_RUNTIME_DIR/fts-studio`, else `<tmp>/fts-studio-<uid>`,
//! `0700`):
//! - `control-<pid>.sock`, a Unix socket (`0600`);
//! - `control-<pid>.json` (`0600`): who it is ([`Card`]: the process, its
//!   session folder, when it started) and the **pass** a client must bring.
//!   The pass is read from this file and never goes on a command line, in
//!   an environment variable or in a log.
//!
//! [`find`] picks the newest Studio that answers (or the one serving a
//! given session folder).
//!
//! **The wire.** Newline JSON. A client's first line is `{"hello": {"pass":
//! "…"}}`, answered `{"hello": {"app", "pid", "folder", "windows"}}` or
//! refused and closed. After that, each line is a request with an `id`, and
//! its answer carries the same `id` with `ok`, `refused` (an
//! `actions::Refusal`) or `error` (words):
//! - `{"id", "run": {"action": "mixer.set_volume", …}, "by": {…}, "window": 0}`:
//!   run an action (its author beside it), in a window if one is named or
//!   there is one, as a press would; with `"song": "<title | entry id |
//!   folder>"` beside it, run on that song instead of the open one, by the
//!   engine ([`Host::run_on`]): the open song, its windows, the transport
//!   and an outside player are left as they are;
//! - `{"id", "windows": {}}`: the windows open, and what each shows;
//! - `{"id", "look": {"window", "width", "height", "picture"}}`: what a
//!   window shows: its anchors and, asked for, a picture (PNG, base64).
//!
//! **What serves it** is a [`Host`]: in the app, the windows' frame loops
//! (each request taken in on the next frame, as a press is) and the engine
//! for what no window serves. The client side is a [`Runner`] for the
//! action surface ([`Client`]), so `studio mcp` and `studio do` act through
//! the same table as everything else.

use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use action_surface::Runner;
use actions::{ActionError, Refusal, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The user's private runtime folder for Studio's sockets (made or not).
pub fn runtime_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("fts-studio"),
        None => std::env::temp_dir().join(format!("fts-studio-{}", me())),
    }
}

fn me() -> u32 {
    // SAFETY: getuid has no preconditions and can't fail.
    unsafe { libc::getuid() }
}

/// `folder` made `0700` if it isn't there; refused if it's another user's
/// or open to others.
pub fn private_folder(folder: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).recursive(true).create(folder) {
        Ok(()) => {}
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
        Err(why) => return Err(why),
    }
    let metadata = fs::symlink_metadata(folder)?;
    if metadata.uid() != me() || !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} isn't this user's private folder", folder.display()),
        ));
    }
    Ok(())
}

/// Who a control socket belongs to, as its card file says.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub app: String,
    pub pid: u32,
    pub socket: PathBuf,
    /// The session folder it hosts, if it has one.
    #[serde(default)]
    pub folder: Option<PathBuf>,
    /// Seconds since 1970 when it started serving.
    pub started: u64,
    /// The pass. Never printed: [`Card`]'s `Debug` leaves it out.
    pass: String,
    /// The agent it was made for ([`Passes::make`]); none: the app's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

impl std::fmt::Debug for Card {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Card")
            .field("app", &self.app)
            .field("pid", &self.pid)
            .field("socket", &self.socket)
            .field("folder", &self.folder)
            .field("started", &self.started)
            .field("agent", &self.agent)
            .finish_non_exhaustive()
    }
}

impl Card {
    /// The card beside `socket` (`control-<pid>.json`).
    pub fn path_for(socket: &Path) -> PathBuf {
        socket.with_extension("json")
    }

    /// Written at `path`, this user's alone, in one piece.
    fn write(&self, path: &Path) -> io::Result<()> {
        let written = path.with_extension("json.new");
        {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&written)?;
            file.write_all(&serde_json::to_vec(self).map_err(io::Error::other)?)?;
        }
        fs::rename(&written, path)
    }

    /// The card of the pass made for `agent`, beside this one. Not named as
    /// an app's is: nobody looking for one takes it for another Studio.
    fn path_of_agent(&self, agent: &str) -> PathBuf {
        let name: String = agent.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        self.socket.with_file_name(format!("agent-{}-{name}.json", self.pid))
    }

    /// Read a card, refused if it isn't this user's alone.
    pub fn read(path: &Path) -> io::Result<Card> {
        let metadata = fs::metadata(path)?;
        if metadata.uid() != me() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is open to others: not trusted", path.display()),
            ));
        }
        serde_json::from_slice(&fs::read(path)?).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))
    }
}

/// Who makes a call, when it says: an agent, by the name on its pass, else
/// by the one it's called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub name: std::sync::Arc<str>,
}

/// What answers requests: the app's windows and engine.
pub trait Host: Send + Sync {
    /// The passes made for agents, and who was stopped: the app's, so a
    /// window can show and change them. None: this socket keeps its own.
    fn passes(&self) -> Option<Arc<Passes>> {
        None
    }
    /// This host as `agent` reaches it: what it does is that agent's. None:
    /// it makes no difference here.
    fn acting(&self, agent: &Agent) -> Option<Box<dyn Host>> {
        let _ = agent;
        None
    }
    /// Run `request` in `window` (or wherever it belongs, when `None`).
    fn run(&self, window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal>;
    /// Run `request` on the song `song` names (a setlist entry's title or
    /// id, or its session folder), open or not, leaving the open song, the
    /// transport and an outside player as they are.
    fn run_on(&self, song: &str, request: Request) -> Result<Option<Value>, Refusal> {
        let _ = song;
        Err(Refusal::Action(ActionError::NotServed {
            name: format!("{} on another song", request.action.name()),
        }))
    }
    /// Why an agent's request called `name` isn't done now, one that may
    /// change the song or what plays, or end what the owner began: somebody
    /// listens. `action` is what it asks, where it is an action taken as it
    /// is written. None when it may be.
    fn held(&self, name: &str, action: Option<&actions::Action>) -> Option<Refusal> {
        let _ = (name, action);
        None
    }
    fn settings(&self, _args: &Value) -> Result<Value, String> {
        Err("Device settings unavailable".into())
    }
    /// Write the running application's prepared programme.
    fn deliver_album(&self, _args: &Value) -> Result<Value, String> {
        Err("No prepared album".into())
    }
    /// The open song's tempo taken from its recording.
    fn recorded_tempo(&self, _window: Option<usize>, _args: &Value) -> Result<Value, String> {
        Err("This host cannot listen for a tempo".into())
    }
    /// Copy files into the open song as one edit.
    fn insert_media(&self, _window: Option<usize>, _args: &Value) -> Result<Value, String> {
        Err("This host cannot insert media".into())
    }
    fn master_history(&self) -> Result<Value, String> {
        Err("No master history".into())
    }
    fn align_tracks(&self, _window: Option<usize>, _args: &Value) -> Result<Value, String> {
        Err("Track alignment unavailable".into())
    }
    fn transfer_items(&self, _window: Option<usize>, _args: &Value) -> Result<Value, String> {
        Err("Item transfer unavailable".into())
    }
    fn replace_inserts(&self, _window: Option<usize>, _args: &Value) -> Result<Value, String> {
        Err("Insert replacement unavailable".into())
    }
    fn freeze(&self, _window: Option<usize>, _track: u64, _tail: Option<f64>) -> Result<Value, String> {
        Err("This host has no track freeze".into())
    }
    /// The windows open: `[{"window": 0, "name", "screenset", …}]`.
    fn windows(&self) -> Value;
    /// What `window` shows ([`Look`]).
    fn look(&self, window: Option<usize>, look: Look) -> Result<Value, String>;
    /// `pointing`'s steps done by the pointer in `window`'s arrangement (or its mixer, its MIDI editor), as
    /// the mouse does them there: what each committed, and how long it took.
    fn point(&self, window: Option<usize>, pointing: Pointing) -> Result<Value, String> {
        let _ = (window, pointing);
        Err("this app has no window to point in".into())
    }
}

/// What a pointer does in a window's arrangement, mixer or MIDI editor (`session point`), in
/// order: each step's target in timeline terms or window pixels
/// (`timeline_view_model::pointing::Target`'s words: `x,y`,
/// `t=8.5,track=3`, `bar=5,ruler`, `item:110`, `item[name=Kick Intro]`,
/// `mixer.fader[track=Bass]`, `midi.note[pitch=60]`).
///
/// Pointer input is the window's own view input, not a document action: a
/// press means something only against what one window draws, so it isn't
/// in the action catalog. What it commits is (each step's `committed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pointing {
    /// The keys held through every step: `shift`, `ctrl`, `alt`, `meta`.
    #[serde(default)]
    pub held: Vec<String>,
    pub steps: Vec<PointStep>,
}

/// One step of a [`Pointing`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum PointStep {
    /// Moved over `at` and pressed there: `button` `left` (none), `middle`
    /// or `right`; `clicks` 2 a double-click.
    Press {
        at: String,
        #[serde(default)]
        button: Option<String>,
        #[serde(default = "one_click")]
        clicks: u8,
    },
    /// Moved to `to` over `ms`, in `steps` moves (none: one each 16 ms).
    Move {
        to: String,
        #[serde(default)]
        steps: Option<u32>,
        #[serde(default = "move_ms")]
        ms: u64,
    },
    /// Let go, where the pointer is unless `at` says.
    Release {
        #[serde(default)]
        at: Option<String>,
    },
    /// The wheel turned `lines` down (and `across` right), where the
    /// pointer is unless `at` says.
    Wheel {
        #[serde(default)]
        at: Option<String>,
        lines: f64,
        #[serde(default)]
        across: f64,
    },
    /// Nothing for `ms`.
    Wait { ms: u64 },
}

fn one_click() -> u8 {
    1
}

/// How long a move takes when not said: long enough to be seen.
pub const MOVE_MS: u64 = 200;

fn move_ms() -> u64 {
    MOVE_MS
}

impl PointStep {
    /// The moves a [`PointStep::Move`] makes: as said, else one a frame (16 ms).
    #[must_use]
    pub fn moves(steps: Option<u32>, ms: u64) -> u32 {
        steps.unwrap_or_else(|| u32::try_from(ms / 16).unwrap_or(u32::MAX)).max(1)
    }
}

/// How `session point` is used.
pub const POINT_USAGE: &str = "point [--held shift,ctrl,alt,meta] \
(--press T [--button left|middle|right] [--clicks 2] | --move T [--steps N] [--ms N] | --release [T] | \
--drag FROM TO [--steps N] [--ms N] | --wheel LINES[,ACROSS] [--over T] | --wait MS)… [--window N]: \
T is `x,y` (window points: the lanes, the strips, the MIDI editor or anywhere else in the window), `t=8.5,track=3` (`track=Bass`, `bar=5`, `ruler`, `down=0.9`), an anchor id (`item:110`) or `kind[field=value]` (`mixer.fader[track=Bass]` on the mixer, `midi.note[pitch=60,at=bar 3]` or `midi.empty[pitch=64,t=2.5]` in the MIDI editor) or an element of the window by its attributes (`[data-title-drag=tempo]`, `[data-switch=mute]`, `dom:<selector>`)";

impl Pointing {
    /// The steps a command line asks for ([`POINT_USAGE`]), in its order;
    /// `--window`, `--socket` and `--session` (the connection's) passed over.
    ///
    /// # Errors
    /// A flag that isn't one, or one missing its value.
    pub fn from_args(args: &[String]) -> Result<Pointing, String> {
        let mut pointing = Pointing {
            held: Vec::new(),
            steps: Vec::new(),
        };
        let mut words = args.iter().map(String::as_str).peekable();
        let missing = |flag: &str| format!("{flag} needs a value: {POINT_USAGE}");
        while let Some(word) = words.next() {
            let mut value = || words.next().map(str::to_owned).ok_or_else(|| missing(word));
            match word {
                "--window" | "--socket" | "--session" => {
                    value()?;
                }
                "--held" => pointing.held.extend(
                    value()?
                        .split(',')
                        .map(|key| key.trim().to_lowercase())
                        .filter(|key| !key.is_empty()),
                ),
                "--press" => pointing.steps.push(PointStep::Press {
                    at: value()?,
                    button: None,
                    clicks: 1,
                }),
                "--move" => pointing.steps.push(PointStep::Move {
                    to: value()?,
                    steps: None,
                    ms: MOVE_MS,
                }),
                "--drag" => {
                    let (from, to) = (value()?, words.next().map(str::to_owned).ok_or_else(|| missing("--drag FROM"))?);
                    pointing.steps.push(PointStep::Press {
                        at: from,
                        button: None,
                        clicks: 1,
                    });
                    pointing.steps.push(PointStep::Move {
                        to,
                        steps: None,
                        ms: MOVE_MS,
                    });
                    pointing.steps.push(PointStep::Release { at: None });
                }
                "--release" => {
                    let at = words.next_if(|next| !next.starts_with("--")).map(str::to_owned);
                    pointing.steps.push(PointStep::Release { at });
                }
                "--wheel" => {
                    let said = value()?;
                    let (lines, across) = said.split_once(',').unwrap_or((&said, "0"));
                    let number = |n: &str| n.trim().parse::<f64>().map_err(|_| format!("--wheel {said}: lines down[,across]"));
                    pointing.steps.push(PointStep::Wheel {
                        at: None,
                        lines: number(lines)?,
                        across: number(across)?,
                    });
                }
                "--wait" => {
                    let ms = value()?;
                    pointing.steps.push(PointStep::Wait {
                        ms: ms.parse().map_err(|_| format!("--wait {ms}: milliseconds"))?,
                    });
                }
                // What changes the step before it.
                "--button" | "--clicks" | "--steps" | "--ms" | "--over" => {
                    let said = value()?;
                    let number = |n: &str| n.parse::<u64>().map_err(|_| format!("{word} {n}: a whole number"));
                    // `--drag` ends with its release: its move is the one before.
                    let last = match (word, pointing.steps.as_slice()) {
                        ("--steps" | "--ms", [.., PointStep::Move { .. }, PointStep::Release { at: None }]) => pointing.steps.len() - 2,
                        _ => pointing
                            .steps
                            .len()
                            .checked_sub(1)
                            .ok_or_else(|| format!("{word} changes the step before it: {POINT_USAGE}"))?,
                    };
                    match (word, &mut pointing.steps[last]) {
                        ("--button", PointStep::Press { button, .. }) => *button = Some(said),
                        ("--clicks", PointStep::Press { clicks, .. }) => *clicks = u8::try_from(number(&said)?).unwrap_or(2),
                        ("--steps", PointStep::Move { steps, .. }) => *steps = Some(u32::try_from(number(&said)?).unwrap_or(u32::MAX)),
                        ("--ms", PointStep::Move { ms, .. }) => *ms = number(&said)?,
                        ("--over", PointStep::Wheel { at, .. }) => *at = Some(said),
                        _ => {
                            return Err(format!(
                                "{word} follows the step it changes (--button and --clicks a press, --steps and --ms a move or a drag, --over a wheel)"
                            ));
                        }
                    }
                }
                other => return Err(format!("{other}? {POINT_USAGE}")),
            }
        }
        if pointing.steps.is_empty() {
            return Err(format!("nothing to do: {POINT_USAGE}"));
        }
        Ok(pointing)
    }
}

/// What a look asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// A picture (PNG), not only the elements.
    #[serde(default = "yes")]
    pub picture: bool,
    /// The elements on screen (attributes, text, box): the anchor tree.
    #[serde(default)]
    pub elements: bool,
    /// Only this element: a selector of its attributes
    /// (`[data-anchor=mixer]`, `[data-strip][data-track-name=Bass]`).
    #[serde(default)]
    pub anchor: Option<String>,
    /// Only this region, in the window's points: `[x, y, width, height]`.
    #[serde(default)]
    pub crop: Option<[f64; 4]>,
    /// Scaled down by this much (0 to 1; 1 is the window's own pixels).
    #[serde(default)]
    pub scale: Option<f64>,
    /// Drawn from its state at this many pixels a point (1 to 4; 2: a
    /// retina display's), laid out as at 1. None: 1.
    #[serde(default)]
    pub density: Option<f64>,
    /// The size to draw at where a window has none of its own to give (a
    /// headless one): points.
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    /// Pressed first, in order, in the window drawn again from its state
    /// (never the window on screen): each a selector of its attributes, held
    /// for `@<ms>` when given (`[data-console-act=Hit]@400`). What they do
    /// is done for real (the engine, the lights); the picture and elements
    /// are of the drawn window after them, and `pressed` says how long each
    /// took.
    #[serde(default)]
    pub press: Vec<String>,
    #[serde(flatten)]
    pub framing: Framing,
    /// What's drawn at this point of the window (points, as `crop`'s): each
    /// thing of the song there, topmost first, and the second and the bar.
    #[serde(default)]
    pub at: Option<[f64; 2]>,
    /// The views there are to ask for, and the themes.
    #[serde(default)]
    pub views: bool,
}

/// One view of the song, framed as asked and drawn apart: the window on
/// screen keeps its screenset, its zoom, its tracks and its theme.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Framing {
    /// A screenset by its name (`Mix`) or its number key.
    #[serde(default)]
    pub view: Option<String>,
    /// This much of the song across the arrangement: `{"bars": {"first":
    /// 17, "last": 24}}`, `{"seconds": {"from": 8, "to": 12.5}}` or
    /// `{"section": {"name": "Chorus", "nth": 2}}`.
    #[serde(default)]
    pub span: Option<timeline::SpanAsk>,
    /// Only these tracks, as tall as fits.
    #[serde(default)]
    pub tracks: Option<Vec<TrackNamed>>,
    /// `pack` or `pack/theme`.
    #[serde(default)]
    pub theme: Option<String>,
}

impl Framing {
    /// Whether it asks for anything the window itself may not show.
    #[must_use]
    pub fn asks(&self) -> bool {
        *self != Framing::default()
    }
}

/// A track by its id or its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TrackNamed {
    Id(u64),
    Name(String),
}

impl std::fmt::Display for TrackNamed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrackNamed::Id(id) => write!(f, "{id}"),
            TrackNamed::Name(name) => write!(f, "called {name}"),
        }
    }
}

fn yes() -> bool {
    true
}

impl Default for Look {
    fn default() -> Look {
        Look {
            picture: true,
            elements: false,
            anchor: None,
            crop: None,
            scale: None,
            density: None,
            width: None,
            height: None,
            press: Vec::new(),
            framing: Framing::default(),
            at: None,
            views: false,
        }
    }
}

/// A control socket being served; dropping it stops it and takes its
/// socket and card away.
pub struct Serving {
    socket: PathBuf,
    card: PathBuf,
}

impl Serving {
    pub fn socket(&self) -> &Path {
        &self.socket
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        // Ours, by name: this process's socket and card.
        let _ = fs::remove_file(&self.socket);
        let _ = fs::remove_file(&self.card);
    }
}

/// Serve `host` on a control socket in `folder` (the runtime folder:
/// [`runtime_path`]), named for this process; `session` is the folder the
/// app hosts, written on its card.
pub fn serve(host: Arc<dyn Host>, app: &str, folder: &Path, session: Option<&Path>) -> io::Result<Serving> {
    private_folder(folder)?;
    clear_dead(folder);
    let pid = std::process::id();
    let socket = folder.join(format!("control-{pid}.sock"));
    // A socket left by an earlier process with this pid: nobody answers it.
    if socket.exists() && UnixStream::connect(&socket).is_err() {
        fs::remove_file(&socket)?;
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    let card = Card {
        app: app.to_owned(),
        pid,
        socket: socket.clone(),
        folder: session.map(Path::to_path_buf),
        started: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
        pass: mint()?,
        agent: None,
    };
    let card_path = Card::path_for(&socket);
    card.write(&card_path)?;
    let gate = Arc::new(Gate {
        passes: host.passes().unwrap_or_default(),
        card,
    });
    let hello = json!({ "app": app, "pid": pid, "folder": session });
    std::thread::Builder::new().name("control socket".into()).spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (host, gate, hello) = (host.clone(), gate.clone(), hello.clone());
            let spawned = std::thread::Builder::new().name("control client".into()).spawn(move || {
                // A client that goes away mid-answer is nothing to report.
                let _ = answer(stream, &*host, &gate, hello);
            });
            if spawned.is_err() {
                tracing::warn!("a control client couldn't be given a thread");
            }
        }
    })?;
    Ok(Serving { socket, card: card_path })
}

/// Whether process `pid` is running (or is someone else's: not ours to
/// judge). Only a process that isn't there at all is gone.
pub fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 only asks whether the process exists; nothing is sent.
    let asked = unsafe { libc::kill(pid, 0) };
    asked == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// The control sockets and cards in `folder` left by processes that are
/// gone (a Studio killed before it could take its own away), removed: only
/// `control-<pid>.sock`, `.json` and `.json.new`, and the passes it made
/// (`agent-<pid>-<name>.json`), whose pid isn't running.
/// Answers how many were removed.
pub fn clear_dead(folder: &Path) -> usize {
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    let mut removed = 0;
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let agents = name.starts_with("agent-");
        let Some(rest) = name.strip_prefix("control-").or_else(|| name.strip_prefix("agent-")) else {
            continue;
        };
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let suffix = &rest[digits.len()..];
        let ours = matches!(suffix, ".sock" | ".json" | ".json.new")
            || (agents && suffix.starts_with('-') && (suffix.ends_with(".json") || suffix.ends_with(".json.new")));
        if !ours {
            continue;
        }
        let Ok(pid) = digits.parse::<u32>() else { continue };
        if pid != std::process::id() && !alive(pid) && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn mint() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|why| io::Error::other(why.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether `offered` is `pass`, in time that doesn't depend on where they differ.
fn opens(pass: &str, offered: &str) -> bool {
    pass.len() == offered.len() && pass.bytes().zip(offered.bytes()).fold(0u8, |differ, (a, b)| differ | (a ^ b)) == 0
}

/// A client's requests run, and the history step it opened, if one is open:
/// when the client goes with it open (it ended, crashed, was stopped), the
/// step is ended for it, kept and called unfinished, so nobody else's edits
/// join it.
struct OpenSteps<'h> {
    host: &'h dyn Host,
    /// The host as the agent it's for reaches it ([`Host::acting`]).
    acting: Option<Box<dyn Host>>,
    /// One for each song or window it has one open in.
    open: Vec<Opened>,
}

struct Opened {
    name: String,
    by: session::Author,
    window: Option<usize>,
    song: Option<String>,
}

impl OpenSteps<'_> {
    fn host(&self) -> &dyn Host {
        self.acting.as_deref().unwrap_or(self.host)
    }

    fn run(&mut self, window: Option<usize>, song: Option<&str>, request: Request) -> Result<Option<Value>, Refusal> {
        use history::HistoryAction::{BeginHistoryStep, EndHistoryStep};
        let by = request.by;
        let step = match &request.action {
            actions::Action::ProjectHistory(step) => Some(step.clone()),
            _ => None,
        };
        let ran = match song {
            Some(song) => self.host().run_on(song, request),
            None => self.host().run(window, request),
        };
        match step {
            Some(step @ (BeginHistoryStep { .. } | EndHistoryStep { .. })) if ran.is_ok() => {
                self.open.retain(|open| open.window != window || open.song.as_deref() != song);
                if let BeginHistoryStep { name, .. } = step {
                    self.open.push(Opened {
                        name,
                        by,
                        window,
                        song: song.map(str::to_owned),
                    });
                }
            }
            _ => {}
        }
        ran
    }
}

impl Drop for OpenSteps<'_> {
    fn drop(&mut self) {
        for Opened { name, by, window, song } in std::mem::take(&mut self.open) {
            let end = history::HistoryAction::EndHistoryStep {
                discard_if_exclusive: false,
                name: name.clone(),
                unfinished: true,
            };
            if let Err(why) = self.run(window, song.as_deref(), Request { by, action: end.into() }) {
                // Closed already (it was left too long, or its song is shut).
                tracing::info!(%name, %why, "a client went with a history step open, and it couldn't be ended");
            }
        }
    }
}

/// Who is let in, and to do what.
struct Gate {
    passes: Arc<Passes>,
    card: Card,
}

impl Gate {
    /// Who `offered` lets in: with the app's own card, or an agent with the
    /// pass made for it.
    fn lets_in(&self, offered: &str) -> Option<Standing> {
        if opens(&self.card.pass, offered) {
            return Some(Standing::Card);
        }
        self.passes.whose(offered).map(Standing::Agent)
    }

    /// `asked` of the passes: `{"make": {"agent", "scope", "lasts_s"}}` (the
    /// file its card is in), `{"stop": name}`, `{"let_in": name}`, or none
    /// of them: the passes there are.
    fn of_passes(&self, asked: &Value) -> Result<Value, String> {
        if let Some(make) = asked.get("make") {
            let agent = make["agent"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or("a pass is made for an agent, by its name")?;
            let scope = match make.get("scope") {
                None | Some(Value::Null) => Scope::Edit,
                Some(scope) => serde_json::from_value(scope.clone()).map_err(|_| format!("{scope} isn't look, play, edit or all"))?,
            };
            let secret = self
                .passes
                .make(agent, scope, make["lasts_s"].as_u64())
                .map_err(|why| why.to_string())?;
            let file = self.card.path_of_agent(agent);
            let card = Card {
                pass: secret,
                agent: Some(agent.to_owned()),
                ..self.card.clone()
            };
            card.write(&file).map_err(|why| format!("{}: {why}", file.display()))?;
            return Ok(json!({ "agent": agent, "scope": scope, "card": file }));
        }
        if let Some(agent) = asked["stop"].as_str() {
            self.passes.stop(agent);
            // Its card opens nothing now. Gone already: as good.
            let _ = fs::remove_file(self.card.path_of_agent(agent));
        } else if let Some(agent) = asked["let_in"].as_str() {
            self.passes.let_in(agent);
        }
        Ok(json!({ "passes": self.passes.all(), "stopped": self.passes.stopped() }))
    }
}

/// Why the action `run` asks for isn't done for an agent now, if `host` holds
/// it. Every agent's action comes by here, and it's the catalog that says
/// which may pass ([`actions::Entry::leaves_the_sound`]). One whose arguments
/// are wrong (`parsed`) is told of this first: they don't matter yet.
fn held(host: &dyn Host, run: &Value, parsed: Result<&actions::Action, &ActionError>) -> Option<Refusal> {
    let entry = match parsed {
        Ok(action) => action.entry(),
        // A name that isn't an action's is refused as that.
        Err(_) => actions::entry_named(run["action"].as_str()?)?,
    };
    (!entry.leaves_the_sound())
        .then(|| host.held(&entry.name.to_string(), parsed.ok()))
        .flatten()
}

/// What a request that is no action is called, when it may change the song
/// or the app.
fn edit_named(request: &Value) -> Option<&str> {
    const BESIDE: &[&str] = &["id", "window", "song", "as", "tail", "thaw", "passes"];
    let named = request.as_object()?.keys().find(|key| !BESIDE.contains(&key.as_str()))?;
    (Scope::of_request(request) >= Scope::Edit).then_some(named)
}

/// One client: its hello, then each request answered in turn.
fn answer(stream: UnixStream, host: &dyn Host, gate: &Gate, mut hello: Value) -> io::Result<()> {
    let mut out = stream.try_clone()?;
    let mut lines = BufReader::new(stream).lines();
    let first: Value = lines
        .next()
        .transpose()?
        .and_then(|line| serde_json::from_str(&line).ok())
        .unwrap_or(Value::Null);
    let Some(standing) = first["hello"]["pass"].as_str().and_then(|offered| gate.lets_in(offered)) else {
        writeln!(out, "{}", json!({ "refused": "a control client brings the pass from its card" }))?;
        return Ok(());
    };
    hello["windows"] = host.windows();
    writeln!(out, "{}", json!({ "hello": hello }))?;
    // Closed when this client goes, however it goes.
    let mut steps = OpenSteps {
        host,
        acting: None,
        open: Vec::new(),
    };
    let mut agent: Option<Agent> = None;
    for line in lines {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(why) => {
                writeln!(out, "{}", json!({ "id": null, "error": format!("not JSON: {why}") }))?;
                continue;
            }
        };
        let id = request["id"].clone();
        let window = request["window"].as_u64().map(|window| window as usize);
        let song = request["song"].as_str().filter(|song| !song.trim().is_empty());
        let named = match &standing {
            Standing::Agent(name) => Some(name.as_str()),
            Standing::Card => request["as"].as_str().map(str::trim).filter(|name| !name.is_empty()),
        };
        if agent.as_ref().map(|agent| &*agent.name) != named {
            agent = named.map(|name| Agent { name: name.into() });
            steps.acting = agent.as_ref().and_then(|agent| host.acting(agent));
        }
        // An action says what it needs itself, below.
        if request.get("run").is_none()
            && let Err(why) = gate.passes.check(&standing, named, Scope::of_request(&request))
        {
            writeln!(out, "{}", json!({ "id": id, "error": why.to_string() }))?;
            continue;
        }
        if request.get("run").is_none()
            && let Some(name) = edit_named(&request)
            && let Some(why) = host.held(name, None)
        {
            writeln!(out, "{}", json!({ "id": id, "error": why.to_string() }))?;
            continue;
        }
        let reply = if let Some(run) = request.get("run") {
            // The action alone, its author beside it (an action may have a
            // field called `by` of its own).
            let by = serde_json::from_value::<session::Author>(request["by"].clone()).unwrap_or(session::Author::LOCAL);
            let parsed = serde_json::from_value::<action_call::Value>(run.clone())
                .map_err(|why| ActionError::BadArguments {
                    name: "run".into(),
                    why: why.to_string(),
                })
                .and_then(actions::Action::from_value)
                .map(|action| Request { by, action });
            let held = held(host, run, parsed.as_ref().map(|parsed| &parsed.action));
            match parsed {
                Ok(parsed) => {
                    let ran = match gate.passes.check(&standing, named, Scope::of(&parsed.action)) {
                        Ok(()) => match held {
                            Some(why) => Err(why),
                            None => steps.run(window, song, parsed),
                        },
                        Err(why) => Err(Refusal::Action(ActionError::NotForThisAgent {
                            name: parsed.action.name().to_string(),
                            why: why.to_string(),
                        })),
                    };
                    match ran {
                        Ok(answer) => json!({ "id": id, "ok": answer }),
                        Err(refusal) => json!({ "id": id, "refused": refusal }),
                    }
                }
                Err(why) => json!({ "id": id, "refused": held.unwrap_or(Refusal::Action(why)) }),
            }
        } else if let Some(asked) = request.get("passes") {
            // A person's to give and take: not an agent's own.
            let done = if named.is_some() {
                Err("passes are made by a person".to_owned())
            } else {
                gate.of_passes(asked)
            };
            match done {
                Ok(passes) => json!({ "id": id, "ok": passes }),
                Err(why) => json!({ "id": id, "error": why }),
            }
        } else if request.get("windows").is_some() {
            json!({ "id": id, "ok": host.windows() })
        } else if let Some(look) = request.get("look") {
            match serde_json::from_value::<Look>(look.clone()) {
                Ok(look) => match steps.host().look(window, look) {
                    Ok(seen) => json!({ "id": id, "ok": seen }),
                    Err(why) => json!({ "id": id, "error": why }),
                },
                Err(why) => json!({ "id": id, "error": format!("a look: {why}") }),
            }
        } else if request.get("master_history").is_some() {
            match steps.host().master_history() {
                Ok(value) => json!({"id":id,"ok":value}),
                Err(why) => json!({"id":id,"error":why}),
            }
        } else if let Some(args) = request.get("align_tracks") {
            if request.get("song").is_some() {
                json!({"id":id,"error":"Open the song first"})
            } else {
                match steps.host().align_tracks(window, args) {
                    Ok(answer) => json!({"id":id,"ok":answer}),
                    Err(why) => json!({"id":id,"error":why}),
                }
            }
        } else if let Some(args) = request.get("recorded_tempo") {
            let answer = if request.get("song").is_some() {
                Err("Open the song first".into())
            } else {
                steps.host().recorded_tempo(window, args)
            };
            match answer {
                Ok(answer) => json!({"id":id,"ok":answer}),
                Err(why) => json!({"id":id,"error":why}),
            }
        } else if let Some(args) = request.get("insert_media") {
            match steps.host().insert_media(window, args) {
                Ok(answer) => json!({"id":id,"ok":answer}),
                Err(why) => json!({"id":id,"error":why}),
            }
        } else if let Some(args) = request.get("transfer_items") {
            if request.get("song").is_some() {
                json!({"id":id,"error":"Open the song first"})
            } else {
                match steps.host().transfer_items(window, args) {
                    Ok(answer) => json!({"id":id,"ok":answer}),
                    Err(why) => json!({"id":id,"error":why}),
                }
            }
        } else if let Some(args) = request.get("replace_inserts") {
            if request.get("song").is_some() {
                json!({"id":id,"error":"Open the song first"})
            } else {
                match steps.host().replace_inserts(window, args) {
                    Ok(answer) => json!({"id":id,"ok":answer}),
                    Err(why) => json!({"id":id,"error":why}),
                }
            }
        } else if let Some(args) = request.get("settings") {
            match steps.host().settings(args) {
                Ok(answer) => json!({"id":id,"ok":answer}),
                Err(why) => json!({"id":id,"error":why}),
            }
        } else if let Some(args) = request.get("deliver_album") {
            match steps.host().deliver_album(args) {
                Ok(answer) => json!({"id":id,"ok":answer}),
                Err(why) => json!({"id":id,"error":why}),
            }
        } else if let Some(track) = request.get("freeze_track").and_then(Value::as_u64) {
            let result = if request.get("song").is_some() {
                Err("Freeze operates on the open song".into())
            } else if request["thaw"] == true {
                steps.host().freeze(window, track, None)
            } else if let Some(tail) = request["tail"].as_f64() {
                steps.host().freeze(window, track, Some(tail))
            } else {
                Err("Expected tail in seconds".into())
            };
            match result {
                Ok(answer) => json!({"id":id,"ok":answer}),
                Err(why) => json!({"id":id,"error":why}),
            }
        } else if let Some(point) = request.get("point") {
            match serde_json::from_value::<Pointing>(point.clone()) {
                Ok(pointing) => match steps.host().point(window, pointing) {
                    Ok(done) => json!({ "id": id, "ok": done }),
                    Err(why) => json!({ "id": id, "error": why }),
                },
                Err(why) => json!({ "id": id, "error": format!("a point: {why}") }),
            }
        } else {
            json!({ "id": id, "error": "a request is run, windows, look or point" })
        };
        // Written in one piece: a long answer (a preview's 15 MB) is a
        // write a token otherwise.
        let mut line = serde_json::to_vec(&reply)?;
        line.push(b'\n');
        out.write_all(&line)?;
    }
    Ok(())
}

/// Every Studio serving a control socket in `folder`, newest first, with
/// those that don't answer left out.
pub fn running(folder: &Path) -> Vec<Card> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut cards: Vec<Card> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("control-") && name.ends_with(".json"))
        })
        .filter_map(|path| Card::read(&path).ok())
        .filter(|card| UnixStream::connect(&card.socket).is_ok())
        .collect();
    cards.sort_by(|a, b| b.started.cmp(&a.started).then(b.pid.cmp(&a.pid)));
    cards
}

/// Which Studio to reach.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Which {
    /// The newest running.
    #[default]
    Newest,
    /// The newest running of one app of the family (its card's `app`:
    /// `Studio`, `Ignition`, `Session`), so `ignition mcp` never attaches
    /// to a Studio started after it on the same machine.
    NewestOf(String),
    /// The one hosting this session folder.
    Session(PathBuf),
    /// The one serving this socket.
    Socket(PathBuf),
}

/// The card of the Studio `which` names, or why there's none.
pub fn find(folder: &Path, which: &Which) -> Result<Card, String> {
    let cards = running(folder);
    let found = match which {
        Which::Newest => cards.into_iter().next(),
        Which::NewestOf(app) => cards.into_iter().find(|card| card.app == *app),
        Which::Session(session) => {
            let wanted = session.canonicalize().unwrap_or_else(|_| session.clone());
            cards.into_iter().find(|card| {
                card.folder
                    .as_ref()
                    .is_some_and(|folder| folder.canonicalize().unwrap_or_else(|_| folder.clone()) == wanted)
            })
        }
        Which::Socket(socket) => cards.into_iter().find(|card| card.socket == *socket),
    };
    found.ok_or_else(|| match which {
        Which::Newest => format!(
            "no Studio is running for this user (no answering control socket in {}): start Studio, or `studio mcp --start`",
            folder.display()
        ),
        Which::NewestOf(app) => {
            let others: Vec<String> = running(folder)
                .iter()
                .map(|card| format!("{} (process {}, --socket {})", card.app, card.pid, card.socket.display()))
                .collect();
            let lower = app.to_lowercase();
            match others.as_slice() {
                [] => format!(
                    "no {app} is running for this user (no answering control socket in {}): open {app}, or `{lower} mcp --start`",
                    folder.display()
                ),
                _ => format!(
                    "no {app} is running for this user; running: {} (name one with --socket), or `{lower} mcp --start`",
                    others.join(", ")
                ),
            }
        }
        Which::Session(session) => format!("no running Studio hosts {}", session.display()),
        Which::Socket(socket) => format!("nothing answers at {}", socket.display()),
    })
}

/// A connection to a running Studio: the action surface's runner, and the
/// windows' looks.
pub struct Client {
    lines: Mutex<(BufReader<UnixStream>, UnixStream, u64)>,
    hello: Value,
    /// The window calls go to (`None`: the first, or the engine).
    window: Mutex<Option<usize>>,
    /// The song calls run on (`None`: the open one).
    song: Mutex<Option<String>>,
    /// What the agent calling is called; none: a person's command line.
    called: Mutex<Option<String>>,
}

/// How long a request may take before the client says the app didn't
/// answer (a frozen window, a render that runs long).
pub const ANSWER_WITHIN: Duration = Duration::from_secs(120);

/// The same for what plays a song or an album through before it answers.
const PLAYED_THROUGH_WITHIN: Duration = Duration::from_secs(1800);

/// The contracts whose actions do: a render, a measured mix, an export.
const PLAYS_THROUGH: &[&str] = &["listen", "mix_read", "project_export"];

/// How long the client waits for `request`'s answer; none: as long as it takes.
fn waits_for(request: &Value) -> Option<Duration> {
    let action = request.pointer("/run/action").and_then(Value::as_str);
    if action == Some("project_file.save_session") {
        return None;
    }
    let contract = action.and_then(|action| action.split_once('.')).map(|(contract, _)| contract);
    let played = request.get("deliver_album").is_some() || contract.is_some_and(|contract| PLAYS_THROUGH.contains(&contract));
    Some(if played { PLAYED_THROUGH_WITHIN } else { ANSWER_WITHIN })
}

impl Client {
    /// Connect to the Studio on `card`, with its pass.
    pub fn connect(card: &Card) -> io::Result<Client> {
        let stream = UnixStream::connect(&card.socket)?;
        stream.set_read_timeout(Some(ANSWER_WITHIN))?;
        let mut out = stream.try_clone()?;
        let mut reader = BufReader::new(stream);
        writeln!(out, "{}", json!({ "hello": { "pass": card.pass } }))?;
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let reply: Value = serde_json::from_str(&line).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?;
        let hello = reply.get("hello").cloned().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                reply["refused"].as_str().unwrap_or("refused").to_owned(),
            )
        })?;
        Ok(Client {
            lines: Mutex::new((reader, out, 0)),
            hello,
            window: Mutex::new(None),
            song: Mutex::new(None),
            called: Mutex::new(card.agent.clone()),
        })
    }

    /// What the app said when it let this client in.
    pub fn hello(&self) -> &Value {
        &self.hello
    }

    /// Every call from now on is the agent `name`'s (its pass's name stays).
    pub fn called(&self, name: Option<String>) {
        *self.called.lock().unwrap_or_else(PoisonError::into_inner) = name;
    }

    /// Send calls to `window` from now on (`None`: wherever they belong).
    pub fn use_window(&self, window: Option<usize>) {
        *self.window.lock().unwrap_or_else(PoisonError::into_inner) = window;
    }

    pub fn window(&self) -> Option<usize> {
        *self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Run calls on `song` from now on (a setlist entry's title or id, or
    /// its session folder), open or not; `None`: the open song. Gives back
    /// the song before.
    pub fn use_song(&self, song: Option<String>) -> Option<String> {
        std::mem::replace(&mut *self.song.lock().unwrap_or_else(PoisonError::into_inner), song)
    }

    pub fn song(&self) -> Option<String> {
        self.song.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// One request and its answer.
    pub fn ask(&self, request: Value) -> io::Result<Value> {
        self.ask_on(request, self.song())
    }

    /// One request, on `song` (none: where the app runs it), and its answer.
    fn ask_on(&self, mut request: Value, song: Option<String>) -> io::Result<Value> {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.2 += 1;
        let id = lines.2;
        request["id"] = json!(id);
        if let Some(window) = self.window() {
            request["window"] = json!(window);
        }
        if let Some(song) = song {
            request["song"] = json!(song);
        }
        if let Some(called) = &*self.called.lock().unwrap_or_else(PoisonError::into_inner) {
            request["as"] = json!(called);
        }
        lines.0.get_ref().set_read_timeout(waits_for(&request))?;
        writeln!(lines.1, "{request}")?;
        loop {
            let mut line = String::new();
            if lines.0.read_line(&mut line)? == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "Studio closed the connection"));
            }
            let reply: Value = serde_json::from_str(&line).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?;
            if reply["id"] == json!(id) {
                return Ok(reply);
            }
        }
    }

    pub fn windows(&self) -> io::Result<Value> {
        let reply = self.ask(json!({ "windows": {} }))?;
        Ok(reply["ok"].clone())
    }

    pub fn look(&self, look: Look) -> Result<Value, String> {
        let reply = self.ask(json!({ "look": look })).map_err(|why| why.to_string())?;
        match reply.get("ok") {
            Some(seen) => Ok(seen.clone()),
            None => Err(reply["error"].as_str().unwrap_or("no answer").to_owned()),
        }
    }

    /// `pointing` done by the pointer in the window's arrangement.
    ///
    /// # Errors
    /// No answer, or the app's words for why not.
    pub fn point(&self, pointing: &Pointing) -> Result<Value, String> {
        let reply = self.ask(json!({ "point": pointing })).map_err(|why| why.to_string())?;
        match reply.get("ok") {
            Some(done) => Ok(done.clone()),
            None => Err(reply["error"].as_str().unwrap_or("no answer").to_owned()),
        }
    }
}

/// An action as the wire carries it: by its full name, with its fields.
pub fn action_json(action: &actions::Action) -> Value {
    let mut value = serde_json::to_value(action).unwrap_or(Value::Null);
    if let Some(fields) = value.as_object_mut() {
        fields.remove("contract");
        fields.insert("action".into(), json!(action.name().to_string()));
    }
    value
}

/// Contracts that are the app's, not a song's: the effect library (its
/// factory and user folders) is the same whichever song is open, so a call
/// to it runs on the app even while calls are pointed at a song that isn't
/// open (whose document alone has no library).
pub const APP_WIDE: &[&str] = &["effect_library"];

impl Runner for Client {
    fn run(&self, request: Request) -> Result<Option<Value>, Refusal> {
        let name = request.action.name().to_string();
        let song = self.song().filter(|_| !APP_WIDE.contains(&request.action.name().contract));
        let reply = self
            .ask_on(json!({ "run": action_json(&request.action), "by": request.by }), song)
            .map_err(|why| {
                Refusal::Action(ActionError::BadArguments {
                    name: name.clone(),
                    why: format!("Studio didn't answer: {why}"),
                })
            })?;
        if let Some(refused) = reply.get("refused") {
            return Err(serde_json::from_value(refused.clone()).unwrap_or_else(|why| {
                Refusal::Action(ActionError::BadArguments {
                    name: name.clone(),
                    why: format!("a refusal that doesn't read: {why}"),
                })
            }));
        }
        if let Some(error) = reply.get("error") {
            return Err(Refusal::Action(ActionError::BadArguments {
                name,
                why: error.to_string(),
            }));
        }
        Ok(reply.get("ok").filter(|answer| !answer.is_null()).cloned())
    }

    fn has_window(&self) -> bool {
        self.hello["windows"].as_array().is_some_and(|windows| !windows.is_empty())
    }
}

mod passes;
pub use passes::{Held, Pass, Passes, Scope, Standing};

#[cfg(test)]
mod tests;
