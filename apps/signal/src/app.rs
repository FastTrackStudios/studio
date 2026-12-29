//! `signal` and `signal-ios`: the rig (`docs/apps.md`). Opens on a set's Overview (its songs
//! and their rigs); a song goes into Signal's view (Signal · Switches ·
//! Macros · Browser). No rig plays until Load is pressed.
//!
//! ```sh
//! signal                                        # standalone: the rig on this computer
//! signal --follow-session stage.local --session-pass P
//!                                               # the show's Signal device, following Session
//! signal --remote-device                        # the Signal device, for controllers alone
//! signal --control rig.local [--rig-pass P]     # a controller of the device's rig
//!   [--setlist NAME] [--profile NAME] [--load] [--size WxH]
//!                                               # --load: the rig loaded at once
//! signal shot OUT.png [flags] [--scale 2] [--click SELECTOR|@X,Y]...
//!                                               # drawn with no screen, pressed, saved as a PNG
//! signal import-old OLD-RIG-DIR SIGNAL-HOME [--library SONGS SETLISTS]
//!                                               # old Signal's rig into a Signal home (`import_old`)
//! signal factory-build OLD-RIG-DIR apps/signal/factory
//!                                               # its presets and Worship profile as the factory library
//! ```
//!
//! The library is Studio's (`studio-config`: `STUDIO_SONGS`,
//! `STUDIO_SETLISTS`, the config file); Signal's home is
//! `signal-performance-store`'s (the profiles, the setup, the captures).
//! On a phone (the `phone` feature) the library is the app's Documents,
//! given the made-up set on a first launch.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

#[path = "song_player.rs"]
mod song_player;

use dioxus::prelude::*;
use signal_assembly::{Desktop, Plan};
use signal_pages::{HostRef, Mode, SignalApp};

/// The window's first size, logical px.
const SIZE: (u32, u32) = (1280, 820);
/// The room a Mac's close / minimise / zoom buttons take at the top left,
/// in points.
#[cfg(target_os = "macos")]
const MAC_BUTTONS: f32 = 76.0;
/// Under this width (logical px) the window is a phone's.
const PHONE: f64 = 600.0;
/// The profile Load plays when none is named.
const PROFILE: &str = "Worship Guitar";

