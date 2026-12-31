//! Studio: a window with the transport, the arrangement and the mixer.
//!
//! ```text
//! studio [<session folder | another program's project>] [--people 2] [--offline | --null [--null-block <frames>]] [--serial-audio] [--plugins-offline] [--headless | --drive]
//! studio <a song old Studio saved> --import-to <new session folder> [...]
//! studio --join unix:<socket> [--people 2] [--headless | --drive]
//! studio signal [<session folder>] [--profile <name>] [--device <name>] [--input <n>] [--block <frames>] [--null]
//! studio mcp [--tools core,mix] [--pass <card> | --socket <path> | --session <folder>] [--start] [--http 127.0.0.1:<port>]
//! studio do <action> [field=value…] [--json '{…}'] [--window <n>]
//! studio render-plugin --plugin format:id [--state file] [--set parameter=text] input.wav output.wav
//! studio agent-pass --name <agent> [--may look|play|edit|all] [--for <minutes>] | --list | --stop <agent> | --let-in <agent>
//! studio look [--out picture.png] [--window <n>] [--view Edit] [--bars 17-24] [--tracks "Bass,Keys"] [--theme fts] [--size 1280x800] [--at 640,200] [--views]
//! studio point [--held ctrl] --drag "t=1,track=3" "t=4,track=5" [--ms 300]   the arrangement's pointer, as the mouse
//! studio light-set <setlist> [--start]        each song: its session, sections, lighting, length
//! … [--screenset <n|name>] 3 Session (what one person opens on), 4 Mix,
//!                         5 Edit, or Collaborate (the thin track panel;
//!                         what two or more people open on)
//! ```
//!
//! With --plugins-offline the song keeps its effects and instruments,
//! but this engine starts without their processors or a plug-in host.
//! Restart normally to hear them again.
//!
//! **One session, one host.** A studio started on a session folder hosts
//! it: its engine opens the folder and plays, and shares the session on a
//! Unix socket in the user's private runtime folder, behind a pass minted
//! for it (`socket-carrier`; no port is bound). `.session-host` in the
//! folder names the host. A studio started on a folder that's hosted on
//! this machine already doesn't open it twice: it joins the host as a
//! second window process, its engine silent (the host plays), the pass
//! picked up from the host's ticket (never on a command line). A lock left
//! by a host that died is taken over.
//!
//! **When the host closes**, the session closes with it: every joined
//! window is told the host stopped and its process exits cleanly. The
//! folder is the host's alone to write (its history and its text), so
//! hosting isn't handed on; start Studio on the folder again to host it.
//!
//! **Agents.** Every Studio serves a control socket, this user's alone,
//! behind a pass on a card beside it (`agent-socket`; `STUDIO_AGENTS=0`
//! turns it off): `studio mcp`, `studio do`, `studio look` and `studio point` act through
//! it on this session and its windows, as a press would (`agent.rs`,
//! `control.rs`). `--headless --keep` keeps a headless Studio running for
//! them.
//!
//! `--drive` (for the gate's two-process test) runs headless and answers
//! commands on stdin, a JSON line each, on stdout (`drive.rs`).
//!
//! A folder that isn't there is made a new session; another
//! program's project (REAPER, Ableton Live, Pro Tools, Logic, AAF,
//! DAWproject: `project_import::ImportSource`) is imported into a new,
//! unsaved one. A song old Studio saved opens only by
//! importing it, a choice: `--import-to` names the new session folder it
//! is made into (the old song is left as it is); without it, Studio says
//! so and opens nothing. `--people 2` opens a second window, a second
//! person on the same project (their own undo, their pointer in the other
//! window). `--offline` renders nowhere instead of the sound card;
//! `--null` plays in real time to the null device (no sound card).
//! `--dmx-to <ip>[:<port>]` sends the lighting's universe 1 as sACN to that
//! address (a 3D viewer on this machine: `--dmx-to 127.0.0.1`; one beside
//! another, `visualizer-3d --sacn-port 15568`: `--dmx-to 127.0.0.1:15568`), on
//! sACN's port 5568 unless a port is given; `--dmx-usb <port>`
//! sends it out of a USB DMX converter ("Open DMX": a path such as
//! `/dev/ttyUSB0` or `/dev/cu.usbserial-A10KXYZ1`, or `serial:<number>`).
//! Either, or both at once, starts the engine's outputs' sender
//! (`DmxOutput::Sender`).
//! `--headless` (and any build without the `window` feature) draws the
//! window off screen for two seconds and prints what it showed.
//!
//! **`studio signal`** is Signal Live (what `signal-live` was): the engine
//! opens on the rig's interface (the machine's setup in Signal's home, as
//! `signal-live` chose it; `--device`, `--input` and `--block` over it),
//! the rig starts at once on a track of its own playing the profile
//! (`--profile`, else "Worship Bass", from where `signal-live` kept it),
//! the foot controller is listened for, and the window opens on the
//! "Signal Live" screenset. With a session folder, beside that session.
//! Any Studio shows Signal Live from that screenset too, starting the rig
//! on the engine's device as it is.

mod drive;
#[cfg(feature = "window")]
mod finishing;
mod joined;
pub mod last_set;
#[cfg(feature = "window")]
mod native;
mod open_files;
pub(crate) mod splash;

mod render_plugin;

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    hub::Hub,
    machines::{
        doorkeeper,
        rests::{Looks, Next, Rests},
    },
    screen::Platform,
    studio::{Parts, Studio, Who},
};
use account::Accounts as _;
use actions::Request;
use carrier::{ConnectionAction, Invite, PeerId};
use session::{Author, DeviceId, DeviceKind, Role};
use studio_engine::{Config, Engine, Open, Output};

/// The names the windows open as, in order.
const PEOPLE: [&str; 4] = ["You", "Guest", "Third", "Fourth"];

// layout:allow(static) the app's clock starts once, when the program does
static STARTED: OnceLock<Instant> = OnceLock::new();

struct Options {
    path: Option<PathBuf>,
    /// Join the session at this invite instead of hosting one.
    join: Option<Invite>,
    people: usize,
    screenset: Option<String>,
    output: Output,
    audio: AudioRun,
    headless: bool,
    /// Headless, answering commands on stdin (`drive.rs`).
    drive: bool,
    /// Headless, kept running (ticking) until stopped: for agents.
    keep: bool,
    /// Kept so for somebody at another device, by the doorkeeper: it ends
    /// once nobody has been at the song for a while.
    for_others: bool,
    /// The tempo a new song begins at (`--tempo <bpm>`).
    tempo: Option<f64>,
    /// The first window maximized as it opens (`--maximized`; the Venue screenset always is).
    maximized: bool,
    /// Where a song old Studio saved is imported to, if it's one.
    import_to: Option<PathBuf>,
    /// Where universe 1 goes as sACN, if anywhere (`--dmx-to <ip>`).
    dmx_to: Option<std::net::SocketAddrV4>,
    /// The USB DMX port universe 1 goes out of, if any (`--dmx-usb <port>`).
    dmx_usb: Option<dmx_out::UsbDevice>,
    /// The setlists opened at the start (`--setlist <id>`, as many as
    /// given): the last one shown, its first song's session loaded; the
    /// others open in the setlist bar's switcher.
    setlists: Vec<String>,
    /// The stage desk (`--stage-desk`): three windows of one person on the
    /// one engine (`crate::stage`), each full-screen on its monitor.
    stage_desk: bool,
    /// Stage-desk windows left out, by name (`--stage-without Chart`).
    stage_without: Vec<String>,
    /// Reference mode from the start (`--reference`): each song's
    /// reference alone, nothing else loaded.
    reference: bool,
    /// Follow Ableton Live at this address from the start
    /// (`--follow-ableton <host>`): Studio Link told to send here, again
    /// until Live is heard.
    follow_ableton: Option<String>,
    /// Follow the Session app at this address (`--follow-session
    /// <host>[:port]`): its song and place, over the show link. Ableton
    /// isn't followed then.
    follow_session: Option<String>,
    /// The Session app's show-link pass (`--session-pass`; else
    /// `STUDIO_SHOW_PASS`, else this machine's).
    session_pass: Option<String>,
    /// Stand by for the show of the computer at this address
    /// (`--standby-for <host>[:port]`), with its pass as for
    /// `--follow-session`.
    standby_for: Option<String>,
}

/// Process-local overrides for diagnosing a callback deadline. They do
/// not write device settings or change thread priorities.
#[derive(Clone, Copy, Debug, Default)]
struct AudioRun {
    null_block: Option<u32>,
    serial: bool,
    plugins_offline: bool,
}

impl AudioRun {
    fn engine(self, config: Config) -> Result<Engine, audio_device::DeviceError> {
        if self.plugins_offline {
            crate::engine_with_effects(config, Arc::new(effect_making::NoBuiltIns))
        } else {
            crate::start_engine(config)
        }
    }

    fn configure(self, mut config: Config) -> Config {
        if config.output == Output::Null
            && let Some(block) = self.null_block
        {
            config.block_frames = block;
        }
        if self.serial {
            config.workers = Some(0);
        }
        config
    }
}

impl Options {
    /// A kept headless window ticks on the wall clock too. Only the
    /// one-shot and scripted windows must finish receiving on their tick.
    fn receives_apart(&self) -> bool {
        !self.drive && (!self.headless || self.keep)
    }

    /// Whether nothing to open was handed over: no folder, no setlist, no
    /// session to join, no stage desk, and a window to show it in.
    fn handed_nothing(&self) -> bool {
        self.path.is_none() && self.setlists.is_empty() && self.join.is_none() && !self.stage_desk && !self.headless
    }

    /// Whether the latest session opens by itself: Session handed nothing,
    /// but on a phone, whose way in is Home.
    fn opens_into_the_daw(&self, product: Product) -> bool {
        product == Product::Session && !cfg!(feature = "phone") && self.handed_nothing()
    }

    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options {
            path: None,
            join: None,
            people: 1,
            screenset: None,
            output: Output::SoundCard,
            audio: AudioRun::default(),
            headless: !cfg!(feature = "window"),
            drive: false,
            keep: false,
            for_others: false,
            tempo: None,
            maximized: false,
            import_to: None,
            dmx_to: None,
            dmx_usb: None,
            setlists: Vec::new(),
            stage_desk: false,
            stage_without: Vec::new(),
            reference: false,
            follow_ableton: None,
            follow_session: None,
            session_pass: None,
            standby_for: None,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--people" => {
                    let people = args.next().and_then(|n| n.parse().ok()).filter(|n| (1..=PEOPLE.len()).contains(n));
                    options.people = people.ok_or(format!("--people takes 1 to {}", PEOPLE.len()))?;
                }
                "--offline" => options.output = Output::Offline,
                "--null" => options.output = Output::Null,
                "--plugins-offline" => options.audio.plugins_offline = true,
                "--serial-audio" => options.audio.serial = true,
                "--null-block" => {
                    let frames = args.next().and_then(|n| n.parse::<u32>().ok()).filter(|n| (64..=8192).contains(n));
                    options.audio.null_block = Some(frames.ok_or("--null-block takes 64 to 8192 frames")?);
                }
                "--drive" => {
                    options.drive = true;
                    options.headless = true;
                }
                "--screenset" => {
                    options.screenset = Some(
                        args.next()
                            .cloned()
                            .ok_or("--screenset takes a screenset's number or name (3 Session, 4 Mix, 5 Edit, Collaborate)")?,
                    );
                }
                "--join" => {
                    let invite = args.next().map(|invite| Invite(invite.clone()));
                    options.join =
                        Some(invite.ok_or("--join takes a hosted session folder, or the invite another studio said (unix:<socket>)")?);
                }
                "--headless" => options.headless = true,
                "--stage-desk" => options.stage_desk = true,
                "--stage-without" => {
                    options.stage_without.push(
                        args.next()
                            .cloned()
                            .ok_or("--stage-without takes a stage-desk window's name (Chart, Lighting, Mixer)")?,
                    );
                }
                "--keep" => options.keep = true,
                doorkeeper::FOR_OTHERS => (options.for_others, options.headless, options.keep) = (true, true, true),
                doorkeeper::TEMPO => {
                    options.tempo = Some(args.next().and_then(|bpm| bpm.parse().ok()).ok_or("--tempo takes beats a minute")?);
                }
                "--maximized" => options.maximized = true,
                "--reference" => options.reference = true,
                "--follow-ableton" => {
                    options.follow_ableton = Some(
                        args.next()
                            .cloned()
                            .ok_or("--follow-ableton takes Live's address or name (127.0.0.1 for Live on this machine)")?,
                    );
                }
                "--follow-session" => {
                    options.follow_session = Some(
                        args.next()
                            .cloned()
                            .ok_or("--follow-session takes the Session app's address, and its port if not 47711")?,
                    );
                }
                "--standby-for" => {
                    options.standby_for = Some(
                        args.next()
                            .cloned()
                            .ok_or("--standby-for takes the address of the computer with the show, and its port if not 47711")?,
                    );
                }
                "--session-pass" => {
                    options.session_pass = Some(
                        args.next()
                            .cloned()
                            .ok_or("--session-pass takes the Session app's show-link pass")?,
                    );
                }
                "--setlist" => {
                    options.setlists.push(
                        args.next()
                            .cloned()
                            .ok_or("--setlist takes a setlist's id (the name of its file in the setlists' folder)")?,
                    );
                }
                "--dmx-to" => {
                    let to = args.next().and_then(|to| dmx_destination(to));
                    options.dmx_to = Some(to.ok_or("--dmx-to takes an IPv4 address, and a port if not sACN's 5568 (127.0.0.1 for a viewer on this machine, 127.0.0.1:15568 for one on another port)")?);
                }
                "--dmx-usb" => {
                    let port = args.next().and_then(|port| dmx_out::UsbDevice::named(port));
                    options.dmx_usb = Some(
                        port.ok_or("--dmx-usb takes the converter's port: a path (/dev/ttyUSB0, /dev/cu.usbserial-…) or serial:<number>")?,
                    );
                }
                "--import-to" => {
                    let to = args.next().map(PathBuf::from);
                    options.import_to = Some(to.ok_or("--import-to takes the new session folder an old Studio song is imported into")?);
                }
                flag if flag.starts_with("--") => {
                    return Err(format!(
                        "{flag}? studio [<session folder | another program's project>] [--import-to <folder>] [--people 2] [--offline | --null [--null-block <frames>]] [--serial-audio] [--plugins-offline] [--dmx-to <ip>[:<port>]] [--dmx-usb <port | serial:N>] [--setlist <id>] [--reference] [--follow-ableton <host>] [--follow-session <host>[:port]] [--standby-for <host>[:port]] [--session-pass <pass>] [--own-clock] [--headless | --drive]"
                    ));
                }
                "" => {}
                path => options.path = Some(PathBuf::from(path)),
            }
        }
        if options.audio.null_block.is_some() && options.output != Output::Null {
            return Err("--null-block needs --null".into());
        }
        Ok(options)
    }
}

