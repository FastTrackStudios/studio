//! The 3D stage viewer. Argument parsing, then `stage_viz::run`.
//!
//! ```text
//! stage-viz --venue <dir>                                   # a window, live sACN/Art-Net
//! stage-viz --venue <dir> --frames <file> [--at <s>]        # a window, playing a frames file
//! stage-viz --venue <dir> --frames <file> --at <s> --snapshot out.png [--view house]
//! ```
//!
//! With nothing on the network every fixture just renders dark: the
//! viewer responds to sACN/Art-Net when it is there and never requires it.
//! A still never listens: it shows a frames file's frame, or the rig dark.

use bevy::math::Vec3;
use stage_viz::gdtf_geometry::GdtfLibrary;
use stage_viz::{FramesFile, Grade, Input, RenderQuality, Venue, ViewPreset, VizConfig, run};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Everything parsed off `argv`.
struct Args {
    venue_dir: PathBuf,
    view: String,
    width: u32,
    height: u32,
    // A multiplier on the hazers' output, roughly 0..2, where 1.0 is a
    // normally hazed room with the hazers up.
    haze: f32,
    // Stops on the stage camera's EV100 (`app::STAGE_EV100`).
    exposure: f32,
    auto_exposure: bool,
    grade: Grade,
    // A little fill so the stage reads with nothing lit.
    ambient: f32,
    max_universe: u16,
    snapshot: Option<PathBuf>,
    settle_frames: u32,
    show_props: bool,
    gdtf_dir: Option<PathBuf>,
    exclude: Vec<String>,
    body_glow: bool,
    assets_dir: String,
    screen_content: Option<String>,
    canvas_content: std::collections::HashMap<String, String>,
    eye: Option<Vec3>,
    look: Option<Vec3>,
    camera_preset: Option<String>,
    env_lights: Vec<(String, bool)>,
    frames: Option<PathBuf>,
    hz: u32,
    at: f64,
    universes: Option<Vec<u16>>,
    // Every flag given, so the venue's own look fills only the rest.
    given: Vec<String>,
}

impl Args {
    fn defaults() -> Self {
        Self {
            venue_dir: lighting_data::root().join("data/venues/room138-cbu"),
            view: "house".to_string(),
            width: 1600,
            height: 1000,
            haze: 0.6,
            exposure: 0.0,
            auto_exposure: true,
            grade: Grade::Neutral,
            ambient: 0.15,
            max_universe: 4,
            snapshot: None,
            settle_frames: 20,
            show_props: true,
            gdtf_dir: None,
            exclude: Vec::new(),
            body_glow: false,
            assets_dir: stage_viz::app::default_assets_dir(),
            screen_content: None,
            canvas_content: std::collections::HashMap::default(),
            eye: None,
            look: None,
            camera_preset: None,
            env_lights: Vec::new(),
            frames: None,
            hz: 40,
            at: 0.0,
            universes: None,
            given: Vec::new(),
        }
    }

