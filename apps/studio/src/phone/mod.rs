//! What only a phone has (the `phone` feature): desktop Studio in a
//! phone-sized window is the phone app (`docs/one-app.md`); this is what
//! it needs around it. Every page and press is the desktop's own.
//!
//! - [`prepare`], first thing in `main`: Blitz's pacing and the safe area,
//!   crashes caught, the library's folders in the app's Documents, the
//!   show the app was built with given to them ([`bundled`]), iOS's scene
//!   delegate registered ([`ios_scene`]).
//! - [`audio_session`]: AVAudioSession, set before the engine opens the
//!   sound card.
//! - [`stage`]: the 3D stage drawn in this process (no second process on
//!   iOS), what `stage_pane::StageLive` shows here.
//! - [`crash`], [`frames`], [`layout_log`]: what the owner can share from a
//!   phone (Documents) or the collector gets.
//! - [`opening`]: where the app opens (`--setlist <name> --tab …`).
//!
//! On a desktop, `just studio-phone` runs it in a 402×874 window, its
//! library in `<data>/studio-ios`: how it's developed.

#[cfg(all(target_os = "ios", not(feature = "phone")))]
compile_error!("Studio on iOS is built with the `phone` feature (scripts/bundle/ios.sh)");

pub mod frames;
#[cfg(target_os = "ios")]
pub mod ios_scene;
#[cfg(target_os = "ios")]
pub mod ios_sign_in;
pub mod layout_log;
pub mod link;
pub mod opening;

use std::path::PathBuf;
use std::sync::OnceLock;

use launcher_model::navigation::Where;

/// A phone's screen, logical pixels: the iPhone 17 Pro's (the window's
/// size on a desktop run).
pub const SCREEN: (f64, f64) = (402.0, 874.0);

/// What the launch's arguments asked for ([`prepare`]), and where that is
/// once the library is there ([`started`]).
static OPENING: OnceLock<opening::Opening> = OnceLock::new();
static STARTING: OnceLock<Where> = OnceLock::new();

/// Where the songs and setlists are: `STUDIO_IOS_LIBRARY`, else the app's
/// Documents (what the Files app shows of it), else on a desktop
/// `<data>/studio-ios`.
pub fn library_root() -> PathBuf {
    if let Some(root) = std::env::var_os("STUDIO_IOS_LIBRARY") {
        return PathBuf::from(root);
    }
    if cfg!(target_os = "ios") {
        // An iOS app's HOME is its own container.
        return std::env::var_os("HOME").map_or_else(|| PathBuf::from("Documents"), |home| PathBuf::from(home).join("Documents"));
    }
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("studio-ios")
}

/// Today, in days since 1970 (UTC, as Home says it).
pub fn today_days() -> i64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
    ms.div_euclid(86_400_000)
}

/// Set an environment variable unless the launch set it.
///
/// # Safety
/// Only before any thread is started (first thing in `main`).
unsafe fn default_env(name: &str, value: &str) {
    if std::env::var_os(name).is_none() {
        // SAFETY: the caller's: no other thread yet.
        unsafe { std::env::set_var(name, value) };
    }
}