/// Which of the family's apps this program is (`docs/apps.md`): the
/// combined Studio, or an app of one domain over the same library until
/// each has its own crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    /// Studio: everything, as the show's builds have it.
    Studio,
    /// Ignition: the lights alone. Each song's session (its timeline and
    /// structure) and light show loaded, no track audio (no sound card,
    /// reference mode), on its own clock (owner, 2026-12-15: there's no
    /// Ableton to sync with unless one is asked for: `--follow-ableton`,
    /// `--follow-session`, or the link menu), its live page open, sACN out,
    /// the lights link hosted.
    Ignition,
    /// Session: the coordinator. Setlists, songs, charts, the timeline
    /// and its playback, and the show link hosted: where its set plays,
    /// sent to the apps that follow it (Ignition's `--follow-session`).
    Session,
    /// Signal: the rig. Served as `signal mcp` (the Signal window is
    /// `signal-app`'s own); this product is the headless engine `signal
    /// mcp --library` and `--start` run for it, answering as "Signal" on
    /// the control socket.
    Signal,
}

impl Product {
    /// Its name, as the window's title and the telemetry say it.
    pub fn name(self) -> &'static str {
        match self {
            Product::Studio => "Studio",
            Product::Ignition => "Ignition",
            Product::Session => "Session",
            Product::Signal => "Signal",
        }
    }

    /// Its window's app id (Wayland's app id, X11's class): what the
    /// desktop's window rules match. Ignition keeps Studio's, which its
    /// rules were written for.
    pub fn app_id(self) -> &'static str {
        match self {
            Product::Studio | Product::Ignition => "studio",
            Product::Session => "session",
            Product::Signal => "signal",
        }
    }

    /// The launch arguments it adds before the ones given (a later flag of
    /// the same name wins: `--follow-ableton <host>`, `--screenset`).
    pub fn defaults(self) -> Vec<String> {
        match self {
            Product::Studio | Product::Session | Product::Signal => Vec::new(),
            Product::Ignition => ["--reference", "--maximized"].map(str::to_owned).to_vec(),
        }
    }

    /// Its launch arguments on its own clock (`--own-clock`): Ignition plays
    /// each song's reference itself, on this machine's sound, following
    /// nothing; the others as ever.
    pub fn own_clock_defaults(self) -> Vec<String> {
        match self {
            Product::Studio | Product::Session | Product::Signal => self.defaults(),
            Product::Ignition => ["--reference", "--maximized"].map(str::to_owned).to_vec(),
        }
    }
}

/// The app Home is part of, for its pill's sets.
pub fn app() -> launcher_model::navigation::App {
    match product() {
        Product::Studio => launcher_model::navigation::App::Studio,
        Product::Ignition => launcher_model::navigation::App::Ignition,
        Product::Session => launcher_model::navigation::App::Session,
        Product::Signal => launcher_model::navigation::App::Signal,
    }
}

// layout:allow(static) which app this process is, set once by its `main` before anything reads it
static PRODUCT: OnceLock<Product> = OnceLock::new();
// layout:allow(static) where Home opens as the app's launch asks (`STUDIO_LAUNCHER_AT`'s words), set once before the window
static OPENS_AT: OnceLock<String> = OnceLock::new();

/// Where Home opens as this app's launch asks, in `STUDIO_LAUNCHER_AT`'s
/// words (a split app: the set's Overview); none for Studio.
pub fn opens_at() -> Option<String> {
    OPENS_AT.get().cloned()
}

thread_local! {
    // layout:allow(static) the app a test's window is, on the thread that runs it: other tests of the process are others
    static ACTED: std::cell::Cell<Option<Product>> = const { std::cell::Cell::new(None) };
}

/// This thread's windows are `product`'s while what's returned is kept:
/// for a test that runs an app's window in process, beside others that run
/// another's.
#[must_use = "the thread is the process's own app again once it's dropped"]
pub fn act_as(product: Product) -> ActedAs {
    ActedAs(ACTED.replace(Some(product)))
}

/// A thread that acts as another app ([`act_as`]), and what it was before.
pub struct ActedAs(Option<Product>);

impl Drop for ActedAs {
    fn drop(&mut self) {
        ACTED.set(self.0);
    }
}

/// The process's environment variable naming which app it is: what a
/// hot-patch reads ([`product`]), patched code having its own, empty copy
/// of [`PRODUCT`].
const PRODUCT_VAR: &str = "FTS_STUDIO_PRODUCT";

/// Which app this process is ([`main_as`]); Studio unless told.
pub fn product() -> Product {
    ACTED
        .get()
        .or_else(|| PRODUCT.get().copied())
        .or_else(product_from_env)
        .unwrap_or(Product::Studio)
}

/// The app [`PRODUCT_VAR`] names, if it names one.
fn product_from_env() -> Option<Product> {
    let named = std::env::var(PRODUCT_VAR).ok()?;
    [Product::Studio, Product::Ignition, Product::Session, Product::Signal]
        .into_iter()
        .find(|product| product.name() == named)
}

/// The program: what `studio` (and on a phone, `studio-ios`) runs.
#[must_use]
pub fn main() -> ExitCode {
    main_as(Product::Studio)
}

