//! `keyflow` and `keyflow-ios`: the charts (`docs/apps.md`, "Keyflow").
//! Opens on Home (join a playing Session, then the setlists); joined, the
//! chart follows Session's song and place.
//!
//! ```sh
//! keyflow                                   # the library Studio keeps
//!   [--songs DIR --setlists DIR] [--join 'HOST[:PORT] PASS'] [--size WxH]
//! keyflow shot OUT.png [flags] [--scale 2] [--click SELECTOR|@X,Y]...
//!                                           # drawn with no screen, pressed, saved as a PNG
//! ```
//!
//! The library is Studio's (`studio-config`: `STUDIO_SONGS`,
//! `STUDIO_SETLISTS`, the config file). On a phone (the `phone` feature)
//! it is the app's Documents, given the made-up set on a first launch.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dioxus::prelude::*;
use keyflow_desktop_assembly::{Desktop, Folders};
use keyflow_pages::model::JoinCode;
use keyflow_pages::screen::Screen;
use keyflow_pages::{HostRef, KeyflowApp, KeyflowAppProps, KeyflowHost as _};

/// The window's first size, logical px.
const SIZE: (u32, u32) = (1280, 820);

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
                eprintln!("keyflow shot OUT.png [flags] [--scale 2] [--click SELECTOR]...");
                return ExitCode::from(2);
            }
        },
        _ => (None, args),
    };
    let options = match Options::parse(&args) {
        Ok(options) => options,
        Err(why) => {
            eprintln!("keyflow: {why}");
            return ExitCode::from(2);
        }
    };
    let folders = match folders(&options) {
        Ok(folders) => folders,
        Err(why) => {
            eprintln!("keyflow: {why}");
            return ExitCode::FAILURE;
        }
    };
    let desktop = Desktop::new(folders);
    if let Some(code) = &options.join {
        desktop.join(code);
    }
    let host = HostRef(Rc::new(desktop));
    match shot_to {
        Some(out) => shot(host, &out, &options),
        None => {
            window(host, options.size);
            ExitCode::SUCCESS
        }
    }
}

/// What `keyflow` was asked for.
#[derive(Debug, Clone, PartialEq)]
struct Options {
    songs: Option<PathBuf>,
    setlists: Option<PathBuf>,
    join: Option<JoinCode>,
    size: (u32, u32),
    scale: f32,
    clicks: Vec<String>,
    /// A shot taken after this long (a joined Session heard first).
    wait: Duration,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options {
            songs: None,
            setlists: None,
            join: None,
            size: SIZE,
            scale: 1.0,
            clicks: Vec::new(),
            wait: Duration::ZERO,
        };
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            let mut value = || args.next().cloned().ok_or(format!("{flag} takes a value"));
            match flag.as_str() {
                "--songs" => options.songs = Some(PathBuf::from(value()?)),
                "--setlists" => options.setlists = Some(PathBuf::from(value()?)),
                "--join" => options.join = Some(JoinCode::parse(&value()?).map_err(|why| why.to_string())?),
                "--size" => options.size = size(&value()?)?,
                "--scale" => options.scale = value()?.parse().map_err(|_| "--scale takes a number")?,
                "--click" => options.clicks.push(value()?),
                "--wait-ms" => options.wait = Duration::from_millis(value()?.parse().map_err(|_| "--wait-ms takes a number")?),
                other => {
                    return Err(format!(
                        "{other}? keyflow [--songs DIR --setlists DIR] [--join 'HOST PASS'] [--size WxH]"
                    ));
                }
            }
        }
        Ok(options)
    }
}

/// `1280x820`.
fn size(text: &str) -> Result<(u32, u32), String> {
    let (w, h) = text.split_once('x').ok_or("--size is WxH")?;
    Ok((w.parse().map_err(|_| "--size is WxH")?, h.parse().map_err(|_| "--size is WxH")?))
}

