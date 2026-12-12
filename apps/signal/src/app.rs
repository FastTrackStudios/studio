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
//! signal shot OUT.png [flags] [--click SELECTOR]...
//!                                               # drawn with no screen, pressed, saved as a PNG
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

use dioxus::prelude::*;
use signal_assembly::{Desktop, Plan};
use signal_pages::{HostRef, Mode, SignalApp};

/// The window's first size, logical px.
const SIZE: (u32, u32) = (1280, 820);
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
    let (shot_to, args) = match args.split_first() {
        Some((first, rest)) if first == "shot" => match rest.split_first() {
            Some((out, rest)) => (Some(PathBuf::from(out)), rest.to_vec()),
            None => {
                eprintln!("signal shot OUT.png [flags] [--click SELECTOR]...");
                return ExitCode::from(2);
            }
        },
        _ => (None, args),
    };
    let options = match Options::parse(&args) {
        Ok(options) => options,
        Err(why) => {
            eprintln!("signal: {why}");
            return ExitCode::from(2);
        }
    };
    let host = match open(&options) {
        Ok(host) => host,
        Err(why) => {
            eprintln!("signal: {why}");
            return ExitCode::FAILURE;
        }
    };
    match shot_to {
        Some(out) => shot(host, &out, options.size, &options.clicks),
        None => {
            window(host, options.size);
            ExitCode::SUCCESS
        }
    }
}

/// What Signal was asked for.
struct Options {
    mode: Mode,
    setlist: Option<String>,
    profile: String,
    session_pass: Option<String>,
    rig_pass: Option<String>,
    load: bool,
    size: (u32, u32),
    clicks: Vec<String>,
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
            load: false,
            size: SIZE,
            clicks: Vec::new(),
        };
        let mut rest = rest.iter();
        while let Some(arg) = rest.next() {
            let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--setlist" => options.setlist = Some(value()?),
                "--profile" => options.profile = value()?,
                "--session-pass" => options.session_pass = Some(value()?),
                "--rig-pass" => options.rig_pass = Some(value()?),
                "--click" => options.clicks.push(value()?),
                "--load" => options.load = true,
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
}

/// Signal on this computer, as `options` say: the library's folders, the
/// rig on the sound card, the links of the mode.
fn open(options: &Options) -> Result<HostRef, String> {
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
    #[cfg(feature = "phone")]
    let config = phone_library(config);
    let home = signal_assembly::signal_home();
    let data = dirs::data_dir().unwrap_or_default().join("signal");
    let session_pass = options.session_pass.clone().or_else(|| env("STUDIO_SHOW_PASS"));
    let desktop = Desktop::open(Plan {
        mode: options.mode.clone(),
        songs: config.songs,
        setlists: config.setlists,
        make_rig: signal_assembly::sound_card_rig(&home),
        home,
        profile: options.profile.clone(),
        setlist: options.setlist.clone(),
        session_pass,
        rig_pass_file: data.join("rig-link.pass"),
        rig_pass: options.rig_pass.clone(),
        rig_port: signal_assembly::RIG_PORT,
        load: options.load,
    })?;
    tracing::info!(mode = options.mode.kind(), "signal: opened");
    Ok(HostRef(Rc::new(desktop)))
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
    dioxus_native::use_window_event(move |event, _| match event {
        dioxus_native::winit::event::WindowEvent::SurfaceResized(size) => surface.set(f64::from(size.width)),
        dioxus_native::winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => scale.set(*scale_factor),
        _ => {}
    });
    rsx! { SignalApp { host, width: surface() / scale() } }
}

/// Signal drawn with no screen at `size`, each of `clicks` pressed in turn,
/// written to `out`.
fn shot(host: HostRef, out: &Path, size: (u32, u32), clicks: &[String]) -> ExitCode {
    let started = Instant::now();
    let now = || started.elapsed().as_secs_f64() * 1e3;
    let vdom = VirtualDom::new_with_props(SignalApp, signal_pages::SignalAppProps::new(host, f64::from(size.0)));
    let mut window = headless_window::Headless::new(vdom, size, now());
    window.settle_until_quiet(now(), std::time::Duration::from_millis(300), std::time::Duration::from_secs(5));
    for click in clicks {
        let Some(at) = window.middle(click) else {
            eprintln!("signal shot: nothing matches {click}");
            return ExitCode::FAILURE;
        };
        window.move_to(at, false, now());
        window.down(at, now());
        window.up(at, now());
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