/// The program as `product`: its defaults before the arguments given.
#[must_use]
pub fn main_as(product: Product) -> ExitCode {
    let _ = PRODUCT.set(product); // Set once, here, before any reader: a second call keeps the first.
    // SAFETY: first thing in `main`, before any thread starts, so nothing
    // reads the environment while it's written.
    unsafe { std::env::set_var(PRODUCT_VAR, product.name()) };
    // A single surface image in flight on Wayland blocks the next redraw
    // for up to two refreshes. Let wgpu pick a supported low-latency
    // mode (AutoNoVsync falls back to FIFO) and leave room for the
    // compositor to hold the displayed image while we draw the next.
    #[cfg(target_os = "linux")]
    if matches!(product, Product::Session) && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        for (key, value) in [("FTS_PRESENT", "immediate"), ("FTS_FRAME_LATENCY", "4")] {
            if std::env::var_os(key).is_none() {
                // SAFETY: still in single-threaded startup, as above.
                unsafe { std::env::set_var(key, value) };
            }
        }
    }
    STARTED.get_or_init(Instant::now);
    // Before any plug-in host is started (one is opened for each plug-in);
    // said once telemetry is up.
    let open_files = open_files::raise();
    let given: Vec<String> = std::env::args().skip(1).collect();
    // A command (`do`, `mcp`, `look`, …) takes no launch defaults.
    let command = given
        .first()
        .is_some_and(|first| !first.starts_with("--") && !Path::new(first).exists());
    // `--own-clock`: the app's transport its own (Ignition: the references
    // heard here), not Ableton's or Session's.
    let own_clock = given.iter().any(|arg| arg == "--own-clock");
    let given: Vec<String> = given.into_iter().filter(|arg| arg != "--own-clock").collect();
    // Ignition started plainly opens the set it last had open, from the
    // library it came from, set up for the show as it last was (`last_set`);
    // none remembered: Home.
    let remembered = if product == Product::Ignition && !command && !cfg!(feature = "phone") {
        last_set::file()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| last_set::parse(&text))
    } else {
        None
    };
    let (restored, own_clock) = remembered
        .as_ref()
        .map_or((Vec::new(), own_clock), |last| last.setup.restored(&given, own_clock));
    // A phone's launch arguments are its own (`phone::opening`): no desktop defaults.
    let defaults = if cfg!(feature = "phone") {
        Vec::new()
    } else if own_clock {
        product.own_clock_defaults()
    } else {
        product.defaults()
    };
    let mut args: Vec<String> = if command {
        given.clone()
    } else {
        defaults.into_iter().chain(restored).chain(given.iter().cloned()).collect()
    };
    if product == Product::Ignition && !command {
        last_set::keep_setup(last_set::Setup::of(&args, own_clock));
    }
    let (opened, remembered) = last_set::opened(args, &given, remembered);
    args = opened;
    // A phone: its pacing, safe area, crashes and folders, before any
    // thread; its launch arguments are its own (`phone::opening`).
    #[cfg(feature = "phone")]
    {
        args = crate::phone::prepare(args);
        // Ignition on a phone keeps its own clock: no track audio, each
        // song's reference heard (bundled, as Studio's phone build has them)
        // so a song can be listened through while its lights are made.
        if product == Product::Ignition {
            args.push("--reference".to_owned());
        }
    }
    // First, so everything after it is traced.
    let service = match product {
        Product::Studio => env!("CARGO_PKG_NAME"),
        Product::Ignition => "ignition",
        Product::Session => "session",
        Product::Signal => "signal",
    };
    let _telemetry = match telemetry::setup::init(service) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    match open_files {
        Ok((before, after)) if after > before => tracing::info!(before, after, "open-files limit raised"),
        Ok(_) => {}
        Err(why) => tracing::warn!(%why, "the open-files limit couldn't be raised: a song with many plug-ins may fail to open them"),
    }
    #[cfg(feature = "phone")]
    crate::phone::started(_telemetry.exporting(), || _telemetry.flush());
    // Called as `studio-mcp` (a link to this program, beside it in the
    // installed app, where old Studio's own `studio-mcp` was): `studio mcp`.
    if std::env::args_os()
        .next()
        .is_some_and(|me| Path::new(&me).file_stem().is_some_and(|name| name == "studio-mcp"))
    {
        args.insert(0, "mcp".to_owned());
    }
    let env = move |name: &str| {
        std::env::var(name)
            .ok()
            .or_else(|| remembered.as_ref().and_then(|last| last.env(name)))
    };
    let ended = run(&args, &env);
    if let Err(why) = &ended {
        eprintln!("{}: {why}", product.name().to_lowercase());
        if args.iter().any(|arg| arg == doorkeeper::FOR_OTHERS) {
            crate::machines::didnt_open(why);
        }
    }
    #[cfg(all(target_os = "linux", feature = "window"))]
    if finishing::had_windows() {
        drop(_telemetry);
        finishing::end(ended.is_ok());
    }
    if ended.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    // An agent's commands, against the running Studio.
    match args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        Some(("mcp", rest)) => return crate::agent::mcp(rest),
        #[cfg(not(target_os = "ios"))]
        Some(("sign-in", rest)) if product() == Product::Session => return crate::machines::account::elsewhere::run(rest),
        // This computer answers its person's other devices while Session is
        // closed (docs/devices-and-modes.md).
        Some(("home", rest)) if product() == Product::Session => return doorkeeper::run(rest, env),
        // The app on this machine as a device of a relay (docs/mcp/devices.md).
        Some(("link", rest)) => return crate::agent_devices::link(rest),
        Some(("do", rest)) => std::process::exit(crate::agent::act(rest)),
        // A song, songs or a set made into files, each one measured.
        Some(("bounce", rest)) => std::process::exit(crate::bounce_command::bounce(rest)),
        Some(("render-plugin", rest)) => return render_plugin::run(rest, env).map_err(|error| error.to_string()),
        // A vocal's notes: an audio item's in the song, or a WAV file's.
        Some(("tune", rest)) => std::process::exit(crate::tune::tune(rest)),
        // `studio connect-ableton <host> [port] [--socket …]`: Studio Ableton
        // Live's remote, by Live's address (transport_link.connect_ableton).
        Some(("connect-ableton", rest)) => {
            let Some((host, rest)) = rest.split_first().filter(|(host, _)| !host.starts_with("--")) else {
                return Err("studio connect-ableton <Live's address or name> [port] [--socket <path>]".into());
            };
            let mut call = vec!["transport_link.connect_ableton".to_string(), format!("host={host}")];
            let rest = match rest.split_first() {
                Some((port, rest)) if !port.starts_with("--") => {
                    call.push(format!("port={port}"));
                    rest
                }
                _ => rest,
            };
            call.extend(rest.iter().cloned());
            std::process::exit(crate::agent::act(&call))
        }
        // `studio find-ableton`: the Lives with Studio Link on this network.
        Some(("find-ableton", rest)) => {
            let call: Vec<String> = std::iter::once("transport_link.find_ableton".to_string())
                .chain(rest.iter().cloned())
                .collect();
            std::process::exit(crate::agent::act(&call))
        }
        Some(("agent-pass", rest)) => std::process::exit(crate::agent::pass(rest)),
        Some(("workflow", rest)) => return crate::agent::workflow(rest),
        Some(("look", rest)) => std::process::exit(crate::agent::look(rest)),
        Some(("point", rest)) => std::process::exit(crate::agent::point(rest)),
        Some(("gallery", rest)) => std::process::exit(crate::gallery::gallery(rest)),
        Some(("script", rest)) => std::process::exit(crate::agent::script(rest)),
        Some(("plan", rest)) => std::process::exit(crate::agent::plan(rest)),
        Some(("light-set", rest)) => std::process::exit(crate::agent::light_set(rest)),
        // The splash another Studio started while it opens a session (`splash.rs`).
        #[cfg(feature = "window")]
        Some(("splash", rest)) => return splash::run(rest.first().map_or("", String::as_str)),
        _ => {}
    }
    // `studio sync-check <song.rpp> <session folder>`: each region's audio, heard where the .rpp has it?
    if let Some(("sync-check", rest)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        const USAGE: &str = "studio sync-check <song.rpp> <session folder> [--playing] [--rate <hz>]";
        let mut words = rest.iter();
        let (mut paths, mut playing_on, mut rate) = (Vec::new(), false, 48_000u32);
        while let Some(word) = words.next() {
            match word.as_str() {
                "--playing" => playing_on = true,
                "--rate" => rate = words.next().and_then(|hz| hz.parse().ok()).ok_or(USAGE)?,
                path => paths.push(path),
            }
        }
        let [rpp, folder] = paths.as_slice() else {
            return Err(USAGE.into());
        };
        let rate = time::SampleRate::constant(rate);
        let engine = crate::start_engine(Config {
            output: Output::Offline,
            rate,
            ..Config::default()
        })
        .map_err(|why| why.to_string())?;
        print!(
            "{}",
            crate::sync_check::run(&engine, Path::new(rpp), Path::new(folder), playing_on)?
        );
        return Ok(());
    }
    // `studio rehearse <table.json> …`: what the outside player sends,
    // generated from the follow table, out of a virtual MIDI port.
    if let Some(("rehearse", rest)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let options = crate::rehearse::Options::parse(rest)?;
        print!("{}", crate::rehearse::run(&options)?);
        return Ok(());
    }
    // `studio follow-table <set.als> <setlist id>`: the table following an
    // outside player reads, from its own set, kept beside the setlist.
    if let Some(("follow-table", rest)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let options = crate::follow_table::Options::parse(rest)?;
        let engine = start(Output::Offline, false, false, None, AudioRun::default())?;
        let (config, _) = crate::library::open(&engine, env, &crate::library::platform(), &crate::library::read_file)
            .map_err(|why| format!("the configuration: {why}"))?;
        print!("{}", crate::follow_table::run(&engine, &config, &options)?);
        return Ok(());
    }
    // `studio import-setlist …`: a setlist kept in a vault made Studio's own.
    if let Some(("import-setlist", rest)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let options = crate::setlist_import::Options::parse(rest)?;
        let engine = start(Output::Offline, false, false, None, AudioRun::default())?;
        let config = studio_config::load(env, &crate::library::platform(), &crate::library::read_file)
            .map_err(|why| format!("the configuration: {why}"))?;
        print!("{}", crate::setlist_import::run(&engine, &config, &options)?);
        return Ok(());
    }
    // `studio split-show …`: a show kept as one project made a session a song.
    if let Some(("split-show", rest)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        print!("{}", crate::show_split::run(&crate::show_split::Options::parse(rest)?)?);
        return Ok(());
    }
    // `studio new [name]`: a new empty project in the songs' folder, opened.
    let args = new_project_args(args, env)?;
    // `studio signal …`: Signal Live's own flags, then Studio's.
    let (signal, args) = match args.split_first() {
        Some((first, rest)) if first == "signal" => {
            let (signal, rest) = crate::signal_live::Options::parse(rest)?;
            (Some(signal), rest)
        }
        _ => (None, args.to_vec()),
    };
    let mut options = Options::parse(&args)?;
    // Whether what opens was chosen here, not asked for.
    let mut chosen_here = false;
    // Session opens straight into its arrangement (docs/apps.md, "Session
    // opens into the DAW"): handed nothing, the latest session still here,
    // else a new empty one.
    // Opened by itself, that one may not open: a new session is, in its place.
    let mut instead_in: Option<PathBuf> = None;
    if options.opens_into_the_daw(product()) && signal.is_none() {
        let config = studio_config::load(env, &crate::library::platform(), &crate::library::read_file)
            .map_err(|why| format!("the configuration: {why}"))?;
        if !config
            .device_settings
            .as_deref()
            .is_some_and(|p| studio_engine::at_startup(p).open_home)
        {
            let places = launcher_home::Places::of(&config, crate::library::platform().data_dir.as_deref(), env);
            let latest = places.recents().list().first().map(|recent| PathBuf::from(&recent.path));
            let songs = launcher_home::drive::make(&config.songs);
            if let Err(why) = &songs {
                eprintln!("session: the songs' folder isn't there: {why}");
            }
            chosen_here = true;
            instead_in = latest.is_some().then(|| config.songs.clone());
            options.path = session_to_open(latest, places.last_is_away(), || {
                songs.is_ok().then(|| launcher_home::new_project_folder(&config.songs, None))
            });
        }
    }
    // A split app opens Home on the set's Overview (docs/apps.md: no swipe
    // between sets; Open goes into the app's own view from there).
    if product() != Product::Studio
        && let Some(setlist) = options.setlists.last()
    {
        // Ignition goes on into its own page (the laptop layout): a show
        // machine opens ready.
        let at = if product() == Product::Ignition {
            format!("setlist={setlist},tab=ignition")
        } else {
            format!("setlist={setlist}")
        };
        let _ = OPENS_AT.set(at); // Once, at launch: nothing read it yet.
    }
    // Signal Live plays through the rig's interface, as the setup says.
    let interface = signal
        .as_ref()
        .map(|signal| signal.interface(&studio_assembly::rig::open_setup(&studio_assembly::rig::home())));
    // Sessions between this user's processes: a Unix socket behind a pass.
    // A phone runs one process, and an app container's paths are longer
    // than a Unix socket's: its windows meet the engine on 127.0.0.1.
    let local = if cfg!(feature = "phone") {
        None
    } else {
        Some(studio_assembly::local_network()?)
    };
    let network_ref: Arc<dyn carrier::Network> = local
        .as_ref()
        .map_or_else(studio_assembly::network, studio_assembly::LocalNetwork::network);
    // A copy kept in a song's folder isn't that song: refused here, before
    // its folder is claimed or whoever has the song open is joined. A window
    // starts with none, and asks what's wanted of it.
    let mut asks = None;
    if let Some(path) = options.path.as_deref().filter(|_| options.import_to.is_none())
        && let Err(why) = studio_engine::refuse_in_another_songs_folder(path)
    {
        if options.headless || options.drive || studio_engine::song_it_is_beside(path).is_none() {
            return Err(why.to_string());
        }
        eprintln!("studio: {why}");
        asks = options.path.take();
    }
    // The launcher: a session folder hosted on this machine already is
    // joined, not opened twice.
    let folder = options.path.as_deref().and_then(session_folder);
    // `--join <session folder>` is the launcher's join, asked for.
    let mut folder = folder.or_else(|| {
        options
            .join
            .as_ref()
            .map(|invite| PathBuf::from(&invite.0))
            .filter(|path| path.is_dir())
    });
    // Host or join, decided by the folder's lock before anything opens it:
    // of two Studios started on one folder at once, the one that doesn't
    // get the lock never opened the folder, and joins the one that did.
    let mut not_opened = None;
    let windowed = !options.headless && !options.drive;
    let claimed = folder.as_deref().map(|folder| {
        local
            .as_ref()
            .map(|network| claim(network, folder, options.join.is_some(), windowed))
            .transpose()
    });
    let mut nowhere = None;
    let claimed = match claimed {
        // Another Session takes long to close it: the app is there all the
        // same, with none, and it opens from Home once that one is gone.
        Some(Err(why))
            if windowed
                && folder
                    .as_deref()
                    .is_some_and(|folder| studio_assembly::folder_closing(folder).is_some()) =>
        {
            eprintln!("session: {why}: started with none");
            nowhere = Some(why);
            options.path = None;
            folder = None;
            None
        }
        // Nobody asked for it: a new one in its place. With no place for one
        // either (the songs' folder can't be written), the app is there all
        // the same, with none.
        Some(Err(why)) if chosen_here => {
            let new = instead_in.as_ref().map(|songs| launcher_home::new_project_folder(songs, None));
            let made = new.map(|new| {
                let claimed = local.as_ref().map(|network| claim(network, &new, false, windowed)).transpose();
                claimed.map(|claimed| (new, claimed))
            });
            match made {
                Some(Ok((new, claimed))) => {
                    not_opened = Some(why);
                    options.path = Some(new.clone());
                    folder = Some(new);
                    claimed
                }
                none => {
                    let why = none.and_then(Result::err).unwrap_or(why);
                    eprintln!("session: no song could be opened or made ({why}): started with none");
                    nowhere = Some(format!("No new song could be made: {why}"));
                    options.path = None;
                    folder = None;
                    None
                }
            }
        }
        claimed => claimed.transpose()?.flatten(),
    };
    let mut plays_elsewhere = false;
    let (joining, mut lock) = match (&options.join, &folder) {
        (_, Some(_)) => match claimed {
            Some(Claimed::Host(lock)) => (None, Some(lock)),
            Some(Claimed::Join { invite, for_a_device }) => {
                plays_elsewhere = for_a_device;
                (Some(invite), None)
            }
            None => (None, None),
        },
        (Some(invite), None) => {
            eprintln!(
                "studio: joining by invite: its media is looked for here, not in the host's folder; join by the session folder to see it"
            );
            (Some(invite.clone()), None)
        }
        (None, None) => (None, None),
    };
    if options.for_others && joining.is_some() {
        return Err("another Session there has it open".into());
    }
    // Compile the first window's shaders while the engine opens the song.
    // The renderer still checks the adapter against the actual surface.
    #[cfg(all(feature = "window", target_os = "linux"))]
    if product() == Product::Session && !options.headless && !options.drive && env("FTS_NO_GPU_PREPARE").is_none() {
        anyrender_vello::VelloWindowRenderer::prepare();
    }
    // A session to load: the splash started now (it shows only if the load
    // takes a while), and the windows wait for the project (`splash.rs`).
    let loading = splash::wanted(options.path.as_deref(), &options.setlists, options.headless, joining.is_some(), env);
    // A song opens in Session's own window only. Keep the progress
    // window for other products, setlists and imports.
    let direct_session = product() == Product::Session
        && options.setlists.is_empty()
        && options
            .path
            .as_ref()
            .is_some_and(|p| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("session")));
    let splash = loading.as_deref().filter(|_| !direct_session).and_then(splash::Splash::spawn);
    // A joined window's engine stays silent: the host plays, and this one
    // runs the lights in time with it (`show_follow::beside`), on a clock of
    // its own and never on the window's thread, as an offline one is. It
    // finds the session's media where the host does, in the host's folder.
    // The platform's audio session, set before the sound card opens (a
    // phone's AVAudioSession; nothing on a desktop).
    let wanted = if interface.is_some() {
        audio_session::Use::Recording
    } else {
        audio_session::Use::Playing
    };
    if let Err(why) = studio_assembly::audio_session().activate(wanted) {
        tracing::warn!(error = %why, "the engine opens the sound card anyway");
    }
    if options.audio.plugins_offline {
        eprintln!("studio: plug-ins offline for this launch. Effects pass through and instruments are silent.");
    }
    let engine = Arc::new(start(
        match (&joining, options.output) {
            (Some(_), Output::SoundCard) => Output::Null,
            (_, output) => output,
        },
        joining.is_some(),
        // Always the sender (a joined window too): the 3D stage's viewer
        // hears the lights from this process's engine (`stage_pane`); it
        // binds nothing until an output is added.
        true,
        interface.as_ref().filter(|_| joining.is_none()),
        options.audio,
    )?);
    if let Some(name) = &loading {
        splash::begin(&engine, name, options.path.as_deref());
    }

    let splash = splash.map(|splash| splash.follow(engine.loading.clone(), *STARTED.get_or_init(Instant::now)));
    if let Some(output) = universe_one(options.dmx_to, options.dmx_usb.clone()) {
        send_dmx(&engine, output)?;
    }
    if let (Some(_), Some(folder)) = (&joining, &folder) {
        engine.use_media_of(folder);
    }
    if plays_elsewhere {
        engine.tell(
            "This song is playing or recording for one of your other devices, so this window has only joined it. Stop it and open Session again to record here or open another song."
                .into(),
        );
    }
    // The configuration, read once: where the songs and setlists are, who one is.
    let (config, accounts) = crate::library::open(&engine, env, &crate::library::platform(), &crate::library::read_file)
        .map_err(|why| format!("the configuration: {why}"))?;
    eprintln!(
        "studio: songs in {}, setlists in {}",
        config.songs.display(),
        config.setlists.display()
    );
    // Home's places: where new projects go, the recent projects' file.
    let places = Rc::new(crate::launcher::Places::of(
        &config,
        crate::library::platform().data_dir.as_deref(),
        env,
    ));
    places.asks.replace(asks);
    if joining.is_none()
        && let Some(folder) = &folder
    {
        places.note(folder, launcher_home::unix_ms());
    }
    // A song opened from a file that isn't a session (a REAPER project) is
    // kept as a song of its own once it's edited. In a window alone: a
    // command that opens one to look at it leaves nothing behind.
    if joining.is_none() && !options.headless && !options.drive {
        let songs = config.songs.clone();
        let recents = launcher_home::Places::of(&config, crate::library::platform().data_dir.as_deref(), env);
        let locks = places.locks.clone();
        engine.keep_untitled_in(studio_engine::UntitledHome {
            folder: Box::new(move |name| launcher_home::new_project_folder(&songs, name)),
            claim: Box::new(move |folder| locks.take(folder)),
            saved: Box::new(move |folder| recents.note(folder, launcher_home::unix_ms())),
        });
    }
    // Also with somebody else's session joined: what its computer refuses.
    let songs = config.songs.clone();
    let meanwhile = crate::library::platform().home_dir;
    engine.keep_refused_in(move |name| {
        let at = meanwhile
            .as_ref()
            .filter(|_| launcher_home::drive::is_away(&songs))
            .unwrap_or(&songs);
        launcher_home::new_project_folder(at, Some(name))
    });
    // Reference mode, asked for (`--reference`, or `reference true` in the
    // config file): before any song or setlist opens, so none
    // brings its plug-ins in, and each setlist opens in it.
    if (options.reference || config.reference) && joining.is_none() {
        engine
            .hear(setlist::Hearing::Reference)
            .map_err(|why| format!("reference mode: {why}"))?;
        eprintln!("studio: reference mode: each song's reference alone (`studio do perform.hear by=stems` to hear the stems)");
    }
    // The MIDI ports open, and the surfaces and the transport link ticked,
    // for as long as the app runs.
    if product() == Product::Session {
        recovery::watch(&engine).map_err(|e| format!("Could not start recovery worker ({e})"))?;
    }
    let _devices = crate::devices::start(&engine, wanted);
    // Following Live, asked for: Studio Link told to send its transport
    // here, again every few seconds until it's heard (Live may open later).
    // Following the Session app instead, asked for: its song and place.
    if let Some(address) = options.follow_session.clone().filter(|_| joining.is_none()) {
        let pass = crate::show_follow::pass(
            options.session_pass.clone().or_else(|| env("STUDIO_SHOW_PASS")),
            crate::show_follow::pass_file(crate::library::platform().data_dir).as_deref(),
        )?;
        crate::show_follow::follow(engine.clone(), &address, &pass)?;
    } else if let Some(host) = options.follow_ableton.clone().filter(|_| joining.is_none()) {
        follow_ableton(engine.clone(), host);
    }
    // Standing by for another computer's show, whenever it's asked to.
    if product() == Product::Session && joining.is_none() && !options.for_others {
        let pass = options.session_pass.clone().or_else(|| env("STUDIO_SHOW_PASS"));
        crate::standby::watch(engine.clone(), pass)?;
        if let Some(main) = options.standby_for.clone() {
            engine
                .do_standby(&standby::StandbyAction::StandBy { main: Some(main) })
                .map_err(|why| format!("standing by: {why}"))?;
        }
    }
    // The show link: where this app's set plays, for the apps that follow
    // it (Signal, on this machine or a phone). Session hosts it; so do
    // Ignition and Studio unless they follow another's (`--follow-session`).
    let hosts = match product() {
        // One without a window, for somebody at another device, leaves it to
        // the one at the desk.
        Product::Session => !options.for_others,
        Product::Ignition | Product::Studio => options.follow_session.is_none(),
        Product::Signal => false,
    };
    if hosts
        && joining.is_none()
        && let Some(file) = crate::show_follow::pass_file(crate::library::platform().data_dir)
    {
        crate::show_follow::host(engine.clone(), file, crate::show_follow::port(env), env("STUDIO_SHOW_LINK"))?;
    }
    // This process's own numbers: nobody else's person, device or engine
    // is the same, in this session or one it joins.
    let seed = process_seed();
    // The engine shares its session, or joins the one asked for: its own
    // `connection.*` actions, as any client's.
    engine.set_session_network(network_ref.clone());
    let connect = match &joining {
        Some(invite) => ConnectionAction::Connect { invite: invite.clone() },
        None => {
            if let Some(path) = options.path.clone() {
                if product() == Product::Session
                    && options.setlists.is_empty()
                    && options.import_to.is_none()
                    && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("session"))
                {
                    engine.open_at_playhead();
                }
                match (open(&engine, &path, options.import_to.as_deref()), &instead_in) {
                    // Nobody asked for it: a new one is opened, and it says why.
                    (Err(why), Some(songs)) if not_opened.is_none() => {
                        let new = launcher_home::new_project_folder(songs, None);
                        let claimed = local.as_ref().map(|network| claim(network, &new, false, windowed)).transpose();
                        match claimed.and_then(|claimed| open(&engine, &new, None).map(|()| claimed)) {
                            Ok(claimed) => {
                                lock = match claimed {
                                    Some(Claimed::Host(lock)) => Some(lock),
                                    _ => None,
                                };
                                places.note(&new, launcher_home::unix_ms());
                                options.path = Some(new.clone());
                                folder = Some(new);
                                not_opened = Some(why);
                            }
                            // Not a new one either (the songs' folder away): the
                            // app is there all the same.
                            Err(none) => eprintln!("session: the last song didn't open ({why}), nor a new one ({none}): started with none"),
                        }
                    }
                    (Err(why), _) if chosen_here => eprintln!("session: the session didn't open ({why}): started with none"),
                    // Asked for by a click on its file, where nobody reads
                    // the terminal: the app is there all the same, and says it.
                    (Err(why), _) if windowed && product() == Product::Session && options.import_to.is_none() => {
                        eprintln!("session: {why}: started with none");
                        nowhere = Some(not_opened_text(&path, &why));
                        (options.path, folder, lock) = (None, None, None);
                    }
                    (opened, _) => opened?,
                }
                if let Some(bpm) = options.tempo {
                    crate::machines::songs::begin_at(&engine, bpm)?;
                }
                if product() == Product::Session
                    && let Some(seconds) = crate::machines::left_at(folder.as_deref().unwrap_or(&path), options.for_others)
                    && let Err(why) = transport::Transport::execute(&*engine.transport, transport::TransportAction::SeekNow { seconds })
                {
                    tracing::debug!(%why, "the song isn't where it was left");
                }
            }
            if let Some(why) = &not_opened {
                eprintln!("studio: {why}");
                engine.tell(format!("The last song couldn't be opened, so this is a new one: {why}"));
            }
            if let Some(why) = &nowhere {
                engine.tell(why.clone());
            }
            ConnectionAction::Share
        }
    };
    // Prepare the remaining media and cached waveforms while the
    // window joins the already verified project.
    let native_song = direct_session && !options.headless && !options.drive && joining.is_none();
    if native_song {
        engine.load_remaining();
    }
    let status = engine.run(Request {
        by: Author::LOCAL,
        action: connect.into(),
    });
    // Its host closed between answering and being joined: started again, this
    // one waits for it and has the song to itself.
    if status.is_err() && joining.is_some() && options.join.is_none() {
        joined::start_again();
    }
    let status = status.map_err(|why| format!("the session: {why}"))?;
    let invite = match &joining {
        Some(invite) => invite.clone(),
        None => Invite(
            status
                .as_ref()
                .and_then(|status| status["invite"].as_str())
                .ok_or("sharing gave no invite")?
                .to_owned(),
        ),
    };
    // A folder Home opens is locked naming the relay this session is shared on.
    if joining.is_none()
        && let Some(socket) = invite.0.strip_prefix("unix:")
    {
        places.locks.share_on(PathBuf::from(socket));
        // The song started on is held as one opened from Home is: let go when
        // another is opened, and there to be opened again.
        if let (Some(folder), Some(lock)) = (&folder, lock.take()) {
            places.locks.start_with(folder, lock);
        }
    }
    // Where this app plays, for the ones that join it; or where the one
    // joined does.
    let clock = match (&local, &joining) {
        (Some(network), None) => crate::show_follow::beside::shared(&engine, network.share_clock(show_link::HOST)),
        (Some(network), Some(invite)) => {
            let (network, invite) = (network.clone(), invite.clone());
            let me = crate::show_follow::follower_peer();
            let gone = network.host_gone();
            crate::show_follow::beside::follow(
                engine.clone(),
                move || network.connect_clock(&invite, me).map_err(|why| why.to_string()),
                move || gone.is_raised(),
            )?;
            None
        }
        (None, _) => None,
    };
    let locks = places.locks.clone();
    if joining.is_none() {
        // A session with a folder is joined by the folder; one without (a
        // REAPER project imported, unsaved) by the invite it's shared on.
        eprintln!(
            "studio: hosting the session; another studio joins with `studio {}`",
            folder
                .as_deref()
                .map_or_else(|| format!("--join {}", invite.0), |folder| folder.display().to_string())
        );
    }
    let carrier = |peer: u64| {
        network_ref
            .connect(&invite, PeerId(peer))
            .map_err(|why| format!("joining the session: {why}"))
    };
    let hub = Rc::new(RefCell::new(Hub::alone(engine.clone())));
    // The setlists asked for, through the hub (what the setlist bar shows):
    // the last one shown, its first song loaded.
    if joining.is_none() {
        if product() == Product::Ignition {
            last_set::keep_folders(config.songs.clone(), config.setlists.clone());
        }
        for setlist in &options.setlists {
            match open_setlist(&mut hub.borrow_mut(), setlist) {
                // The set it last had, gone since: the app is there all the same.
                Err(why) if product() == Product::Ignition && !options.headless && !options.drive => {
                    eprintln!("ignition: {why}");
                    continue;
                }
                opened => opened?,
            }
            last_set::remember(setlist);
            // Its outside player's table, when one was written beside it.
            if crate::follow_table::load(&engine, &config, setlist)? {
                eprintln!(
                    "studio: setlist {setlist}: following an outside player reads {}",
                    crate::follow_table::table_file(&config, setlist).display()
                );
            }
        }
    }
    // Signal Live, asked for: the rig started now, before the window, so it
    // plays from the moment the engine does. On its interface the
    // instrument is the engine's first input.
    if let (Some(signal), None) = (&signal, &joining) {
        if options.path.is_none()
            && let Err(why) = transport::Transport::execute(&*engine.transport, transport::TransportAction::SetMetronome { on: false })
        {
            tracing::warn!(?why, "the metronome stayed on");
        }
        hub.borrow_mut().plan_signal_live(crate::signal_live::Plan {
            profile: signal.profile.clone().unwrap_or_else(|| crate::signal_live::PROFILE.into()),
            channel: Some(0),
            // No session: his profile file kept current, as signal-live kept it.
            autosaves: options.path.is_none(),
            ..crate::signal_live::Plan::default()
        });
        hub.borrow_mut().load_signal_live()?;
    }
    // On a real clock, the engine takes in what the windows send on a
    // thread of its own: the frames don't wait while it reads a change.
    if options.receives_apart() {
        hub.borrow_mut().receive_apart(now_ms);
    }
    let me = accounts.state();
    // The stage desk: three windows, all me, for the setlist shown; else a window a person.
    let stage = options.stage_desk.then(|| {
        let (set, kind) = shown_setlist(&engine, options.setlists.last()).unwrap_or_else(|| {
            (
                folder
                    .as_deref()
                    .and_then(Path::file_name)
                    .map_or_else(|| "Stage".to_owned(), |name| name.to_string_lossy().into_owned()),
                setlist::Kind::Show,
            )
        });
        let left_out = |window: &crate::stage::StageWindow| {
            options
                .stage_without
                .iter()
                .any(|name| window.title.split(" — ").next() == Some(name.as_str()))
        };
        crate::stage::desk(&set, kind)
            .into_iter()
            .filter(|window| !left_out(window))
            .collect::<Vec<_>>()
    });
    let windows = stage.as_ref().map_or(options.people, |desk| desk.len());
    // Requests from outside (an agent's tools) wait here for the windows.
    let control = (env("STUDIO_AGENTS").as_deref() != Some("0")).then(crate::control::Inbox::default);
    let platforms = (0..windows)
        .map(|n| {
            // The first window is me, as the account says; the others stand in.
            let (person, name) = crate::library::window(
                &me,
                if stage.is_some() { 0 } else { n },
                seed,
                PEOPLE[if stage.is_some() { 0 } else { n }],
            );
            let author = Author {
                person,
                device: DeviceId(seed.wrapping_add(100 + n as u64)),
            };
            // A window on the display's clock reads changes from elsewhere
            // apart; headless, in place (what a step drew is what it made).
            let copy = if joining.is_none()
                && product() == Product::Session
                && options.path.is_some()
                && options.setlists.is_empty()
                && let Some(copy) = engine.for_window(author.peer())
            {
                studio_assembly::local_copy(copy, author.peer(), !options.headless)
            } else if options.headless {
                studio_assembly::copy(author.peer())
            } else {
                studio_assembly::copy_reading_apart(author.peer())
            };
            let parts = Parts {
                project: copy.project,
                shared: copy.shared,
                carrier: carrier(author.peer())?,
                invite: invite.clone(),
                transport: engine.played(),
            };
            let who = Who {
                author,
                name: if joining.is_some() { format!("{name} (joined)") } else { name },
                role: Role::Member,
                device: DeviceKind::Desktop,
            };
            Ok(Platform {
                kind: if options.headless { "headless" } else { "desktop" },
                studio: {
                    let mut studio = Studio::new(who, parts, now_ms());
                    if product() == Product::Session
                        && let Some(path) = config.device_settings.as_deref()
                    {
                        let account = if n == 0 && me.signed_in { person } else { session::PersonId(0) };
                        match undo_owner(path, account, n) {
                            Ok((owner, file)) => studio.keep_undo(owner, file),
                            Err(why) => tracing::warn!(%why,"undo will last only for this window"),
                        }
                    }
                    // The first window is me; the others stand in.
                    studio.signed_in = (n == 0 && me.signed_in).then(|| comment::Writer::person(me.me.person.0, &me.me.name));
                    // The record button records through this process's engine.
                    studio.set_recorder(engine.clone());
                    Rc::new(RefCell::new(studio))
                },
                // Each window's frame loop takes in what arrived for the engine too.
                hub: Some(hub.clone()),
                now_ms,
                // Headless, the frames are ticked by hand (`headless`), not by a timer.
                next_frame: if options.headless { never } else { next_frame },
                screen: Rc::new(RefCell::new(None)),
                // The main window's host counts what it presents (`native.rs`).
                presents: false,
                keeps_time: true,
                themes: Some(config.themes.clone()),
                keymaps: Some(config.keymaps.clone()),
                // Several people: the set with the thin track panel, more timeline.
                screenset: stage
                    .as_ref()
                    .map(|desk| desk[n].screenset.to_owned())
                    .or_else(|| options.screenset.clone())
                    .unwrap_or_else(|| {
                        (if product() == Product::Ignition {
                            crate::launcher::LAUNCHER
                        } else if signal.is_some() {
                            crate::studio::SIGNAL_LIVE
                        } else if options.people > 1 || joining.is_some() {
                            crate::studio::COLLABORATE
                        } else if crate::launcher::starts_on_launcher(options.path.as_deref(), &options.setlists, stage.is_some()) {
                            crate::launcher::LAUNCHER
                        } else {
                            "Session"
                        })
                        .to_owned()
                    }),
                control: control.clone().map(|inbox| crate::control::Slot { inbox, window: n }),
                // Home and the places rail: the first window of a studio
                // that hosts, not a stage desk's.
                home: (n == 0 && joining.is_none() && stage.is_none()).then(|| places.clone()),
            })
        })
        .collect::<Result<Vec<Platform>, String>>()?;
    // Every window follows the engine to the next song it opens: a copy of
    // its own (as its first was made) and a carrier back into the session.
    {
        let mut hub = hub.borrow_mut();
        for platform in &platforms {
            hub.add_window(
                platform.studio.clone(),
                if options.headless {
                    crate::hub::Reads::InPlace
                } else {
                    crate::hub::Reads::Apart
                },
            );
        }
        let (network, invite) = (network_ref.clone(), invite.clone());
        hub.rejoin_with(Box::new(move |peer| {
            network
                .connect(&invite, PeerId(peer))
                .map(|carrier| (carrier, invite.clone()))
                .map_err(|why| format!("rejoining the session: {why}"))
        }));
    }
    // One run for an agent's work, or to look at a song once, isn't there for
    // anybody's other devices.
    let is_there = !options.headless || options.for_others || (options.keep && options.output != Output::Offline);
    if product() == Product::Session
        && joining.is_none()
        && is_there
        && let Some(data) = crate::library::platform().data_dir.as_deref()
    {
        let places = launcher_home::Places::of(&config, Some(data), env);
        crate::machines::start(&engine, &network_ref, &invite, places, data.join("studio"), options.for_others);
    }
    // Opening a session: every window has the project before any is shown.
    if loading.is_some() {
        splash::catch_up(&platforms, &hub, &engine, now_ms, Duration::from_secs(120));
        engine.loading.finish();
    }
    // A crowd of made-up collaborators, when asked for (`STUDIO_CROWD=3`):
    // real copies of the session on a thread of their own, for as long as
    // the app runs.
    let _crowd = if options.headless {
        None
    } else {
        crate::crowd::Crowd::from_env(network_ref.clone(), invite.clone(), engine.transport.clone(), seed, now_ms)
    };
    // The control socket, served once the windows are there to take its
    // requests in; gone (socket and card) when the app ends.
    let _control = match control {
        Some(inbox) => {
            // A window on screen answers shots of itself (app-shell's).
            #[cfg(feature = "window")]
            let shots = (!options.headless).then(native::shot_socket);
            #[cfg(not(feature = "window"))]
            let shots = None;
            let host = Arc::new(crate::control::Host {
                inbox,
                windows: platforms.len(),
                engine: engine.clone(),
                shots,
                who: None,
            });
            match agent_socket::serve(host, product().name(), &agent_socket::runtime_path(), folder.as_deref()) {
                Ok(serving) => {
                    let (name, me) = (product().name(), product().name().to_lowercase());
                    eprintln!(
                        "{me}: agents reach this {name} with `{me} mcp` (control socket {})",
                        serving.socket().display()
                    );
                    Some(serving)
                }
                Err(why) => {
                    eprintln!("studio: no control socket for agents: {why}");
                    None
                }
            }
        }
        None => None,
    };
    let host_gone = local.as_ref().map(studio_assembly::LocalNetwork::host_gone);
    // The host's folder is the host's to write: once it closes, nothing more
    // is done to the song here (`joined`).
    if let (Some(invite), Some(network), false) = (&joining, &local, options.drive) {
        let host = joined::Host {
            network: network.clone(),
            socket: PathBuf::from(invite.0.trim_start_matches("unix:")),
            folder: folder.clone().filter(|_| options.join.is_none()),
            named: !chosen_here,
            places: (**places).clone(),
        };
        if let Some(shown) = joined::watch(host, engine.clone(), windowed)? {
            hub.borrow_mut().joins(shown);
        }
    }
    if !options.drive {
        if !native_song {
            engine.load_remaining();
        }
        #[cfg(feature = "window")]
        if product() == Product::Session
            && !options.headless
            && joining.is_none()
            && let (Some(first), Some(views)) = (platforms.first(), crate::kept_view::folder())
        {
            crate::kept_view::keep(&engine, &first.studio, views, native_song);
        }
    }
    let ran = if options.drive {
        drive::run(&platforms, &engine, host_gone.as_ref().filter(|_| joining.is_some()))
    } else if options.headless {
        // Ignition kept running headless hosts the lights' link as its
        // window would (a controller busks it; its tests do).
        if product() == Product::Ignition
            && options.keep
            && joining.is_none()
            && let Some(settings) = crate::lights_link::LinkSettings::of_this_machine(crate::library::platform().data_dir, env)
        {
            crate::lights_link::configure(settings);
        }
        // What stops it from there on is asked for by `headless` itself.
        #[cfg(feature = "window")]
        if options.for_others {
            finishing::however_it_ends(engine.clone(), locks.clone());
        }
        headless(&platforms, &engine, options.keep, options.for_others)
    } else {
        // Each window's title: the stage desk's own (what the desktop places
        // by), else whose window it is.
        let titles: Vec<String> = platforms
            .iter()
            .enumerate()
            .map(|(n, platform)| {
                stage.as_ref().map_or_else(
                    || {
                        if native_song
                            && n == 0
                            && let Some(name) = options.path.as_deref().and_then(Path::file_stem)
                        {
                            name.to_string_lossy().into_owned()
                        } else {
                            format!("{} — {}", product().name(), platform.studio.borrow().who().name)
                        }
                    },
                    |desk| desk[n].title.clone(),
                )
            })
            .collect();
        // On KDE the stage desk places itself, for as long as it runs.
        let _placed = stage
            .as_ref()
            .filter(|_| crate::stage::on_kde(env("XDG_CURRENT_DESKTOP").as_deref()))
            .and_then(|desk| {
                let dir = env("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
                crate::stage::Placement::load(&crate::stage::kwin_script(desk, std::process::id()), &dir)
                    .inspect_err(|why| eprintln!("studio: the stage desk isn't placed: {why}"))
                    .ok()
            });
        // The splash goes when the main window draws its first frame.
        let first_frame = Box::new(move || {
            if let Some(splash) = splash {
                splash.close();
            }
        });
        // This Studio runs the lights: the phone's link opened now, at
        // launch (macOS asks about incoming connections while the splash is
        // up, not mid-show), and hosted whatever the window shows. A joined
        // window drives another Studio's lights; it hosts nothing.
        if joining.is_none()
            && let Some(settings) = crate::lights_link::LinkSettings::of_this_machine(crate::library::platform().data_dir, env)
        {
            crate::lights_link::configure(settings);
        }
        #[cfg(feature = "window")]
        {
            let maximized = options.maximized
                || options
                    .screenset
                    .as_deref()
                    .is_some_and(|set| set.trim().eq_ignore_ascii_case(crate::studio::VENUE));
            finishing::however_it_ends(engine.clone(), locks.clone());
            native::run(platforms, titles, maximized, first_frame);
        }
        // Quit: the phones' link stopped with the windows.
        crate::lights_link::unconfigure();
        #[cfg(not(feature = "window"))]
        let _ = (titles, first_frame);
        Ok(())
    };
    // From here on nobody joins it, and one started on its song waits.
    locks.closing();
    // Every edit in its file, whoever still holds the engine: before the
    // session closes, so what the others in it just sent is in it too.
    #[cfg(feature = "window")]
    finishing::finish();
    // With no window (or none ever opened) nothing above had it.
    if (options.headless && !(options.for_others && cfg!(feature = "window"))) || options.drive {
        crate::machines::ends(&engine);
        engine.finish();
    }
    // The host closing closes the session: sharing stops (the relay closes
    // every joined window and its socket and ticket go), then the lock goes.
    if joining.is_none() {
        let _ = engine.run(Request {
            by: Author::LOCAL,
            action: ConnectionAction::Disconnect.into(),
        });
    }
    drop(clock);
    // The 3D stage's viewers end with Studio (their sockets would close
    // anyway when this process does).
    #[cfg(not(target_os = "ios"))]
    for key in architect_process_view::host::keys() {
        architect_process_view::host::end(&key);
    }
    locks.let_go();
    drop(lock);
    ran
}