/// Everything a phone does before Studio starts, first thing in `main`
/// (before any thread). Gives back the launch's arguments Studio's own
/// parser takes: `--null` (no sound out of the Mac a simulator runs on), as
/// a phone's (`--setlist <name>`, `--tab`, `--song`, `--realtime`,
/// `--place`) are taken here ([`starting_at`]).
pub fn prepare(args: Vec<String>) -> Vec<String> {
    let (silent, args): (Vec<String>, Vec<String>) = args.into_iter().partition(|arg| arg == "--null");
    // SAFETY: first thing in `main`, before any thread is started.
    unsafe {
        // Frames at the screen's rate (CADisplayLink paces Blitz to it;
        // 120 should it read as unknown, ProMotion).
        default_env("FTS_MAX_FPS", "120");
        if cfg!(target_os = "ios") {
            // No composited layers: Blitz's are clipped one safe-area inset
            // short under a notch (the stage's picture draws into the page).
            default_env("FTS_NO_COMPOSITE", "1");
            // The page to the screen's bottom edge, the foot low in the home
            // indicator's band (`foot_vars`).
            default_env("BLITZ_SAFE_AREA_BOTTOM", "0");
        }
        // A phone-sized window, wherever it runs.
        default_env("STUDIO_WINDOW_SIZE", &format!("{}x{}", SCREEN.0, SCREEN.1));
        let root = library_root();
        let folders = library_bundle::Folders::in_root(&root);
        default_env(studio_config::ENV_SONGS, &folders.songs.to_string_lossy());
        default_env(studio_config::ENV_SETLISTS, &folders.setlists.to_string_lossy());
        // The set heard by its references (the bundled proxies): a phone
        // plays no plug-ins.
        default_env(studio_config::ENV_REFERENCE, "true");
    }
    // A panic written to Documents before anything can raise one.
    crash_report::catch_panics(library_root());
    crash_report::collector_from_bundle();
    let opening = opening::parse(args).unwrap_or_else(|why| {
        eprintln!("studio: launch arguments: {why}");
        opening::Opening::default()
    });
    let _ = OPENING.set(opening);
    silent
}

/// After telemetry is up: earlier crashes sent, the library given its
/// show, the window's watchers started, and where the launch asked to
/// open worked out.
pub fn started(exporting: bool, flush: impl FnOnce()) {
    let root = library_root();
    if crash_report::report(&root, exporting) > 0 {
        flush();
    }
    let folders = library_bundle::Folders::in_root(&root);
    let resources = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    // The show the app was built with (`just bundle-ios`'s LIBRARY), first:
    // given on first launch, and made current when a newer build brings more.
    if let Some(bundled) = resources.as_deref().map(|folder| folder.join("library")) {
        let stamp = crash_report::stamp(std::time::SystemTime::now());
        match library_bundle::refresh_bundled(&folders, &bundled, &stamp) {
            Ok(done) => {
                if done.wrote() {
                    tracing::info!(
                        folder = %folders.songs.display(),
                        copied = done.copied,
                        updated = done.updated,
                        kept_user = done.kept_user,
                        removed = done.removed,
                        "phone: the factory library made the bundle's"
                    );
                }
                for why in &done.failed {
                    tracing::warn!(error = %why, "phone: a factory file wasn't made the bundle's; the next launch tries again");
                }
            }
            Err(why) => tracing::warn!(error = %why, "phone: the bundled show wasn't given"),
        }
    }
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    match library_bundle::give_made_up(&folders, today_days(), &store) {
        Ok(true) => tracing::info!(folder = %folders.setlists.display(), "phone: an empty folder given the made-up library"),
        Ok(false) => {}
        Err(why) => tracing::warn!(error = %why, "phone: the made-up library wasn't written"),
    }
    // Where the launch asked to open: its setlist found by name now the
    // library is there.
    if let Some(opening) = OPENING.get().filter(|opening| **opening != opening::Opening::default()) {
        let setlist = opening
            .setlist
            .as_deref()
            .and_then(|name| library_bundle::setlist_named(&store, name));
        let _ = STARTING.set(opening.at(setlist));
    }
    frames::watch();
    layout_log::begin();
    // iOS 27 stops an app that doesn't adopt scenes: the delegate Info.plist
    // names is registered before UIKit looks it up.
    #[cfg(target_os = "ios")]
    ios_scene::register();
}

/// Where Home opens, as the launch asked (`--setlist <name>`, `--tab`,
/// `--song`, `--realtime`, `--place`); none: Home.
pub fn starting_at() -> Option<Where> {
    STARTING.get().cloned()
}

/// Whether the launch asked to listen from the song shown as soon as it
/// opens (`--listen`, as its Play press).
pub fn listening() -> bool {
    OPENING.get().is_some_and(|opening| opening.listen)
}

/// The window's width, logical pixels, and its scale: what the stage's
/// feed is sized by before its box is laid out.
pub fn window_width() -> (f64, f64) {
    WINDOW.with(std::cell::Cell::get)
}