/// Where the library and Keyflow's own files are.
fn folders(options: &Options) -> Result<Folders, String> {
    let platform = studio_config::Platform {
        config_dir: dirs::config_dir(),
        data_dir: dirs::data_dir(),
        home_dir: dirs::home_dir(),
    };
    let env = |name: &str| std::env::var(name).ok();
    let read = |file: &Path| match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    };
    let config = studio_config::load(&env, &platform, &read).map_err(|why| why.to_string())?;
    #[cfg(feature = "phone")]
    let config = phone_library(config);
    let data = platform.data_dir.unwrap_or_else(std::env::temp_dir);
    Ok(Folders {
        songs: options.songs.clone().unwrap_or(config.songs),
        setlists: options.setlists.clone().unwrap_or(config.setlists),
        show_pass: Some(data.join("studio").join("show-link.pass")),
        home: data.join("keyflow"),
    })
}

/// A phone's library: the app's Documents, the made-up set written there
/// when it has none.
#[cfg(feature = "phone")]
fn phone_library(config: studio_config::Config) -> studio_config::Config {
    let root = if cfg!(target_os = "ios") {
        std::env::var_os("HOME").map_or_else(|| PathBuf::from("Documents"), |home| PathBuf::from(home).join("Documents"))
    } else {
        dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("keyflow-ios")
    };
    let folders = library_bundle::Folders::in_root(&root);
    let store = setlist_files::FolderStore::new(setlist_files::Folders {
        songs: folders.songs.clone(),
        setlists: folders.setlists.clone(),
    });
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs() / 86_400).unwrap_or_default());
    if let Err(why) = library_bundle::give_made_up(&folders, today, &store) {
        tracing::warn!(error = %why, "keyflow: the made-up set wasn't written");
    }
    studio_config::Config {
        songs: folders.songs,
        setlists: folders.setlists,
        ..config
    }
}

/// Keyflow in a window (Blitz), its width followed.
fn window(host: HostRef, size: (u32, u32)) {
    #[cfg(target_os = "ios")]
    crate::ios_scene::register();
    let attributes = dioxus_native::WindowAttributes::default()
        .with_title("Keyflow")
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

/// The window: Keyflow at the window's width (its surface over its scale).
#[component]
fn Window(host: HostRef, width: f64) -> Element {
    let window = dioxus_native::use_window();
    let mut surface = use_signal(|| {
        let size = window.surface_size().width;
        if size > 0 { f64::from(size) } else { width }
    });
    let mut scale = use_signal(|| window.scale_factor().max(1.0));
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
    rsx! { KeyflowApp { host, width: surface() / scale() } }
}

/// Keyflow drawn with no screen at its size, each click pressed in turn,
/// written to `out`.
fn shot(host: HostRef, out: &Path, options: &Options) -> ExitCode {
    let started = Instant::now();
    let now = || started.elapsed().as_secs_f64() * 1e3;
    let quiet = Duration::from_millis(300);
    let most = Duration::from_secs(5);
    let vdom = VirtualDom::new_with_props(KeyflowApp, KeyflowAppProps::new(host, f64::from(options.size.0), Screen::default()));
    let mut window = headless_window::Headless::scaled(vdom, options.size, options.scale, now());
    window.settle_until_quiet(now(), quiet, most);
    for click in &options.clicks {
        let _ = window.pixels();
        window.settle_until_quiet(now(), quiet, most);
        let point = click
            .strip_prefix('@')
            .and_then(|xy| xy.split_once(','))
            .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)));
        let Some(at) = point.or_else(|| window.middle(click)) else {
            eprintln!("keyflow shot: nothing matches {click}");
            return ExitCode::FAILURE;
        };
        window.move_to(at, false, now());
        window.down(at, now());
        window.up(at, now());
        window.settle_until_quiet(now(), quiet, most);
    }
    let until = now() + options.wait.as_secs_f64() * 1e3;
    while now() < until {
        window.settle_until_quiet(now(), Duration::from_millis(50), Duration::from_millis(200));
    }
    match headless_window::write_png(out, &window.pixels()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("keyflow shot: {}: {why}", out.display());
            ExitCode::FAILURE
        }
    }
}