/// Live at `host` followed: `transport_link.connect_ableton` (a hello Studio
/// Link answers by sending its transport here), tried on a thread of its
/// own every [`FOLLOW_AGAIN`] until Live is heard, so Ignition opened
/// before Live still locks to it. Saying hello takes Live's link from any
/// other Studio it was sending to, so after that it's said only when this
/// computer's own address has changed (another network, a new lease): Live
/// is sending to one that's nobody's.
fn follow_ableton(engine: Arc<Engine>, host: String) {
    let spawned = std::thread::Builder::new().name("follow ableton".into()).spawn(move || {
        let mut said = false;
        let mut told = None;
        let at_first = engine.followed_source();
        loop {
            // Another source followed since, by hand, is left alone.
            let source = engine.followed_source();
            let live = matches!(source, Some(transport_link::Source::Osc { .. }));
            if source.is_some() && !live && source != at_first {
                std::thread::sleep(FOLLOW_AGAIN);
                continue;
            }
            if told.is_some() && !(live && hello_again(&engine.following(), told, || toward(&host))) {
                std::thread::sleep(FOLLOW_AGAIN);
                continue;
            }
            // `host:port` names Studio Link's command port too (a test's Live).
            let mut call = serde_json::json!({ "action": "transport_link.connect_ableton", "host": host });
            if let Some((name, port)) = host
                .rsplit_once(':')
                .and_then(|(name, port)| Some((name, port.parse::<u16>().ok()?)))
            {
                call["host"] = serde_json::json!(name);
                call["port"] = serde_json::json!(port);
            }
            let body: action_call::Value = serde_json::from_value(call).expect("an object");
            let action = match actions::Action::from_value(body) {
                Ok(action) => action,
                Err(why) => return tracing::warn!(error = %why, "follow ableton: the action didn't read"),
            };
            match engine.run(Request { by: Author::LOCAL, action }) {
                Ok(_) => {
                    eprintln!("{}: following Ableton Live at {host}", product().name().to_lowercase());
                    told = toward(&host);
                    if told.is_none() {
                        return;
                    }
                }
                Err(why) if !said => {
                    said = true;
                    eprintln!(
                        "{}: Ableton Live at {host} not heard yet ({why:?}); trying again every {} s",
                        product().name().to_lowercase(),
                        FOLLOW_AGAIN.as_secs()
                    );
                }
                Err(_) => {}
            }
            std::thread::sleep(FOLLOW_AGAIN);
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(error = %why, "follow ableton: no thread to say hello from");
    }
}

/// This computer's address as `host` (a name or address, a port or none)
/// sees it; nothing is sent.
fn toward(host: &str) -> Option<std::net::IpAddr> {
    use std::net::ToSocketAddrs as _;
    let to = host
        .to_socket_addrs()
        .or_else(|_| (host, transport_link::COMMAND_PORT).to_socket_addrs())
        .ok()?
        .next()?;
    let any: std::net::IpAddr = if to.is_ipv4() {
        std::net::Ipv4Addr::UNSPECIFIED.into()
    } else {
        std::net::Ipv6Addr::UNSPECIFIED.into()
    };
    let socket = std::net::UdpSocket::bind((any, 0)).ok()?;
    socket.connect(to).ok()?;
    socket.local_addr().ok().map(|at| at.ip())
}

/// Whether Live, told to send to `told`, is to be told again: it's gone
/// quiet, still followed, and this computer is at another address `now`.
fn hello_again(
    following: &transport_link::Following,
    told: Option<std::net::IpAddr>,
    now: impl FnOnce() -> Option<std::net::IpAddr>,
) -> bool {
    following.lock == Some(transport_link::Lock::Lost)
        && following.role == transport_link::Role::Follow
        && !following.detached
        && now().is_some_and(|now| told != Some(now))
}

/// How often a launch that follows Live says hello again until heard.
const FOLLOW_AGAIN: Duration = Duration::from_secs(3);

/// The session folder `path` opens, if it's one: a folder (made if it
/// isn't there), or the `.session` in one. Another program's project (a
/// `.rpp`, a `.logicx`, which is a folder) opens into no folder.
///
/// Decided from one look at the path: asked as two (is it a folder? is it
/// there at all?), a folder another Studio made between the two answers
/// read as neither, and this one opened it without the lock (two Studios
/// started on one new folder at once both hosted it).
fn session_folder(path: &Path) -> Option<PathBuf> {
    let folder = match std::fs::metadata(path) {
        Ok(found) => found.is_dir() && project_import::ImportSource::at(path).is_none(),
        Err(why) => why.kind() == std::io::ErrorKind::NotFound && !is_project_file(path),
    };
    if folder {
        return Some(path.to_path_buf());
    }
    path.extension()
        .is_some_and(|extension| extension == "session")
        .then(|| path.parent().map(Path::to_path_buf))
        .flatten()
}

/// The kinds of file Studio opens beside another program's
/// ([`project_import::ImportSource`]) (a path that isn't there and
/// isn't one of these is a session folder to make: `Song.v2` is a folder).
const PROJECT_FILES: [&str; 3] = ["session", "json", "studio"];

/// Whether `path` names a file Studio opens or imports, by its extension.
pub(crate) fn is_project_file(path: &Path) -> bool {
    project_import::ImportSource::of(path).is_some()
        || path
            .extension()
            .is_some_and(|extension| PROJECT_FILES.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// The session Session opens when it's handed none: the latest one still
/// on the disk, else a new empty one (`new`, made when it's opened). None,
/// and it opens on Home, when there's no place for one, or the one opened
/// last is on a drive that isn't connected (`last_is_away`): an older one
/// from somewhere else isn't what was left.
fn session_to_open(latest: Option<PathBuf>, last_is_away: bool, new: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if last_is_away {
        return None;
    }
    latest.or_else(new)
}

/// `studio new [name] [flags…]` as `studio <songs>/<name> [flags…]`: the
/// songs' folder's first free "Untitled", "Untitled 2"… (or `name`, or
/// "<name> 2"…), which opening makes. Any other command line as it is.
fn new_project_args(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, String> {
    let Some(("new", rest)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) else {
        return Ok(args.to_vec());
    };
    let (wanted, rest) = match rest.split_first() {
        Some((name, rest)) if !name.starts_with("--") => (Some(name.as_str()), rest),
        _ => (None, rest),
    };
    let config = studio_config::load(env, &crate::library::platform(), &crate::library::read_file)
        .map_err(|why| format!("the configuration: {why}"))?;
    launcher_home::drive::make(&config.songs)?;
    let folder = launcher_home::new_project_folder(&config.songs, wanted);
    Ok(std::iter::once(folder.display().to_string()).chain(rest.iter().cloned()).collect())
}

/// Whether this process hosts a session folder or joins its host.
enum Claimed {
    Host(studio_assembly::FolderLock),
    Join {
        invite: Invite,
        /// That one has no window, and plays or records for somebody at
        /// another device just now.
        for_a_device: bool,
    },
}

/// Host `folder`, or join whoever hosts it on this machine. The relay is
/// readied first (its socket answers), the lock taken naming it, and only
/// then is the folder opened, by the winner alone; a loser's relay stops
/// unshared. One that's closing it is waited for, not joined: `windowed`,
/// with a window that says so. So is Session's own without a window, there
/// for somebody at another device: it closes for a window that wants its
/// song, unless it's playing or recording for them. `only_join`: hosting
/// isn't asked for (`--join <folder>`).
fn claim(network: &studio_assembly::LocalNetwork, folder: &Path, only_join: bool, windowed: bool) -> Result<Claimed, String> {
    let mut for_a_device = false;
    if windowed && !only_join && product() == Product::Session && studio_assembly::folder_host(folder).is_some() {
        match crate::machines::lets_go(folder) {
            Some(true) => {
                eprintln!("session: the song was open for another device: it goes on in this window");
                if !crate::machines::until_let_go(folder) {
                    return Err("the song isn't open here: the Session that had it for another device is still closing it. Open it again in a moment.".into());
                }
            }
            plays => for_a_device = plays.is_some(),
        }
    }
    let join = |holder: studio_assembly::FolderHost| {
        eprintln!(
            "studio: {} is open in Studio already (process {}): joining it",
            folder.display(),
            holder.pid
        );
        Claimed::Join {
            invite: Invite::socket(&holder.socket.to_string_lossy()),
            for_a_device,
        }
    };
    if let Some(holder) = studio_assembly::folder_host(folder) {
        return Ok(join(holder));
    }
    until_closed(folder, windowed)?;
    // Another that waited too may have been quicker.
    if let Some(holder) = studio_assembly::folder_host(folder) {
        return Ok(join(holder));
    }
    if only_join {
        return Err(format!("nobody hosts {} on this machine", folder.display()));
    }
    launcher_home::drive::make(folder)?;
    let socket = network.ready_to_share().map_err(|why| format!("the session's relay: {why}"))?;
    let mut claimed = studio_assembly::claim_folder(folder, &socket);
    // It began to close since it was asked.
    if claimed.as_ref().is_err_and(|why| why.kind() == std::io::ErrorKind::ResourceBusy) {
        until_closed(folder, windowed)?;
        claimed = studio_assembly::claim_folder(folder, &socket);
    }
    match claimed.map_err(|why| format!("{}: {why}", folder.display()))? {
        studio_assembly::FolderClaim::Host(lock) => {
            if let Some(dead) = &lock.took_over {
                eprintln!(
                    "studio: took {} over from process {}, which had stopped",
                    folder.display(),
                    dead.pid
                );
            }
            Ok(Claimed::Host(lock))
        }
        studio_assembly::FolderClaim::Join(holder) => {
            network.not_sharing();
            Ok(join(holder))
        }
    }
}

/// How long a Session that's closing is waited for: it takes a moment, or a
/// few seconds with a slow plug-in or drive.
const CLOSES_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// Wait for a Session that's closing `folder`, if one is, saying so once it
/// takes longer than a moment: on the terminal and, `windowed`, on screen.
///
/// # Errors
/// It's still closing after [`CLOSES_WITHIN`].
fn until_closed(folder: &Path, windowed: bool) -> Result<(), String> {
    let name = folder
        .file_name()
        .map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
    let mut said = None;
    let closed = studio_assembly::until_folder_closed(folder, CLOSES_WITHIN, |other| {
        eprintln!(
            "studio: waiting for another Session (process {}) to close {}",
            other.pid,
            folder.display()
        );
        if windowed && std::env::var("STUDIO_SPLASH").as_deref() != Ok("0") {
            said = splash::Splash::waiting(&name);
        }
    });
    drop(said);
    closed
        .then_some(())
        .ok_or_else(|| format!("{name} isn't open: another Session is still closing it. Open it again in a moment."))
}

/// The input channels the desktop engine opens at most: the recorder's
/// most (`recorder::MAX_CHANNELS`).
const RECORDING_INPUTS: u16 = 64;

/// Whether the engine takes the output device's own rate, so the device is
/// asked for it before the engine starts. Asking opens the device: an app
/// that plays offline or to nowhere never does (PipeWire's ALSA plug-in can
/// wait for ever as it closes one, about once in 500 starts, and a headless
/// app for an agent then never opened its control socket).
fn runs_at_the_outputs_rate(product: Product, output: Output, on_interface: bool) -> bool {
    product == Product::Ignition && output == Output::SoundCard && !on_interface
}

/// The file this device's chosen output is kept in, for an engine on a sound card.
fn saved_output(output: Output) -> Option<std::path::PathBuf> {
    if output != Output::SoundCard {
        return None;
    }
    let env = |name: &str| std::env::var(name).ok();
    studio_config::load(&env, &crate::library::platform(), &crate::library::read_file)
        .ok()?
        .device_settings
}

/// The engine, on the sound card or offline (on the rig's `interface`,
/// when Signal Live asked for one). Without a sound card it runs offline,
/// and says so.
fn start(
    output: Output,
    heard_beside: bool,
    send_dmx: bool,
    interface: Option<&signal_performance::setup::RigSetup>,
    audio: AudioRun,
) -> Result<Engine, String> {
    let config = Config {
        output,
        heard_beside,
        dmx: if send_dmx {
            studio_engine::DmxOutput::Sender
        } else {
            studio_engine::DmxOutput::Off
        },
        // Prepare Buffer Guard here. Opening the device settings applies
        // its on/off choice. Block and window changes take effect at restart.
        buffer_guard: Some(studio_engine::BufferGuard::default()),
        prepare_set: crate::PREPARE_SET,
        // Every channel the input device has, to the recorder's most: a
        // track records from any of them (a device with fewer opens its own).
        // Ignition records nothing: the recorder's room for 64 is 117 MB.
        inputs: if product() == Product::Ignition {
            Config::default().inputs
        } else {
            RECORDING_INPUTS
        },
        ..Config::default()
    };
    // Ignition plays the reference on whatever the computer plays on: the
    // engine runs at that output's own rate (a Mac's speakers sit at 44.1
    // kHz and a 48 kHz stream on them runs no blocks: Play sent, never
    // heard). Media of another rate is resampled as it's read.
    let asks = runs_at_the_outputs_rate(product(), output, interface.is_some());
    let config = match asks.then(|| studio_engine::output_rate("")).flatten() {
        Some(hz) if hz > 0 => {
            tracing::info!(hz, "the engine at the output's rate");
            Config {
                rate: time::SampleRate::constant(hz),
                ..config
            }
        }
        _ => config,
    };
    let config = match interface {
        Some(rig) if output == Output::SoundCard => {
            tracing::info!(rig = %rig.name, device = %rig.device, input = rig.input_channel + 1, "signal live: the rig's interface");
            studio_engine::rig::on_interface(config, rig)
        }
        _ => config,
    };
    let mut config = audio.configure(config);
    if product() == Product::Session
        && interface.is_none()
        && let Some(path) = saved_output(output)
    {
        let saved = studio_engine::at_startup(&path);
        if (8000..=384000).contains(&saved.output.sample_rate) {
            config.rate = time::SampleRate::constant(saved.output.sample_rate);
        }
        config.buffer_guard = Some(studio_engine::BufferGuard {
            block: saved
                .render_ahead
                .block_frames
                .clamp(render_ahead::FEWEST_BLOCK, render_ahead::MOST_BLOCK),
            window_ms: saved.render_ahead.depth_ms.clamp(1, render_ahead::MOST_MS),
        });
    }
    let started = audio.engine(config).or_else(|why| match saved_output(output) {
        // The system's default won't open; the interface chosen here may.
        Some(path) if interface.is_none() => match studio_engine::on_saved_output(config, &path) {
            Some(config) => audio.engine(config),
            None => Err(why),
        },
        _ => Err(why),
    });
    let started = started.or_else(|why| {
        if output != Output::SoundCard {
            return Err(why);
        }
        eprintln!("studio: no sound card ({why}): waiting for one");
        audio.engine(Config {
            waits_for_card: true,
            ..config
        })
    });
    match (started, output) {
        (Ok(engine), _) => Ok(engine),
        (Err(why), Output::SoundCard) => {
            eprintln!("studio: no sound card ({why}); rendering offline instead");
            start(Output::Offline, heard_beside, send_dmx, None, audio)
        }
        (Err(why), Output::Offline | Output::Null) => Err(why.to_string()),
    }
}

/// The setlist `id` opened through the hub: shown in the setlist bar,
/// its first song that's here loaded as the session (or, open already,
/// switched to).
/// The name and kind of setlist `id`, as the engine's setlists have it.
fn shown_setlist(engine: &Engine, id: Option<&String>) -> Option<(String, setlist::Kind)> {
    use setlist::SetlistStore as _;
    let store = engine.setlist_store()?;
    let id = id?;
    store
        .setlists()
        .setlists()
        .find(|setlist| &setlist.id.0 == id)
        .map(|setlist| (setlist.name.clone(), setlist.details.kind))
}

fn open_setlist(hub: &mut Hub, id: &str) -> Result<(), String> {
    use setlist::SetPerformer as _;
    let started = Instant::now();
    hub.perform(
        setlist::PerformAction::OpenSetlist {
            setlist: setlist::SetlistId(id.to_owned()),
            from: None,
        },
        now_ms(),
    )
    .map_err(|why| format!("setlist {id}: {why}"))?;
    let followed = hub.engine().performer().and_then(|performer| performer.followed());
    eprintln!(
        "studio: setlist {id}: playing {} ({}) in {:.0?}",
        followed.as_ref().map_or("nothing", |f| f.title.as_str()),
        followed.as_ref().map_or("", |f| f.folder.as_str()),
        started.elapsed()
    );
    Ok(())
}

/// Universe 1 as the launch's flags ask: sACN to `to` (unicast, priority
/// 100), out of the USB port `usb` (its default rate and timing), or both;
/// a changed frame at most 40 times a second, a keepalive a second.
/// Where `--dmx-to` sends: `<ip>`, on sACN's port, or `<ip>:<port>`.
fn dmx_destination(to: &str) -> Option<std::net::SocketAddrV4> {
    to.parse()
        .ok()
        .or_else(|| to.parse().ok().map(|ip| std::net::SocketAddrV4::new(ip, 5568)))
}

fn universe_one(to: Option<std::net::SocketAddrV4>, usb: Option<dmx_out::UsbDevice>) -> Option<dmx_out::Output> {
    let sacn = to.map(|to| {
        dmx_out::OutputKind::Sacn(dmx_out::Sacn {
            multicast: false,
            unicast: vec![dmx_out::Destination {
                ip: to.ip().octets(),
                port: to.port(),
            }],
            ..dmx_out::Sacn::default()
        })
    });
    let usb = usb.map(|device| dmx_out::OutputKind::Usb(dmx_out::Usb::new(device)));
    let kinds: Vec<dmx_out::OutputKind> = sacn.into_iter().chain(usb).collect();
    (!kinds.is_empty()).then_some(dmx_out::Output {
        universe: 1,
        enabled: true,
        kinds,
        max_hz: 40.0,
        keepalive_hz: 1.0,
    })
}

/// `output` patched through the engine's own action (`dmx_output.add_output`).
fn send_dmx(engine: &Engine, output: dmx_out::Output) -> Result<(), String> {
    let call = serde_json::from_value(serde_json::json!({"action": "dmx_output.add_output", "output": output}))
        .map_err(|why| format!("--dmx-to/--dmx-usb: {why}"))?;
    let request = Request::from_value(call).map_err(|why| format!("--dmx-to/--dmx-usb: {why}"))?;
    engine
        .run(request)
        .map(|_| ())
        .map_err(|why| format!("--dmx-to/--dmx-usb: {why:?}"))
}

/// Whether `path`, which isn't there, may be made a new song's folder: not
/// when it reads as a song that was meant to be there (a `.session` file),
/// or a word that isn't one of the app's commands.
fn makes_a_song(path: &Path) -> Result<(), String> {
    let file = path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("session"));
    if file {
        return Err(format!("there's no song at {}", path.display()));
    }
    if path.components().count() == 1 && !path.is_absolute() {
        let name = path.display();
        return Err(format!(
            "\"{name}\" is no command and no song here. A new song: `new \"{name}\"`, or `./{name}` for a folder here"
        ));
    }
    Ok(())
}

/// What the window says of a song it was started with that didn't open: the
/// song by its name, then why, without saying where it is twice.
fn not_opened_text(path: &Path, why: &str) -> String {
    let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy();
    if why.contains("locked by another process") {
        return format!(
            "\u{201c}{name}\u{201d} is still open in another Session, or that one is still closing. Open it again in a moment."
        );
    }
    let why = why
        .strip_prefix(&*path.to_string_lossy())
        .map_or(why, |rest| rest.trim_start_matches([',', ':', ' ']));
    format!("\u{201c}{name}\u{201d} couldn't be opened: {why}")
}

/// Open `path`: a session folder (made if it isn't there), or a file the
/// engine imports; a song old Studio saved, imported into `import_to` when
/// it's given, and refused (the import offered) when it isn't.
fn open(engine: &Engine, path: &Path, import_to: Option<&Path>) -> Result<(), String> {
    if let Some(to) = import_to {
        let report = engine.import_old_session(path, to, false).map_err(|why| why.to_string())?;
        eprintln!(
            "studio: imported {} ({}) into {}: {} actions; {} things it holds aren't carried yet",
            path.display(),
            report.format,
            report.folder,
            report.actions,
            report.not_carried.len()
        );
        for note in &report.not_carried {
            eprintln!("studio:   {}: {}", note.place, note.said);
        }
        return Ok(());
    }
    if !path.exists() && !is_project_file(path) {
        makes_a_song(path)?;
        engine.new_session(path).map_err(|why| why.to_string())?;
        eprintln!("studio: a new session in {}", path.display());
        return Ok(());
    }
    match engine.open(path) {
        Ok(Open::Session(how, actions)) => eprintln!("studio: opened {} ({how:?}, {actions} actions from its text)", path.display()),
        Ok(Open::Imported(not_carried)) => {
            eprintln!(
                "studio: imported {} ({} things it holds aren't carried yet)",
                path.display(),
                not_carried.len()
            );
            for entry in &not_carried {
                eprintln!("studio:   {}", entry.said);
            }
        }
        Err(why @ studio_engine::OpenError::OldSession { .. }) => {
            return Err(format!("{why}; or run Studio again with `--import-to <new session folder>`"));
        }
        Err(why) => return Err(why.to_string()),
    }
    Ok(())
}

/// Headless windows have no page to put styles or a title on. Give
/// those components their document before the first render.
fn headless_app() -> dioxus::prelude::VirtualDom {
    use dioxus::document::{Document, NoOpDocument};
    let document: Rc<dyn Document> = Rc::new(NoOpDocument);
    dioxus::prelude::VirtualDom::new(crate::screen::App).with_root_context(document)
}

/// Draw each window off screen for two seconds of real frames, and print
/// what it showed and how it performed.
fn headless(platforms: &[Platform], engine: &Engine, keep: bool, for_others: bool) -> Result<(), String> {
    use dioxus::prelude::*;
    if keep {
        return headless_kept(platforms, for_others.then_some(engine));
    }
    for platform in platforms {
        let mut dom = headless_app().with_root_context(platform.clone());
        dom.rebuild_in_place();
        let screen = platform.screen.borrow().clone().ok_or("the window didn't build")?;
        let mut perf = None;
        for _ in 0..125 {
            std::thread::sleep(Duration::from_micros(16_667));
            dom.in_runtime(|| screen.tick());
            dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
            perf = dom.in_runtime(|| screen.perf.peek().clone()).or(perf);
        }
        let studio = platform.studio.borrow();
        let project = studio.project();
        println!(
            "{}: {} tracks, {} items, {} regions; {} others here; {}",
            studio.who().name,
            project.tracks.len(),
            project.items.all().len(),
            project.marks.regions().len(),
            studio.others().len(),
            perf.map_or_else(|| "no report".to_owned(), |perf| perf.line())
        );
    }
    println!("engine: {}, {:?}", engine.device_name(), engine.device_status());
    Ok(())
}

// layout:allow(static) set by a signal handler, which can reach nothing else
static STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this program was told to end.
pub(crate) fn is_stopped() -> bool {
    STOPPED.load(std::sync::atomic::Ordering::Relaxed)
}

/// End a kept headless Session, for the reason `why`.
pub(crate) fn stop(why: &str) {
    eprintln!("session: {why}: it ends");
    STOPPED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// SIGTERM and SIGINT end a kept headless Studio's loop, so it returns and
/// takes its sockets and lock away (a killed one leaves them for the next
/// start to clear).
pub(crate) fn stop_on_signal() {
    extern "C" fn stop(_: libc::c_int) {
        STOPPED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: the handler only stores to an atomic, which is signal-safe.
        unsafe { libc::signal(signal, stop as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
}

/// Every window drawn off screen and ticked at 60 Hz until the process is
/// stopped: a Studio for agents to act on (`--headless --keep`). One that
/// plays on `for_others`, at another device, stops once they've gone, and
/// ends after a while.
fn headless_kept(platforms: &[Platform], for_others: Option<&Engine>) -> Result<(), String> {
    let mut windows = Vec::new();
    for platform in platforms {
        let mut dom = headless_app().with_root_context(platform.clone());
        dom.rebuild_in_place();
        let screen = platform.screen.borrow().clone().ok_or("the window didn't build")?;
        windows.push((dom, screen));
    }
    eprintln!("studio: headless, kept running: stop it to end");
    stop_on_signal();
    let inbox = platforms.iter().find_map(|p| p.control.as_ref().map(|slot| &slot.inbox));
    let period = Duration::from_micros(16_667);
    let mut next = std::time::Instant::now() + period;
    let (mut rests, mut looked) = (Rests::default(), std::time::Instant::now());
    // For a try of it, that many times sooner.
    let faster = std::env::var("STUDIO_RESTS_FASTER").ok().and_then(|times| times.parse().ok());
    while !is_stopped() {
        let wait = next.saturating_duration_since(std::time::Instant::now());
        if let Some(inbox) = inbox {
            inbox.wait(wait);
        } else {
            std::thread::sleep(wait);
        }
        let tick = std::time::Instant::now() >= next;
        if tick {
            next = std::time::Instant::now() + period;
        }
        if let Some(engine) = for_others.filter(|_| looked.elapsed() >= Duration::from_secs(1)) {
            looked = std::time::Instant::now();
            let others = |platform: &Platform| !platform.studio.borrow().others().is_empty();
            let somebody = crate::machines::has_guests() || platforms.iter().any(others);
            crate::machines::somebody_is_here(somebody);
            match rests.next(Looks::at(engine, somebody), looked, faster.unwrap_or(1)) {
                Next::GoesOn => {}
                Next::Stops => {
                    if let Err(why) = transport::Transport::execute(&*engine.transport, transport::TransportAction::Stop) {
                        tracing::debug!(%why, "it plays on for nobody");
                    }
                }
                Next::Ends => stop("nobody has been at the song for a while"),
            }
        }
        for (dom, screen) in &mut windows {
            if tick {
                dom.in_runtime(|| screen.tick());
            } else if !screen
                .platform
                .control
                .as_ref()
                .is_some_and(|slot| dom.in_runtime(|| slot.serve(screen, &screen.platform)) != 0)
            {
                continue;
            }
            // Its tasks too, as a window's document polls them (the lights'
            // link host is one): each woken one run, nothing waited on.
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            if std::pin::pin!(dom.wait_for_work()).poll(&mut cx).is_ready() {
                dom.process_events();
            }
            dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
        }
    }
    eprintln!("studio: stopped");
    Ok(())
}

/// The local slot is stable across process restarts. It never supplies
/// the peer ID: concurrent copies must keep independent operation counters.
fn undo_owner(settings: &std::path::Path, person: session::PersonId, window: usize) -> std::io::Result<(u64, std::fs::File)> {
    use std::io::{Read, Write};
    let folder = settings.with_file_name("undo");
    std::fs::create_dir_all(&folder)?;
    for slot in 0u64.. {
        let path = folder.join(format!("{}-{window}-{slot}", person.0));
        let mut file = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(std::fs::TryLockError::Error(why)) => return Err(why),
        }
        let mut bytes = [0; 8];
        if file.metadata()?.len() == 0 {
            bytes = process_seed().to_le_bytes();
            file.write_all(&bytes)?;
            file.sync_data()?;
        } else {
            file.read_exact(&mut bytes)?;
        }
        return Ok((u64::from_le_bytes(bytes), file));
    }
    unreachable!()
}

#[test]
fn personal_undo_is_local_to_one_window_and_account() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device");
    let open = |person| undo_owner(&path, session::PersonId(person), 0).unwrap();
    let (mine, lock) = open(1);
    assert_ne!(mine, open(2).0);
    let other = open(1);
    assert_ne!(mine, other.0);
    drop(lock);
    assert_eq!(mine, open(1).0);
}

/// A number no other studio on this machine has now: the process id and
/// the clock, through the standard library's random hash keys.
fn process_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos()),
    );
    // Room for a few people above it.
    hasher.finish() >> 8
}

fn now_ms() -> f64 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0
}

fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// How often the window ticks, Hz: Blitz doesn't say when it refreshes.
const TICK_HZ: f64 = 60.0;

/// Blitz doesn't say when it refreshes, so the window ticks at
/// [`TICK_HZ`], on a grid of the clock: a tick's own work doesn't put the
/// next one off (a wait of a whole period after each ticked at about 55 Hz,
/// and the meters with it).
fn next_frame() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(futures_timer::Delay::new(Duration::from_secs_f64(
        until_next_tick(now_ms(), TICK_HZ) / 1_000.0,
    )))
}

/// How long from `now` (ms) to the next tick of a `hz` grid, ms: never
/// none, so a tick that ran late waits for the next one rather than
/// ticking twice.
fn until_next_tick(now: f64, hz: f64) -> f64 {
    let period = 1_000.0 / hz;
    let next = ((now / period).floor() + 1.0) * period;
    next - now
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Started by a click on a song's file, the window is the only place that
    /// can say why it didn't open.
    #[test]
    fn a_song_that_does_not_open_is_named_with_the_reason() {
        let song = Path::new("/songs/Shore/Mix/Shore.session");
        assert_eq!(
            not_opened_text(song, "/songs/Shore/Mix/Shore.session, line 9, column 8: it isn't Styx"),
            "\u{201c}Shore\u{201d} couldn't be opened: line 9, column 8: it isn't Styx"
        );
        let taken = "/songs/Shore/Mix/.session-history: the history file: Locking error: File is locked by another process";
        let said = not_opened_text(song, taken);
        assert!(said.starts_with("\u{201c}Shore\u{201d} is still open in another Session"), "{said}");
    }

    #[test]
    fn a_headless_window_has_a_document_before_it_draws() {
        use dioxus::prelude::{ScopeId, try_consume_context};
        let app = headless_app();
        let document = app.in_scope(ScopeId::ROOT, try_consume_context::<Rc<dyn dioxus::document::Document>>);
        assert!(document.is_some());
    }

    /// Another Studio that Live was told to send to keeps it; a computer
    /// back on the network at another address says where it is now.
    #[test]
    fn live_is_told_again_only_when_this_computer_has_moved() {
        use transport_link::{Following, Lock, Role};
        let (home, moved) = ("192.168.1.5".parse().ok(), "192.168.1.9".parse().ok());
        let quiet = Following {
            lock: Some(Lock::Lost),
            role: Role::Follow,
            ..Following::default()
        };
        assert!(hello_again(&quiet, home, || moved));
        assert!(!hello_again(&quiet, home, || home), "told already");
        assert!(!hello_again(&quiet, home, || None), "no network yet");
        let heard = Following {
            lock: Some(Lock::Locked),
            ..quiet
        };
        assert!(!hello_again(&heard, home, || moved));
        let detached = Following { detached: true, ..quiet };
        assert!(!hello_again(&detached, home, || moved), "let go of by hand");
        assert_eq!(toward("127.0.0.1"), "127.0.0.1".parse().ok());
        assert_eq!(toward("127.0.0.1:9100"), "127.0.0.1".parse().ok());
    }

    #[test]
    fn the_open_files_limit_is_raised_to_what_the_system_allows() {
        assert_eq!(
            open_files::wanted(256, u64::MAX),
            Some(10_240),
            "macOS: unlimited hard, but no more than OPEN_MAX"
        );
        assert_eq!(open_files::wanted(1_024, 4_096), Some(4_096), "up to the hard limit");
        assert_eq!(open_files::wanted(10_240, u64::MAX), None, "already there");
        assert_eq!(open_files::wanted(65_536, 524_288), None, "never lowered");
    }

    #[test]
    fn the_window_ticks_on_a_grid_whatever_a_tick_costs() {
        let period = 1_000.0 / 60.0;
        assert!((until_next_tick(0.0, 60.0) - period).abs() < 1e-9, "from a tick: a period");
        assert!(
            (until_next_tick(5.0, 60.0) - (period - 5.0)).abs() < 1e-9,
            "a tick that took 5 ms waits the rest"
        );
        assert!(
            (until_next_tick(2.0 * period + 1.0, 60.0) - (period - 1.0)).abs() < 1e-9,
            "one that overran a whole period waits for the next tick, not two at once"
        );
        // A minute of ticks each costing 3 ms: still 60 a second.
        let (mut now, mut ticks) = (0.0, 0);
        while now < 60_000.0 {
            now += 3.0;
            now += until_next_tick(now, 60.0);
            ticks += 1;
        }
        assert_eq!(ticks, 3_600);
    }

    #[test]
    fn a_folder_there_or_not_yet_made_is_a_session_folder_and_a_project_file_is_not() {
        let root = tempfile::tempdir().expect("a folder");
        let made = root.path().join("Song");
        std::fs::create_dir(&made).expect("made");
        assert_eq!(session_folder(&made), Some(made.clone()), "there");
        let new = root.path().join("New Song");
        assert_eq!(session_folder(&new), Some(new.clone()), "not made yet: it will be");
        let rpp = root.path().join("Song.rpp");
        std::fs::write(&rpp, "<REAPER_PROJECT\n>").expect("a project file");
        assert_eq!(session_folder(&rpp), None, "a project file opens into no folder");
        assert_eq!(
            session_folder(&made.join("Song.session")),
            Some(made),
            "a session's text: its folder"
        );
    }

    #[test]
    fn a_name_with_a_dot_that_isnt_a_project_file_is_a_folder_to_make() {
        let root = tempfile::tempdir().expect("a folder");
        let dotted = root.path().join("Song.v2");
        assert_eq!(session_folder(&dotted), Some(dotted.clone()), "not a kind of file Studio opens");
        assert_eq!(session_folder(&root.path().join("Live Set.als")), None, "an Ableton set is a file");
        assert_eq!(session_folder(&root.path().join("Song.RPP")), None, "whatever its case");
        for file in ["Song.ptf", "Song.pts", "Song.aaf", "Song.logicx"] {
            assert_eq!(
                session_folder(&root.path().join(file)),
                None,
                "{file} is another program's, not a folder to make"
            );
        }
        let logic = root.path().join("There.logicx");
        std::fs::create_dir(&logic).unwrap();
        assert_eq!(session_folder(&logic), None, "a Logic project is a folder, and no song's");
    }

    #[test]
    fn studio_new_opens_the_next_free_untitled_in_the_songs_folder_and_keeps_its_flags() {
        let root = tempfile::tempdir().expect("a folder");
        let songs = root.path().join("Songs");
        std::fs::create_dir_all(songs.join("Untitled")).expect("one there already");
        let env = |name: &str| (name == studio_config::ENV_SONGS).then(|| songs.display().to_string());
        let args = |line: &[&str]| {
            new_project_args(&line.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>(), &env).expect("a command line")
        };
        assert_eq!(
            args(&["new", "--null"]),
            [songs.join("Untitled 2").display().to_string(), "--null".to_owned()]
        );
        assert_eq!(args(&["new", "Sleigh Ride"]), [songs.join("Sleigh Ride").display().to_string()]);
        assert_eq!(args(&["Song", "--null"]), ["Song", "--null"], "anything else as it is");
    }

    #[test]
    fn a_song_that_isnt_there_is_said_not_made() {
        let refused = |path: &str| makes_a_song(Path::new(path)).unwrap_err();
        assert_eq!(refused("Songs/First/First.session"), "there's no song at Songs/First/First.session");
        assert!(refused("actions").starts_with("\"actions\" is no command and no song here"));
        for made in ["Songs/First", "./First", "/tmp/First"] {
            assert_eq!(makes_a_song(Path::new(made)), Ok(()), "{made}");
        }
    }

    fn parsed(args: &[&str]) -> Result<Options, String> {
        Options::parse(&args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_kept_window_leaves_engine_receive_off_the_command_thread() {
        let mut window = parsed(&["--headless", "--keep", "--null"]).unwrap();
        assert!(window.receives_apart());
        window.headless = false;
        window.keep = false;
        assert!(window.receives_apart());
        assert!(!parsed(&["--headless"]).unwrap().receives_apart());
        assert!(!parsed(&["--drive", "--keep"]).unwrap().receives_apart());
    }

    #[test]
    fn plugins_offline_leaves_the_saved_chain_ready_for_a_normal_launch() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Test.session");
        let text = r#"version 1
tempo {bpm 120, signature 4/4}
tracks (
    {id 1, name Track}
)
signal-chains (
    {owner {track 1}, name "Track", lanes ({name "Main", blocks ({id "7", kind {signal "comp"}, params {"1" 0.4}})})}
)
"#;
        std::fs::write(&path, text).unwrap();
        let expected = session_text::from_text(text).unwrap().effects;
        assert!(expected.block(7).is_some());
        for (args, unavailable) in [(&["--plugins-offline", "--offline"][..], 1), (&["--offline"][..], 0)] {
            let asked = parsed(args).unwrap();
            let engine = asked
                .audio
                .engine(Config {
                    output: asked.output,
                    ..Config::default()
                })
                .unwrap();
            engine.open(&path).unwrap();
            assert_eq!(engine.effects().len(), 1);
            assert_eq!(engine.effects_off().unwrap().len(), unavailable);
            assert_eq!(engine.recovery_state().effects, expected);
            let saved = engine.save().unwrap();
            let reopened = session_text::from_text(&std::fs::read_to_string(saved).unwrap()).unwrap();
            assert_eq!(reopened.effects, expected);
        }
    }

    #[test]
    fn null_block_and_serial_audio_are_process_local() {
        let asked = parsed(&["--null", "--null-block", "128", "--serial-audio"]).unwrap();
        let config = asked.audio.configure(Config {
            output: asked.output,
            ..Config::default()
        });
        assert_eq!(config.block_frames, 128);
        assert_eq!(config.workers, Some(0));
        assert_eq!(parsed(&["--null"]).unwrap().audio.configure(Config::default()).workers, None);
        assert!(parsed(&["--null-block", "128"]).is_err());
        assert!(parsed(&["--null", "--null-block", "0"]).is_err());
        assert!(parsed(&["--null", "--null-block", "8193"]).is_err());
    }

    /// Session handed nothing opens the latest session, else a new one;
    /// handed a folder, a setlist or a join, or headless, it opens that.
    #[test]
    fn session_handed_nothing_opens_the_latest_session_else_a_new_one() {
        let mut windowed = parsed(&[]).unwrap();
        windowed.headless = false;
        assert_eq!(
            windowed.opens_into_the_daw(Product::Session),
            !cfg!(feature = "phone"),
            "a phone opens Home"
        );
        assert!(!windowed.opens_into_the_daw(Product::Studio));
        for handed in [
            &["Songs/Demo"][..],
            &["--setlist", "recital"],
            &["--join", "unix:/tmp/s.sock"],
            &["--stage-desk"],
        ] {
            let mut options = parsed(handed).unwrap();
            options.headless = false;
            assert!(!options.opens_into_the_daw(Product::Session), "{handed:?}");
        }
        let mut headless = parsed(&[]).unwrap();
        headless.headless = true;
        assert!(
            !headless.opens_into_the_daw(Product::Session),
            "headless (an agent's) opens nothing it wasn't handed"
        );
        let latest = PathBuf::from("/songs/Demo");
        let opens = |latest: Option<&PathBuf>, last_is_away, new: Option<&str>| {
            super::session_to_open(latest.cloned(), last_is_away, || new.map(PathBuf::from))
        };
        assert_eq!(opens(Some(&latest), false, None), Some(latest.clone()));
        assert_eq!(opens(None, false, Some("/songs/Untitled")), Some("/songs/Untitled".into()));
        // The songs' drive away: Home, which says so, not an older song from
        // somewhere else.
        assert_eq!(opens(None, false, None), None);
        assert_eq!(opens(Some(&latest), true, Some("/songs/Untitled")), None);
    }

    /// The output is asked its rate (which opens it) only by an Ignition
    /// that plays on it: an app with no sound of its own (`--offline`,
    /// `--null`: the headless ones agents start) leaves the sound card alone.
    #[test]
    fn an_app_that_plays_nowhere_never_asks_the_sound_card() {
        for product in [Product::Studio, Product::Session, Product::Signal, Product::Ignition] {
            for output in [Output::Offline, Output::Null] {
                assert!(!super::runs_at_the_outputs_rate(product, output, false), "{product:?}, {output:?}");
            }
            assert_eq!(
                super::runs_at_the_outputs_rate(product, Output::SoundCard, false),
                product == Product::Ignition,
                "{product:?} on the card"
            );
        }
        assert!(
            !super::runs_at_the_outputs_rate(Product::Ignition, Output::SoundCard, true),
            "a rig's interface has its own rate"
        );
    }

    #[test]
    fn a_show_goes_out_of_a_usb_port_from_the_launch() {
        assert!(parsed(&["--reference"]).unwrap().reference && !parsed(&[]).unwrap().reference);
        let options = parsed(&["--setlist", "recital", "--dmx-usb", "serial:A10K"]).unwrap();
        assert_eq!(options.dmx_usb, Some(dmx_out::UsbDevice::Serial("A10K".into())));
        let output = universe_one(options.dmx_to, options.dmx_usb).expect("universe 1 goes out");
        assert_eq!(output.universe, 1);
        assert_eq!(
            output.kinds,
            vec![dmx_out::OutputKind::Usb(dmx_out::Usb::new(dmx_out::UsbDevice::Serial(
                "A10K".into()
            )))]
        );
        assert!(output.check().is_ok(), "the engine's rule takes it");

        let both = parsed(&["--dmx-to", "127.0.0.1", "--dmx-usb", "/dev/ttyUSB0"]).unwrap();
        let output = universe_one(both.dmx_to, both.dmx_usb).unwrap();
        let protocols: Vec<dmx_out::Protocol> = output.kinds.iter().map(dmx_out::OutputKind::protocol).collect();
        assert_eq!(
            protocols,
            [dmx_out::Protocol::Sacn, dmx_out::Protocol::Usb],
            "one universe, both ways"
        );
        assert!(output.check().is_ok());

        assert!(universe_one(None, None).is_none(), "no flag, no output");
        assert!(parsed(&["--dmx-usb"]).is_err());
        assert!(parsed(&["--dmx-usb", "serial:"]).is_err());
    }

    /// `--dmx-to <ip>` is sACN's port; `<ip>:<port>` reaches a viewer
    /// beside another (`visualizer-3d --sacn-port 15568`).
    #[test]
    fn dmx_goes_to_an_address_on_sacns_port_or_the_port_given() {
        let sacn_to = |args: &[&str]| -> Vec<dmx_out::Destination> {
            let options = parsed(args).unwrap();
            match &universe_one(options.dmx_to, None).expect("universe 1 goes out").kinds[0] {
                dmx_out::OutputKind::Sacn(sacn) => sacn.unicast.clone(),
                other => panic!("sACN, not {other:?}"),
            }
        };
        assert_eq!(
            sacn_to(&["--dmx-to", "127.0.0.1"]),
            [dmx_out::Destination {
                ip: [127, 0, 0, 1],
                port: 5568
            }]
        );
        assert_eq!(
            sacn_to(&["--dmx-to", "127.0.0.1:15568"]),
            [dmx_out::Destination {
                ip: [127, 0, 0, 1],
                port: 15568
            }]
        );
        assert!(parsed(&["--dmx-to", "the viewer"]).is_err());
        assert!(parsed(&["--dmx-to", "127.0.0.1:"]).is_err());
    }
}

mod recovery;

#[cfg(test)]
mod large_session;
