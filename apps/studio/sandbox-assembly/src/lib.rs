//! The wiring of `sandboxed-plugin`, the program each sandboxed plug-in
//! runs in, and the scan's helper: which host opens a plug-in of each
//! format in the child. `plugin_sandbox::child` and `plugin_scan` do the
//! rest.

use std::{
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use clap_host::ClapHost;
use plugin_host::{Descriptor, Format, PluginError, PluginHost, PluginId, ScanFailure, ScanReport};
use plugin_sandbox::child::{self, Opened};
use vst3_host::Vst3Host;

/// Serve one plug-in on this process's stdin and stdout until stdin
/// closes; `offline`: the engine renders offline, and the plug-in is told
/// so (CLAP's `render`).
///
/// # Errors
///
/// A pipe broke.
pub fn serve(offline: bool) -> io::Result<()> {
    // One serve per process: a second would find it set, the same.
    let _ = OFFLINE.set(offline);
    if cfg!(target_os = "macos") {
        // A plug-in's editor lives on the process's main thread there: the
        // thread runs the windows' loop, with the CLAP host's main thread
        // in it, and the pipes are served from another.
        return plugin_window::run_on_main_thread(|windows| {
            if let Some(windows) = windows {
                let _ = MAIN_WINDOWS.set(windows);
            }
            serve_pipes()
        });
    }
    serve_pipes()
}

fn serve_pipes() -> io::Result<()> {
    child::run(&open, Box::new(BufReader::new(io::stdin())), Box::new(io::stdout()))
}

/// Whether the engine this child serves renders offline.
// layout:allow(static) set once, before any host is made, by the one serve this process runs
static OFFLINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The windows on the process's main thread, where they're there (macOS).
// layout:allow(static) set once, before any host is made, by the one serve this process runs
static MAIN_WINDOWS: std::sync::OnceLock<plugin_window::MainWindows> = std::sync::OnceLock::new();

/// Read one bundle as the scan asked, for as long as it's asked for (stdin
/// is open), leaving nothing the plug-in started running
/// (`plugin_scan::helper::read_apart`).
///
/// # Errors
///
/// The reading didn't start, or ended badly.
#[cfg(target_os = "linux")]
pub fn scan(format: &str, bundle: &Path) -> io::Result<()> {
    let ended = plugin_scan::helper::read_apart(&std::env::current_exe()?, format, bundle, io::stdin())?;
    if ended.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("reading {}: {ended}", bundle.display())))
    }
}

/// Read one bundle as the scan asked.
///
/// # Errors
///
/// Stdout is closed.
#[cfg(not(target_os = "linux"))]
pub fn scan(format: &str, bundle: &Path) -> io::Result<()> {
    read_one(format, bundle)
}