    fn parse(argv: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let mut cfg = Self::defaults();
        let mut args = argv.into_iter();
        while let Some(arg) = args.next() {
            let mut next = |what: &str| -> anyhow::Result<String> {
                args.next().ok_or_else(|| anyhow::anyhow!("{arg} needs {what}"))
            };
            match arg.as_str() {
                "--venue" => cfg.venue_dir = PathBuf::from(next("a venue folder")?),
                "--view" => cfg.view = next("house|stage|top")?,
                "--width" => cfg.width = next("a number")?.parse()?,
                "--height" => cfg.height = next("a number")?.parse()?,
                "--haze" => cfg.haze = next("a number, 0..2, 1.0 = normally hazed")?.parse()?,
                "--exposure" => cfg.exposure = next("stops, e.g. +1 or -0.5")?.parse()?,
                "--auto-exposure" => cfg.auto_exposure = parse_switch(&next("on|off")?)?,
                "--grade" => {
                    let name = next("neutral|warm|cool|punchy")?;
                    cfg.grade = Grade::parse(&name)
                        .ok_or_else(|| anyhow::anyhow!("--grade {name}: neutral, warm, cool or punchy"))?;
                }
                "--ambient" => cfg.ambient = next("a number 0..1")?.parse()?,
                "--max-universe" => cfg.max_universe = next("a number")?.parse()?,
                "--show-props" => cfg.show_props = true,
                "--hide-props" => cfg.show_props = false,
                "--settle-frames" => cfg.settle_frames = next("a number")?.parse()?,
                "--eye" => cfg.eye = Some(parse_point(&next("x,y,z in metres")?)?),
                "--look" => cfg.look = Some(parse_point(&next("x,y,z in metres")?)?),
                "--camera" => cfg.camera_preset = Some(next("a preset name from cameras.json")?),
                "--assets" => cfg.assets_dir = next("a directory")?,
                "--gdtf-dir" => cfg.gdtf_dir = Some(PathBuf::from(next("a folder of .gdtf files")?)),
                "--exclude" => cfg.exclude.push(next("a name substring")?),
                "--body-glow" => cfg.body_glow = true,
                "--screen-content" => cfg.screen_content = Some(next("a still under --assets")?),
                "--screens-off" => cfg.screen_content = None,
                "--canvas" => {
                    let spec = next("name=asset/path")?;
                    let Some((name, path)) = spec.split_once('=') else {
                        anyhow::bail!("--canvas wants name=path, got {spec}");
                    };
                    cfg.canvas_content.insert(name.to_string(), path.to_string());
                }
                "--house" => {
                    let on = parse_switch(&next("on|off")?)?;
                    cfg.env_lights.push(("house".to_string(), on));
                }
                "--env-light" => {
                    let spec = next("group=on|off")?;
                    let Some((group, state)) = spec.split_once('=') else {
                        anyhow::bail!("--env-light wants group=on|off, got {spec}");
                    };
                    cfg.env_lights.push((group.to_string(), parse_switch(state)?));
                }
                "--snapshot" => cfg.snapshot = Some(PathBuf::from(next("a path")?)),
                "--frames" => cfg.frames = Some(PathBuf::from(next("a frames file (zlib raw frames)")?)),
                "--hz" => cfg.hz = next("frames a second")?.parse()?,
                "--at" => cfg.at = next("seconds")?.parse()?,
                "--universes" => {
                    let list = next("universes, e.g. 1,2")?;
                    cfg.universes = Some(
                        list.split(',')
                            .map(|u| u.trim().parse::<u16>())
                            .collect::<Result<_, _>>()?,
                    );
                }
                other => anyhow::bail!("unknown argument {other}"),
            }
            cfg.given.push(arg);
        }
        Ok(cfg)
    }

    fn given(&self, flag: &str) -> bool {
        self.given.iter().any(|a| a == flag)
    }
}

/// The room's own air, camera and rig output (`look` in its manifest), for
/// whatever the command line did not say.
fn apply_venue_look(args: &mut Args) {
    let look = std::fs::read_to_string(args.venue_dir.join("venue.ig-venue"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|doc| doc.get("look").cloned());
    let number = |key: &str| {
        look.as_ref()
            .and_then(|l| l.get(key))
            .and_then(serde_json::Value::as_f64)
            .and_then(|v| v.to_string().parse::<f32>().ok())
    };
    if let Some(haze) = number("haze").filter(|_| !args.given("--haze")) {
        args.haze = haze;
    }
    if let Some(stops) = number("exposure").filter(|_| !args.given("--exposure")) {
        args.exposure = stops;
    }
    if let Some(ambient) = number("ambient").filter(|_| !args.given("--ambient")) {
        args.ambient = ambient;
    }
    if let Some(output) = number("output") {
        stage_viz::fixture_profile::set_output_scale(output);
    }
}

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    match start(std::env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            tracing::error!(error = %why, "stage-viz");
            eprintln!("stage-viz: {why}");
            ExitCode::FAILURE
        }
    }
}

