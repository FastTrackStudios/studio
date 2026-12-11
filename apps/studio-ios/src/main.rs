//! Studio on a phone: the Launcher's phone layout (Home's places, a
//! setlist's Setlist, Chart, Lyrics and Lights tabs in the pill at the
//! foot), drawn by Blitz in one window, reading the songs and setlists in
//! the app's own folder (`library`), with the 3D stage drawn in this
//! process on the Lights tab (`lights`) and Ignition run in it too (`here`,
//! `busk`): no other machine and no password needed.
//!
//! `just bundle-ios sim|device` (scripts/bundle/ios.sh) builds it for the simulator or a phone; on a
//! desktop it runs in a window too (`cargo run -p studio-ios`), which is
//! how it's developed.

mod app;
mod audio_session;
mod bench;
mod busk;
mod crash;
mod engine;
mod frames;
mod here;
mod layout_log;
#[cfg(target_os = "ios")]
mod ios_scene;
mod library;
mod lights;
mod link;
mod opening;
#[cfg(test)]
mod open_timing;
mod phone_pages;
mod rig;
mod session_views;
mod song_loader;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    pace_to_display();
    no_layers_on_a_phone();
    app::to_the_bottom_edge();
    // A panic written to Documents before anything can raise one.
    crash::catch_panics(library_root());
    crash::collector_from_bundle();
    // First, so everything after it is traced.
    let telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    // What crashed on earlier launches, sent now, before this one can.
    if crash::report(&library_root(), telemetry.exporting()) > 0 {
        telemetry.flush();
    }
    let opening = match opening::parse(std::env::args().skip(1)) {
        Ok(opening) => opening,
        Err(why) => {
            tracing::error!(error = %why, "studio-ios: launch arguments");
            opening::Opening::default()
        }
    };
    let folders = library::Folders::in_root(&library_root());
    let resources = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    // The show the app was built with (`just bundle-ios`'s LIBRARY), first:
    // given on first launch, and made current when a newer build brings more.
    if let Some(bundled) = resources.as_deref().map(|folder| folder.join("library")) {
        let stamp = crash::stamp(std::time::SystemTime::now());
        match library::refresh_bundled(&folders, &bundled, &stamp) {
            Ok(done) => {
                if done.wrote() {
                    tracing::info!(
                        folder = %folders.songs.display(),
                        copied = done.copied,
                        updated = done.updated,
                        kept_user = done.kept_user,
                        removed = done.removed,
                        "studio-ios: the factory library made the bundle's"
                    );
                }
                for why in &done.failed {
                    tracing::warn!(error = %why, "studio-ios: a factory file wasn't made the bundle's; the next launch tries again");
                }
            }
            Err(why) => tracing::warn!(error = %why, "studio-ios: the bundled show wasn't given"),
        }
    }
    match library::give_made_up(&folders, app::today_days()) {
        Ok(true) => tracing::info!(folder = %folders.setlists.display(), "studio-ios: an empty folder given the made-up library"),
        Ok(false) => {}
        Err(why) => tracing::warn!(error = %why, "studio-ios: the made-up library wasn't written"),
    }
    let stage = lights::StageFiles::find(resources.as_deref());
    frames::watch();
    layout_log::begin();
    // iOS 27 stops an app that doesn't adopt scenes: the delegate Info.plist
    // names is registered before UIKit looks it up.
    #[cfg(target_os = "ios")]
    ios_scene::register();
    app::launch(app::Given { folders, stage, opening });
    ExitCode::SUCCESS
}

/// Where the songs and setlists are: `STUDIO_IOS_LIBRARY`, else the app's
/// Documents (what the Files app shows of it), else on a desktop
/// `<data>/studio-ios`.
fn library_root() -> PathBuf {
    if let Some(root) = std::env::var_os("STUDIO_IOS_LIBRARY") {
        return PathBuf::from(root);
    }
    if cfg!(target_os = "ios") {
        // An iOS app's HOME is its own container.
        return std::env::var_os("HOME").map_or_else(|| PathBuf::from("Documents"), |home| PathBuf::from(home).join("Documents"));
    }
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("studio-ios")
}

/// Frames for a page update (a fader dragged, a tab opened) at the screen's
/// rate. Blitz paces them to `FTS_MAX_FPS`; unset, it now uses the screen's
/// own rate on iOS (it used to be 30, so a drag moved at 30 on a 120 Hz
/// phone). Kept anyway: it pins 120 (ProMotion; a 60 Hz screen draws each at
/// its next refresh) should the screen's rate read as unknown (Blitz then
/// takes 60), and a launch that sets it keeps its own.
fn pace_to_display() {
    if std::env::var_os("FTS_MAX_FPS").is_none() {
        // SAFETY: first thing in `main`, before any thread is started.
        unsafe { std::env::set_var("FTS_MAX_FPS", "120") };
    }
}

/// No composited layers on a phone: Blitz draws the stage's picture into
/// the page instead. Its layers are placed and clipped in the page's
/// coordinates less the safe area's offset (`blitz-paint`'s
/// `Compositing::place` and `lift` get the screen's clip, the layer its
/// window rect), so under a notch the stage's layer was cut one top inset
/// short (the black bar under the picture) and content lifted over it was
/// clipped short of the foot (the black bar over the tab pill). Only the
/// page with the stage has a layer, so only it showed it; the Simulator
/// doesn't composite, so it never did. Until Blitz offsets those clips, a
/// launch that sets `FTS_NO_COMPOSITE` keeps its own.
fn no_layers_on_a_phone() {
    if cfg!(target_os = "ios") && std::env::var_os("FTS_NO_COMPOSITE").is_none() {
        // SAFETY: first thing in `main`, before any thread is started.
        unsafe { std::env::set_var("FTS_NO_COMPOSITE", "1") };
    }
}