pub fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|first| first == "import-old") {
        return crate::import_old::run(&args[1..]);
    }
    if args.first().is_some_and(|first| first == "factory-build") {
        return crate::import_old::factory_build(&args[1..]);
    }
    let (shot_to, args) = match args.split_first() {
        Some((first, rest)) if first == "shot" => match rest.split_first() {
            Some((out, rest)) => (Some(PathBuf::from(out)), rest.to_vec()),
            None => {
                eprintln!("signal shot OUT.png [flags] [--scale 2] [--click SELECTOR]...");
                return ExitCode::from(2);
            }
        },
        _ => (None, args),
    };
    let shooting = shot_to.is_some();
    let options = match Options::parse(&args) {
        // A shot is drawn with no screen and plays nothing: it never loads a
        // rig, whatever launch.json says (the interface may be the live one's).
        Ok(options) => {
            let options = options.with_launch(&Launch::read(&signal_assembly::signal_home()));
            Options {
                into_rig: options.load,
                load: options.load && !shooting,
                ..options
            }
        }
        Err(why) => {
            eprintln!("signal: {why}");
            return ExitCode::from(2);
        }
    };
    // The factory library into Signal's home (the user's own files win).
    if !matches!(options.mode, Mode::Controller { .. })
        && let Some(factory) = crate::factory::bundled()
    {
        match crate::factory::install(&factory, &signal_assembly::signal_home()) {
            Ok(done) => {
                tracing::info!(factory = %factory.display(), written = done.written, kept = done.kept, "signal: the factory library installed")
            }
            Err(why) => tracing::warn!(%why, "signal: the factory library wasn't installed"),
        }
    }
    let desktop = match open(&options) {
        Ok(desktop) => desktop,
        Err(why) => {
            eprintln!("signal: {why}");
            return ExitCode::FAILURE;
        }
    };
    // The window's control socket, while it's open: `signal mcp` attaches
    // to it and drives the window (`signal_live.*`, docs/signal/mcp.md). A
    // controller drives a device's rig, and a shot is drawn and gone: neither
    // serves one.
    #[cfg(all(unix, feature = "agent"))]
    let _served = (shot_to.is_none() && !matches!(options.mode, Mode::Controller { .. }))
        .then(|| signal_assembly::serve_agents(&desktop))
        .and_then(|served| {
            served
                .inspect(|serving| tracing::info!(socket = %serving.socket().display(), "signal: agents reach the window"))
                .map_err(|why| tracing::warn!(%why, "signal: the window serves no control socket"))
                .ok()
        });
    // The owner's agents, through the hub on the stage computer (the iPad,
    // docs/mcp/devices.md): only when the owner said so on this device.
    #[cfg(unix)]
    let _linked = if shot_to.is_none() { link_agents(&options, &desktop) } else { None };
    // The hub the owner's devices link to (the stage computer, `--hub`).
    #[cfg(all(unix, not(target_os = "ios")))]
    let _hub = (options.hub && shot_to.is_none())
        .then(|| match options.session_pass.as_deref() {
            Some(pass) => signal_assembly::device::hub(&format!("0.0.0.0:{}", signal_assembly::device::HUB_PORT), pass)
                .map_err(|why| tracing::warn!(%why, "signal: no hub"))
                .ok(),
            None => {
                tracing::warn!("signal: --hub needs the show's pass (--session-pass) to let devices in");
                None
            }
        })
        .flatten();
    let host = HostRef(desktop);
    match shot_to {
        Some(out) => shot(
            host,
            &out,
            options.size,
            options.scale,
            options.as_playing,
            &options.clicks,
            &options.keys,
        ),
        None => {
            window(host, options.size);
            ExitCode::SUCCESS
        }
    }
}

/// This window linked to the hub, as `options` say (`--agents`, the hub
/// being `--relay` or else the computer followed, behind the show's pass).
#[cfg(unix)]
fn link_agents(options: &Options, desktop: &Desktop) -> Option<device_link::link::Linked> {
    let access = device_link::Access::named(options.agents.as_deref()?)?;
    if access == device_link::Access::Off {
        return None;
    }
    let followed = match &options.mode {
        Mode::Device { session } => session.clone(),
        _ => None,
    };
    let Some(relay) = options
        .relay
        .clone()
        .or_else(|| followed.map(|host| host.split(':').next().unwrap_or_default().to_owned()))
    else {
        tracing::warn!("signal: --agents needs a hub to link to (--relay, or the computer followed)");
        return None;
    };
    let Some(pass) = options.session_pass.clone() else {
        tracing::warn!("signal: --agents needs the show's pass (--session-pass)");
        return None;
    };
    let name = options.device_name.clone().unwrap_or_else(|| {
        if cfg!(target_os = "ios") {
            "Signal on the iPad".to_owned()
        } else {
            "Signal on the desktop".to_owned()
        }
    });
    signal_assembly::device::link(desktop.agents(), signal_assembly::device::Linking { relay, pass, access, name })
        .map_err(|why| tracing::warn!(%why, "signal: agents can't reach this window"))
        .ok()
}