thread_local! {
    // layout:allow(static) the window's width and scale, kept by the window (`use_window_facts`) for the stage's first size
    static WINDOW: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((SCREEN.0, 1.0)) };
}

/// How far over the screen's bottom edge the foot's pill sits on a phone
/// with a home indicator, logical pixels: low in the indicator's band, as
/// iOS's own bars do. Its dots go under it, in this.
pub const FOOT_LOW: f64 = 8.0;

/// The foot's place, as the launcher's CSS variables: with a home
/// indicator's band (`bottom_inset`, the page laid out over it),
/// [`FOOT_LOW`] over the edge, the dots under the pill; without one (a
/// desktop run), the launcher's own (14 over the edge, the dots 12 under
/// the pill).
pub fn foot_vars(bottom_inset: f64) -> String {
    if bottom_inset <= 0.0 {
        "--ln-dots-room: 12px;".to_owned()
    } else {
        format!("--ln-foot-low: {FOOT_LOW}px; --ln-dots-room: {FOOT_LOW}px; --ln-home: {bottom_inset}px;")
    }
}

/// The window as a phone shows it: its width and scale kept for the stage,
/// iOS's window handed to the app's scene (`ios_scene`), and the CSS
/// variables placing the foot over the home indicator's band. Called by the
/// main window (`native.rs`).
pub fn use_window_facts() -> String {
    use dioxus::prelude::*;
    let window = dioxus_native::use_window();
    #[cfg(target_os = "ios")]
    {
        let handle = dioxus_native::use_raw_window_handle();
        use_hook(move || {
            if let dioxus_native::winit::raw_window_handle::RawWindowHandle::UiKit(view) = handle {
                ios_scene::window_created(view.ui_view);
            }
        });
    }
    let facts = move |window: &dyn dioxus_native::winit::window::Window| {
        let scale = window.scale_factor().max(1.0);
        let width = f64::from(window.surface_size().width) / scale;
        WINDOW.with(|kept| kept.set((width, scale)));
        f64::from(window.safe_area().bottom) / scale
    };
    let mut bottom = use_signal({
        let window = window.clone();
        move || facts(&*window)
    });
    dioxus_native::use_window_event(move |event, _| {
        use dioxus_native::winit::event::WindowEvent;
        if matches!(event, WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. }) {
            let now = facts(&*window);
            if *bottom.peek() != now {
                layout_log::say(&format!("resized: {}", layout_log::window_facts(&*window)));
                bottom.set(now);
            }
        }
    });
    #[cfg(target_os = "ios")]
    {
        let height = ios_scene::use_keyboard();
        if height > 0. {
            return format!("bottom:{height}px; --ln-home:0px; --st-bars:none;");
        }
    }
    foot_vars(bottom())
}

/// Blitz draws to the physical bottom, including the home indicator.
/// An undocked or floating keyboard reserves no strip across the window.
#[cfg(any(test, target_os = "ios"))]
fn covered((width, height): (f64, f64), (x, y, w, h): (f64, f64, f64, f64)) -> f64 {
    if x > 1. || x + w < width - 1. || y + h < height - 1. {
        return 0.;
    }
    (height - y).clamp(0., height)
}

#[cfg(test)]
mod tests {
    #[test]
    fn keyboard_only_reserves_the_docked_overlap() {
        let phone = (402., 874.);
        assert_eq!(super::covered(phone, (0., 540., 402., 334.)), 334.);
        assert_eq!(super::covered(phone, (0., 874., 402., 334.)), 0.);
        assert_eq!(super::covered(phone, (0., 300., 402., 300.)), 0.);
        assert_eq!(super::covered(phone, (100., 540., 302., 334.)), 0.);
        assert_eq!(super::covered((874., 402.), (0., 186., 874., 216.)), 216.);
    }

    #[test]
    fn the_foot_sits_low_only_over_a_home_indicator() {
        assert_eq!(super::foot_vars(0.0), "--ln-dots-room: 12px;");
        assert!(super::foot_vars(34.0).contains("--ln-foot-low: 8px"));
        assert!(super::foot_vars(34.0).contains("--ln-home: 34px"));
    }
}
