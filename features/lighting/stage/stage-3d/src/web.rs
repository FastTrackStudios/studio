//! The stage in a browser: the same `VizPlugin` in a canvas of the page's,
//! on WebGPU, at what a browser may spend (`budget::Screen::Browser`).
//!
//! A page has no venue folder and no sockets. Its host fetches the venue's
//! documents and the fixture profiles (from Drive, or the made-up
//! library's files beside the page) and hands them in: the venue built with
//! [`Venue::from_files`], the profiles with
//! [`GdtfLibrary::from_archives`](crate::gdtf_geometry::GdtfLibrary::from_archives),
//! the room's model and the stage's own meshes fetched by URL as Bevy's
//! assets. What lights the rig is whatever the host writes into the
//! [`DmxUniverses`] it passes: the page's own lighting engine, a remote
//! Studio's frames, or a recording, a frame at a time.
//!
//! Bevy's web loop is started once and runs for the page's life (winit's
//! `spawn`, so [`run_web`] returns at once): a page has one stage, its
//! canvas moved into whichever tab shows it.

use std::sync::Mutex;

use bevy::asset::AssetPlugin;
use bevy::post_process::auto_exposure::AutoExposureCompensationCurve;
use bevy::prelude::*;
use bevy::window::WindowResolution;

use crate::DmxUniverses;
use crate::app::{CameraSpec, VizConfig, VizPlugin, spawn_camera};
use crate::budget::Spend;
use crate::gdtf_geometry::GdtfLibrary;

/// Where a web stage draws and fetches from.
#[derive(Debug, Clone)]
pub struct WebTarget {
    /// The canvas, as a CSS selector (`#stage`).
    pub canvas: String,
    /// The URL the stage's own meshes are served under (this crate's
    /// `assets/`, copied beside the page).
    pub assets: String,
    /// The URL of the venue's `model/` folder (the room's glTF), when it
    /// has one.
    pub model: Option<String>,
}

/// Starts the stage `config` says in `target`'s canvas, lit by `dmx`,
/// spending what `spend` says, with whatever `host` adds to the app (a
/// system that counts pictures). Returns at once: the browser drives it.
pub fn run_web(
    config: VizConfig,
    dmx: DmxUniverses,
    gdtf: Option<GdtfLibrary>,
    spend: Spend,
    target: &WebTarget,
    host: impl FnOnce(&mut App),
) {
    let config = VizConfig {
        quality: spend.quality,
        assets_dir: target.assets.clone(),
        venue_dir: None,
        ..config
    };
    let quality = config.quality.for_rig(&config.venue, gdtf.as_ref());
    let spec = CameraSpec::new(&config, quality);
    let mut app = App::new();
    // No faster than the budget's rate; input wakes it at once.
    app.insert_resource(bevy::winit::WinitSettings {
        focused_mode: bevy::winit::UpdateMode::reactive(spend.frame_time()),
        unfocused_mode: bevy::winit::UpdateMode::reactive_low_power(spend.frame_time() * 4),
    });
    let model = target.model.clone();
    app.add_plugins(crate::gdtf_assets::GdtfSourcePlugin)
        .add_plugins(crate::environment::EnvironmentSourcePlugin(model.map(std::path::PathBuf::from)))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: target.assets.clone(),
                    meta_check: bevy::asset::AssetMetaCheck::Never,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Stage".into(),
                        canvas: Some(target.canvas.clone()),
                        fit_canvas_to_parent: true,
                        // The page's keys and scrolling stay the page's.
                        prevent_default_event_handling: false,
                        // Fewer pixels than the canvas shows, scaled up by
                        // the browser: the budget's share of each side.
                        resolution: WindowResolution::default().with_scale_factor_override(spend.scale),
                        ..default()
                    }),
                    ..default()
                })
                // The page's logger is already the subscriber.
                .disable::<bevy::log::LogPlugin>(),
        )
        .add_plugins(VizPlugin {
            config,
            dmx,
            gdtf: Mutex::new(gdtf),
        })
        .add_systems(
            Startup,
            move |mut commands: Commands, mut curves: ResMut<Assets<AutoExposureCompensationCurve>>| {
                spawn_camera(&mut commands, &mut curves, spec);
            },
        );
    host(&mut app);
    app.run();
}