/// How Signal opens when it's started with nothing said (from the Dock or
/// Finder): `launch.json` in Signal's home, Signal's own file. Flags and
/// `STUDIO_SONGS`/`STUDIO_SETLISTS` say otherwise when given.
#[derive(Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
struct Launch {
    /// The library's songs and setlists folders.
    songs: Option<PathBuf>,
    setlists: Option<PathBuf>,
    /// The set to open on.
    setlist: Option<String>,
    /// Load the rig at once.
    load: bool,
    /// Follow the show on this computer (`stage.local`, `host:port`): the
    /// iPad's way to `--follow-session`, which it can't be given.
    follow: Option<String>,
    /// The show's pass (`--session-pass`): following it, and the hub's.
    session_pass: Option<String>,
    /// Agents may reach this Signal through the hub: `off` (the default),
    /// `read` or `control` (`--agents`).
    agents: Option<String>,
    /// The hub to link to, when not the computer followed (`--relay`).
    relay: Option<String>,
    /// What agents see this Signal as (`--device-name`).
    device_name: Option<String>,
    /// Host the hub the owner's devices link to (`--hub`).
    hub: bool,
    /// The last rig chosen (`last-rig.json`, written as a rig starts): a
    /// plain start loads it and opens into it.
    #[serde(skip)]
    last_rig: Option<String>,
}

#[derive(serde::Deserialize)]
struct LastRig {
    profile: String,
}

impl Launch {
    /// The file in Signal's home `home` (none when it isn't there or doesn't read).
    fn read(home: &Path) -> Launch {
        let last_rig = std::fs::read_to_string(home.join(signal_assembly::LAST_RIG))
            .ok()
            .and_then(|text| serde_json::from_str::<LastRig>(&text).ok())
            .map(|last| last.profile)
            .filter(|name| !name.trim().is_empty());
        Launch {
            last_rig,
            ..Launch::read_file(home)
        }
    }

    fn read_file(home: &Path) -> Launch {
        let path = home.join("launch.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => Launch::parse(&text).unwrap_or_else(|why| {
                tracing::warn!(path = %path.display(), %why, "signal: launch.json doesn't read");
                Launch::default()
            }),
            Err(_) => Launch::default(),
        }
    }

    fn parse(text: &str) -> Result<Launch, String> {
        serde_json::from_str(text).map_err(|why| why.to_string())
    }
}