fn start(argv: impl IntoIterator<Item = String>) -> anyhow::Result<()> {
    let mut args = Args::parse(argv)?;
    apply_venue_look(&mut args);
    let view = ViewPreset::parse(&args.view)
        .ok_or_else(|| anyhow::anyhow!("unknown --view {}; use house, stage, or top", args.view))?;
    if let Some(dir) = &args.gdtf_dir {
        stage_viz::paths::set_gdtf_dir(dir.clone());
    }
    let mut venue = Venue::load(&args.venue_dir)?;
    switch_environment_lights(&mut venue, &args.env_lights)?;
    let cameras = resolve_cameras(&args.venue_dir, &venue, args.camera_preset.as_deref())?;
    tracing::info!(
        venue = %args.venue_dir.display(),
        fixtures = venue.fixtures.len(),
        room_objects = venue.room.len(),
        "stage-viz: venue loaded"
    );
    let input = input(&args, &venue)?;
    let gdtf = load_gdtf(args.gdtf_dir.as_deref())?;
    // A still keeps the quality every old snapshot was made at; a window
    // gets the live dials. `IGNITION_QUALITY` overrides both.
    let quality = if args.snapshot.is_some() && std::env::var("IGNITION_QUALITY").is_err() {
        RenderQuality::STILL
    } else {
        RenderQuality::live()
    };
    let config = VizConfig {
        quality,
        venue,
        view,
        width: args.width,
        height: args.height,
        haze: args.haze,
        ambient: args.ambient,
        snapshot: args.snapshot.clone(),
        settle_frames: args.settle_frames,
        show_props: args.show_props,
        camera: args.eye.zip(args.look),
        cameras,
        camera_preset: args.camera_preset.clone(),
        exclude: args.exclude.clone(),
        exposure: args.exposure,
        auto_exposure: args.auto_exposure,
        grade: args.grade,
        screen_content: args.screen_content.clone(),
        canvas_content: args.canvas_content.clone(),
        canvas_focus: std::collections::HashMap::default(),
        assets_dir: args.assets_dir.clone(),
        body_glow: args.body_glow,
    };
    run(config, &input, gdtf);
    Ok(())
}

/// The frames file (`--frames`, at `--at`), else live input in a window,
/// else nothing (a still never opens a socket).
fn input(args: &Args, venue: &Venue) -> anyhow::Result<Input> {
    if let Some(path) = &args.frames {
        let universes = args.universes.clone().unwrap_or_else(|| venue.declared_universes());
        let file = FramesFile::read(path, args.hz, &universes)?;
        anyhow::ensure!(
            file.index_at(args.at) < file.len(),
            "--at {} is past the end of {} ({} frames, {:.3} s)",
            args.at,
            path.display(),
            file.len(),
            file.seconds()
        );
        tracing::info!(
            frames = file.len(),
            hz = file.hz,
            universes = ?file.universes,
            at = args.at,
            frame = file.index_at(args.at),
            "stage-viz: frames file"
        );
        return Ok(Input::Frames { file: std::sync::Arc::new(file), start: args.at });
    }
    if args.snapshot.is_some() {
        return Ok(Input::None);
    }
    Ok(Input::Live { max_universe: args.max_universe })
}

/// Loads the venue's named camera presets and checks `--camera` (if
/// given) actually names one.
fn resolve_cameras(
    venue_dir: &Path,
    venue: &Venue,
    camera_preset: Option<&str>,
) -> anyhow::Result<stage_viz::Cameras> {
    let (min, max) = venue.bounds();
    let cameras = stage_viz::Cameras::load_or_builtin(venue_dir, min, max);
    if let Some(name) = camera_preset
        && cameras.preset(name).is_none()
    {
        anyhow::bail!(
            "--camera {name}: no such preset; {} has {}",
            venue_dir.join(stage_viz::camera::FILE).display(),
            cameras
                .presets
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(cameras)
}

/// `--gdtf-dir`, or the default places (`stage_viz::paths`).
fn load_gdtf(gdtf_dir: Option<&Path>) -> anyhow::Result<Option<GdtfLibrary>> {
    let library = match gdtf_dir {
        Some(dir) => GdtfLibrary::load_dir(dir)?,
        None => GdtfLibrary::load_default(),
    };
    tracing::info!(profiles = library.len(), "stage-viz: GDTF profiles");
    Ok(Some(library))
}

/// `on` or `off`.
fn parse_switch(text: &str) -> anyhow::Result<bool> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        other => anyhow::bail!("expected on or off, got {other}"),
    }
}

/// `--house` and `--env-light`, applied to the venue's environment.
fn switch_environment_lights(venue: &mut Venue, switches: &[(String, bool)]) -> anyhow::Result<()> {
    for (group, on) in switches {
        let Some(environment) = venue.environment.as_mut() else {
            anyhow::bail!("this venue has no environment.json, so no {group} lights to switch");
        };
        anyhow::ensure!(
            environment.switch(group, *on),
            "the venue's environment has no light group {group:?}; it has {}",
            environment
                .light_groups
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(())
}

/// Parses an `x,y,z` point in metres, for `--eye` / `--look`.
fn parse_point(text: &str) -> anyhow::Result<Vec3> {
    let parts: Vec<&str> = text.split(',').collect();
    let [x, y, z] = parts[..] else {
        anyhow::bail!("expected x,y,z but got {text}");
    };
    Ok(Vec3::new(x.trim().parse()?, y.trim().parse()?, z.trim().parse()?))
}