/// Read one bundle of `format` (its prefix: `clap`, `vst3`) and print what
/// it holds as the scan's one line. A plug-in that crashes here takes only
/// this process; the scan reports it.
///
/// # Errors
///
/// Stdout is closed.
pub fn read_one(format: &str, bundle: &Path) -> io::Result<()> {
    let report = match PluginId::parse(&format!("{format}:-")) {
        Ok(id) => read(id.format, bundle),
        Err(_) => ScanReport {
            failed: vec![ScanFailure {
                path: bundle.display().to_string(),
                why: format!("{format} isn't a format this program reads"),
            }],
            ..ScanReport::default()
        },
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{}", plugin_scan::helper::line(&report))?;
    out.flush()
}

/// What `bundle` holds, read by its format's host in this process.
fn read(format: Format, bundle: &Path) -> ScanReport {
    let bundles = [bundle.to_path_buf()];
    match format {
        Format::Clap => clap_alone(None).scan_only(&bundles),
        Format::Vst3 => vst3_alone().scan_only(&bundles),
        Format::Vst | Format::Au | Format::Lv2 | Format::Js | Format::BuiltIn => ScanReport {
            failed: vec![ScanFailure {
                path: bundle.display().to_string(),
                why: format!("{} plug-ins aren't read here yet", format.prefix()),
            }],
            ..ScanReport::default()
        },
    }
}

/// A CLAP host that knows only what it's told to read.
fn clap_alone(actions: Option<Arc<dyn clap_extensions::host::HostActions>>) -> ClapHost {
    ClapHost::new(clap_host::Setup {
        folders: Vec::new(),
        helper: None,
        // Its editor in a window this child owns (on macOS, with the host's
        // main thread in the main thread's loop).
        editors: editors(),
        actions,
        offline: OFFLINE.get().copied().unwrap_or(false),
    })
}

/// Where this process's plug-ins' editors open: windows of its own
/// (started the first time one opens), or a plug-in's floating window.
fn editors() -> clap_host::main_thread::Editors {
    if let Some(main) = MAIN_WINDOWS.get() {
        return clap_host::main_thread::Editors {
            floating: false,
            windows: Some(Arc::new(main.clone())),
            main_loop: Some(Arc::new(main.clone())),
        };
    }
    clap_host::main_thread::Editors {
        floating: !cfg!(target_os = "macos"),
        windows: Some(Arc::new(plugin_window::OnDemand::default())),
        main_loop: None,
    }
}

/// An AU host whose editors show their views in the main thread's
/// windows, where they're there (they open only when asked to).
#[cfg(target_os = "macos")]
fn au_setup() -> au_host::Setup {
    let shown = MAIN_WINDOWS.get().map(|main| au_host::Shown {
        windows: Arc::new(main.clone()),
        main_loop: Arc::new(main.clone()),
    });
    au_host::Setup {
        editors: shown.is_some(),
        shown,
    }
}

/// A VST3 host that knows only what it's told to read, its editors in
/// windows this child owns.
fn vst3_alone() -> Vst3Host {
    let editors = editors();
    Vst3Host::new(vst3_host::Setup {
        folders: Vec::new(),
        editors: true,
        windows: editors.windows,
        find: None,
        main_loop: editors.main_loop,
        // Told by the engine it serves: an offline render is VST3's `kOffline`.
        offline: OFFLINE.get().copied().unwrap_or(false),
    })
}

/// The host for `plugin`'s format, with only its bundle read (here, in the
/// child: a plug-in that crashes as it's read takes only the child).
/// Its CLAP host offers it the engine's actions, reached over the pipes.
fn open(plugin: &Descriptor, actions: Arc<dyn clap_extensions::host::HostActions>) -> Result<Opened, PluginError> {
    let unhosted = |why: &str| PluginError::LoadFailed {
        id: plugin.id.to_string(),
        why: why.into(),
    };
    let bundles = || -> Result<[PathBuf; 1], PluginError> {
        Ok([plugin.path.as_ref().map(PathBuf::from).ok_or_else(|| unhosted("it has no file"))?])
    };
    match plugin.id.format {
        Format::Clap => {
            let host = clap_alone(Some(actions));
            host.scan_only(&bundles()?);
            Ok(Opened {
                host: Arc::new(host.clone()),
                sound: Arc::new(host.clone()),
                feed: Some(Arc::new(host)),
            })
        }
        Format::Vst3 => {
            let host = vst3_alone();
            host.scan_only(&bundles()?);
            host.describe(plugin.id.clone())?;
            Ok(Opened {
                host: Arc::new(host.clone()),
                sound: Arc::new(host),
                feed: None,
            })
        }
        // An Audio Unit is the system's: found by its codes, no file read.
        #[cfg(target_os = "macos")]
        Format::Au => {
            let host = au_host::AuHost::new(au_setup());
            host.describe(plugin.id.clone())?;
            Ok(Opened {
                host: Arc::new(host.clone()),
                sound: Arc::new(host),
                feed: None,
            })
        }
        #[cfg(not(target_os = "macos"))]
        Format::Au => Err(unhosted("Audio Units are macOS's")),
        Format::Vst | Format::Lv2 | Format::Js | Format::BuiltIn => Err(unhosted("the sandbox doesn't host this format")),
    }
}