/// What Signal was asked for.
struct Options {
    mode: Mode,
    setlist: Option<String>,
    profile: String,
    session_pass: Option<String>,
    rig_pass: Option<String>,
    /// Agents reach this Signal through a hub (`--agents read|control`).
    agents: Option<String>,
    relay: Option<String>,
    device_name: Option<String>,
    /// Host the hub (`--hub`).
    hub: bool,
    load: bool,
    /// `--profile` was given.
    profile_named: bool,
    /// Open into the rig (a shot draws it without loading one).
    into_rig: bool,
    size: (u32, u32),
    clicks: Vec<String>,
    /// A shot's keys pressed after its clicks (`--key ctrl+2`).
    keys: Vec<String>,
    /// A shot's device pixels a layout pixel (`--scale`, 1 unless said).
    scale: f32,
    /// A shot draws the rig as playing (`--as-playing`).
    as_playing: bool,
    /// The library's folders from `launch.json`, under the environment's.
    songs: Option<PathBuf>,
    setlists: Option<PathBuf>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let (mode, rest) = Mode::parse(args)?;
        let mut options = Options {
            mode,
            setlist: None,
            profile: PROFILE.to_owned(),
            session_pass: None,
            rig_pass: None,
            agents: None,
            relay: None,
            device_name: None,
            hub: false,
            load: false,
            profile_named: false,
            into_rig: false,
            size: SIZE,
            clicks: Vec::new(),
            keys: Vec::new(),
            scale: 1.0,
            as_playing: false,
            songs: None,
            setlists: None,
        };
        let mut rest = rest.iter();
        while let Some(arg) = rest.next() {
            let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--setlist" => options.setlist = Some(value()?),
                "--profile" => {
                    options.profile = value()?;
                    options.profile_named = true;
                }
                "--session-pass" => options.session_pass = Some(value()?),
                "--agents" => options.agents = Some(value()?),
                "--relay" => options.relay = Some(value()?),
                "--device-name" => options.device_name = Some(value()?),
                "--hub" => options.hub = true,
                "--rig-pass" => options.rig_pass = Some(value()?),
                "--click" => options.clicks.push(value()?),
                // A key pressed after the clicks (`ctrl+2`).
                "--key" => options.keys.push(value()?),
                // A shot's device pixels a layout pixel (2: Retina).
                "--scale" => options.scale = value()?.parse().map_err(|_| "--scale takes a number, as 2".to_owned())?,
                "--load" => options.load = true,
                // A shot drawn as if the rig played (the pages gallery).
                "--as-playing" => options.as_playing = true,
                "--size" => {
                    let size = value()?;
                    options.size = size
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                        .ok_or_else(|| format!("--size takes WxH, not {size}"))?;
                }
                other => return Err(format!("{other}: not one of Signal's flags")),
            }
        }
        Ok(options)
    }

    /// `launch` filling in what wasn't asked for: a set named, Load, the
    /// library's folders. Started with any flag, only its folders count.
    fn with_launch(self, launch: &Launch) -> Options {
        let bare = self.setlist.is_none() && !self.load && matches!(self.mode, Mode::Standalone);
        let remembered = launch.last_rig.clone().filter(|_| bare && !self.profile_named);
        // A plain start follows the computer launch.json names (the iPad's
        // only way to); a mode given by flag wins.
        let mode = match (&self.mode, &launch.follow) {
            (Mode::Standalone, Some(host)) if !host.trim().is_empty() => Mode::Device {
                session: Some(host.trim().to_owned()),
            },
            _ => self.mode.clone(),
        };
        Options {
            setlist: self.setlist.or_else(|| launch.setlist.clone().filter(|_| bare)),
            // A plain start plays a rig at once (no start page, docs/apps.md):
            // the one remembered, else the factory Worship profile.
            load: self.load || bare,
            profile: remembered.unwrap_or(self.profile),
            songs: launch.songs.clone(),
            setlists: launch.setlists.clone(),
            mode,
            session_pass: self.session_pass.or_else(|| launch.session_pass.clone()),
            agents: self.agents.or_else(|| launch.agents.clone()),
            relay: self.relay.or_else(|| launch.relay.clone()),
            device_name: self.device_name.or_else(|| launch.device_name.clone()),
            hub: self.hub || launch.hub,
            ..self
        }
    }
}

/// Signal on this computer, as `options` say: the library's folders, the
/// rig on the sound card, the links of the mode.
fn open(options: &Options) -> Result<Rc<Desktop>, String> {
    let env = |name: &str| std::env::var(name).ok();
    let platform = studio_config::Platform {
        config_dir: dirs::config_dir(),
        data_dir: dirs::data_dir(),
        home_dir: dirs::home_dir(),
    };
    let read = |path: &Path| match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    };
    let config = studio_config::load(&env, &platform, &read).map_err(|why| why.to_string())?;
    // The environment's folders, else `launch.json`'s, else the config's.
    let config = studio_config::Config {
        songs: env("STUDIO_SONGS")
            .map(PathBuf::from)
            .or_else(|| options.songs.clone())
            .unwrap_or(config.songs),
        setlists: env("STUDIO_SETLISTS")
            .map(PathBuf::from)
            .or_else(|| options.setlists.clone())
            .unwrap_or(config.setlists),
        ..config
    };
    #[cfg(feature = "phone")]
    let config = phone_library(config);
    let home = signal_assembly::signal_home();
    let data = dirs::data_dir().unwrap_or_default().join("signal");
    let session_pass = options.session_pass.clone().or_else(|| env("STUDIO_SHOW_PASS"));
    let feed = song_player::Feed::default();
    let (make_rig, hold) = signal_assembly::sound_card_rig_and_song(&home, {
        let feed = feed.clone();
        move |filler| feed.give(filler)
    });
    // Before the card opens: a phone gives no input, and stops with its
    // screen locked, until it's told this records (nothing on a desktop).
    if let Err(why) = studio_assembly::audio_session().activate(audio_session::Use::Recording) {
        tracing::warn!(error = %why, "signal: the sound card opens anyway");
    }
    let desktop = Desktop::open(Plan {
        mode: options.mode.clone(),
        songs: config.songs,
        setlists: config.setlists,
        make_rig,
        song: Some(Box::new(feed.player(hold))),
        home,
        profile: options.profile.clone(),
        setlist: options.setlist.clone(),
        session_pass,
        rig_pass_file: data.join("rig-link.pass"),
        rig_pass: options.rig_pass.clone(),
        rig_port: signal_assembly::RIG_PORT,
        load: options.load,
        into_rig: options.into_rig,
    })?;
    tracing::info!(mode = options.mode.kind(), "signal: opened");
    Ok(Rc::new(desktop))
}

/// A phone's library: the app's Documents (what the Files app shows of it;
/// on a desktop `<data>/signal-ios`), the made-up set written there when it
/// has none.
#[cfg(feature = "phone")]
fn phone_library(config: studio_config::Config) -> studio_config::Config {
    let root = if cfg!(target_os = "ios") {
        // An iOS app's HOME is its own container.
        std::env::var_os("HOME").map_or_else(|| PathBuf::from("Documents"), |home| PathBuf::from(home).join("Documents"))
    } else {
        dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("signal-ios")
    };
    let folders = library_bundle::Folders::in_root(&root);
    let store = signal_assembly::setlist_store(&folders.songs, &folders.setlists);
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs() / 86_400).unwrap_or_default());
    match library_bundle::give_made_up(&folders, today, &*store) {
        Ok(true) => tracing::info!(folder = %folders.setlists.display(), "signal: an empty library given the made-up set"),
        Ok(false) => {}
        Err(why) => tracing::warn!(error = %why, "signal: the made-up set wasn't written"),
    }
    studio_config::Config {
        songs: folders.songs,
        setlists: folders.setlists,
        ..config
    }
}

/// Signal in a window (Blitz), its width followed.
fn window(host: HostRef, size: (u32, u32)) {
    // iOS looks the scene delegate up by Info.plist's name.
    #[cfg(target_os = "ios")]
    crate::ios_scene::register();
    let attributes = dioxus_native::WindowAttributes::default()
        .with_title("Signal")
        .with_surface_size(dioxus_native::LogicalSize::new(f64::from(size.0), f64::from(size.1)));
    // A Mac's title bar drawn through: the app's own top bar under the
    // window's buttons (old Studio's window, `engine-host`'s `native`).
    #[cfg(target_os = "macos")]
    let attributes = attributes.with_platform_attributes(Box::new(
        dioxus_native::winit::platform::macos::WindowAttributesMacOS::default()
            .with_titlebar_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_hidden(true),
    ));
    dioxus_native::launch_cfg_with_props(
        Window,
        WindowProps {
            host,
            width: f64::from(size.0),
        },
        vec![],
        vec![Box::new(attributes)],
    );
}

/// The system's file dialog over `window`: `asked` has the file once it's
/// picked.
#[cfg(not(target_os = "ios"))]
fn ask_file(window: &dyn dioxus_native::winit::window::Window, asked: signal_live_view::FileAsked) {
    // Linux's dialog tells `AMP.NAM` from `amp.nam`: both are offered.
    let ends = [asked.kind.to_owned(), asked.kind.to_uppercase()];
    let dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .add_filter(asked.kind, &ends)
        .pick_file();
    spawn(async move {
        if let Some(file) = dialog.await {
            (asked.chosen)(usable(&asked, file.path()));
        }
    });
}

/// The file picked at `path`, or what to say about one `asked` can't play
/// (the dialog's own reading panics at a file that can't be read).
#[cfg(not(target_os = "ios"))]
fn usable(asked: &signal_live_view::FileAsked, path: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(path).map_err(|why| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        format!("{} can't be read: {}", name.display(), why.kind())
    })?;
    asked.plays(&bytes).map(|()| path.to_owned())
}

/// The window: Signal at the window's width (its surface over its scale).
#[component]
fn Window(host: HostRef, width: f64) -> Element {
    // What the window is now (a phone's fills its screen, whatever was asked).
    let window = dioxus_native::use_window();
    let mut surface = use_signal(|| {
        let size = window.surface_size().width;
        if size > 0 { f64::from(size) } else { width }
    });
    let mut scale = use_signal(|| window.scale_factor().max(1.0));
    // The title bar is drawn through on a Mac: the strip of tabs leaves the
    // window's buttons their room, and a press on its empty stretch moves
    // the window.
    #[cfg(target_os = "macos")]
    {
        let (dragged, zoomed) = (window.clone(), window.clone());
        use_context_provider(move || app_shell::ui::WindowControls {
            minimize: None,
            toggle_maximize: Some(Callback::new(move |()| zoomed.set_maximized(!zoomed.is_maximized()))),
            close: None,
            drag: Some(Callback::new(move |()| {
                if let Err(why) = dragged.drag_window() {
                    tracing::debug!(%why, "signal: the window didn't move");
                }
            })),
            focused: None,
            system_lights: Some(MAC_BUTTONS),
        });
    }
    // iOS: winit's window handed to the app's scene, or it is never shown.
    #[cfg(target_os = "ios")]
    {
        let handle = dioxus_native::use_raw_window_handle();
        use_hook(move || {
            if let dioxus_native::winit::raw_window_handle::RawWindowHandle::UiKit(view) = handle {
                crate::ios_scene::window_created(view.ui_view);
            }
        });
    }
    // A file of the player's own for a block whose file is missing (a phone
    // has no dialog here).
    #[cfg(not(target_os = "ios"))]
    {
        let window = window.clone();
        use_context_provider(|| signal_live_view::AskFile(Callback::new(move |asked| ask_file(&*window, asked))));
    }
    // An effect panel's key held as the window loses the keyboard is let go.
    let mut focus = effect_panel::window::use_window_focus();
    // The panels and the opening screen move less when the system says so.
    effect_panel::window::use_less_motion(use_hook(studio_assembly::less_motion));
    dioxus_native::use_window_event(move |event, _| match event {
        dioxus_native::winit::event::WindowEvent::Focused(has) => focus.set(effect_panel::window::WindowFocus(*has)),
        dioxus_native::winit::event::WindowEvent::SurfaceResized(size) => surface.set(f64::from(size.width)),
        dioxus_native::winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => scale.set(*scale_factor),
        _ => {}
    });
    // The first-run telemetry notice and Settings, over the window (a shot is
    // of `SignalApp` alone, and has neither).
    let telemetry = telemetry_view::use_telemetry();
    let width = surface() / scale();
    // Clear of the foot bar, and of a phone's pill of pages.
    let foot = if width < PHONE { 110.0 } else { 72.0 };
    rsx! {
        SignalApp { host, width }
        telemetry_view::SettingsSheet { telemetry }
        telemetry_view::TelemetryNotice { telemetry, foot }
    }
}

/// Signal drawn with no screen at `size`, each of `clicks` pressed in turn,
/// written to `out`.
fn shot(host: HostRef, out: &Path, size: (u32, u32), scale: f32, as_playing: bool, clicks: &[String], keys: &[String]) -> ExitCode {
    let started = Instant::now();
    let now = || started.elapsed().as_secs_f64() * 1e3;
    let vdom = VirtualDom::new_with_props(SignalApp, signal_pages::SignalAppProps::new(host, f64::from(size.0)));
    let vdom = if as_playing {
        vdom.with_root_context(signal_pages::ShownPlaying)
    } else {
        vdom
    };
    // A headless window reports no size: the screen is told it.
    let vdom = vdom.with_root_context(signal_live_view::InitialWindow(f64::from(size.0), f64::from(size.1)));
    let mut window = headless_window::Headless::scaled(vdom, size, scale, now());
    window.settle_until_quiet(now(), std::time::Duration::from_millis(300), std::time::Duration::from_secs(5));
    for click in clicks {
        // Painted first, as a window paints every frame: a canvas learns its
        // size from its paint (the arrangement's clicks land by it).
        let _ = window.pixels();
        window.settle_until_quiet(now(), std::time::Duration::from_millis(300), std::time::Duration::from_secs(5));
        // `@X,Y`: a point (on a canvas, where no selector reaches).
        let point = click
            .strip_prefix('@')
            .and_then(|xy| xy.split_once(','))
            .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)));
        let Some(at) = point.or_else(|| window.middle(click)) else {
            eprintln!("signal shot: nothing matches {click}");
            return ExitCode::FAILURE;
        };
        window.move_to(at, false, now());
        window.down(at, now());
        window.up(at, now());
        window.settle_until_quiet(now(), std::time::Duration::from_millis(300), std::time::Duration::from_secs(5));
    }
    for combo in keys {
        if !window.press(combo, now()) {
            eprintln!("signal shot: {combo} isn't a key (ctrl+2, cmd+shift+z)");
            return ExitCode::FAILURE;
        }
        window.settle_until_quiet(now(), std::time::Duration::from_millis(300), std::time::Duration::from_secs(5));
    }
    match headless_window::write_png(out, &window.pixels()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("signal shot: {}: {why}", out.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    fn options(args: &[&str]) -> Options {
        Options::parse(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>()).expect("flags")
    }

    #[test]
    fn a_bare_start_takes_launch_json_and_flags_win() {
        let launch =
            Launch::parse(r#"{"songs": "/lib/Songs", "setlists": "/lib/Setlists", "setlist": "recital", "load": true}"#).expect("a launch");
        let bare = options(&[]).with_launch(&launch);
        assert_eq!(bare.setlist.as_deref(), Some("recital"));
        assert!(bare.load);
        assert_eq!(bare.songs.as_deref(), Some(Path::new("/lib/Songs")));
        let asked = options(&["--setlist", "sunday"]).with_launch(&launch);
        assert_eq!(asked.setlist.as_deref(), Some("sunday"));
        assert!(!asked.load, "a start with flags loads only when asked");
        let none = options(&[]).with_launch(&Launch::default());
        assert!(none.setlist.is_none() && none.songs.is_none());
        assert!(none.load, "a first start, nothing remembered, plays the factory rig");
        assert_eq!(none.profile, PROFILE);
        let remembered = Launch {
            last_rig: Some("Worship Bass".into()),
            ..Launch::default()
        };
        let plain = options(&[]).with_launch(&remembered);
        assert!(plain.load, "a remembered rig loads on a plain start");
        assert_eq!(plain.profile, "Worship Bass");
        let named = options(&["--profile", "Rock"]).with_launch(&remembered);
        assert_eq!(named.profile, "Rock", "--profile wins");
        assert!(Launch::parse("[").is_err());
    }

    #[test]
    #[cfg(not(target_os = "ios"))]
    fn a_picked_file_that_cant_be_read_or_played_says_so() {
        let desk = tempfile::tempdir().expect("a folder");
        let amp = desk.path().join("amp.nam");
        let asked = signal_live_view::FileAsked {
            missing: "{captures}/amp.nam".to_owned(),
            kind: "nam",
            chosen: Rc::new(|_| {}),
        };
        assert_eq!(usable(&asked, &amp), Err("amp.nam can't be read: entity not found".to_owned()));
        std::fs::write(&amp, "notes").expect("written");
        assert_eq!(usable(&asked, &amp), Err("that isn't an amp capture (.nam)".to_owned()));
        std::fs::write(&amp, r#"{"architecture": "LSTM"}"#).expect("written");
        assert_eq!(usable(&asked, &amp), Ok(amp));
    }
}
