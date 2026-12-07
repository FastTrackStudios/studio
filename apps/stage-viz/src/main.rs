//! The 3D stage viewer. Argument parsing, then `stage_viz::run`.
//!
//! ```text
//! stage-viz --venue <dir>                                  # a window, lit by sACN/Art-Net
//! stage-viz --venue <dir> --snapshot out.png [--view house] [--wait <s>]
//! stage-viz ... --sacn-port 15568 --artnet-port 16454      # beside another viewer
//! stage-viz --venue <dir> --frame frame.json --snapshot out.png   # one frame, offline
//! stage-viz --venue <dir> --embed <socket> [--width W --height H]  # Studio's panel
//! ```
//!
//! `--embed` is how Studio starts it, for a panel in its own window: no
//! window here, the frames into shared memory and said on the socket
//! Studio listens on, the lights as sACN on a loopback port this process
//! binds and tells Studio (`stage_viz::embed`). It ends when the socket
//! closes.
//!
//! `--frame` takes one frame as Studio answers it (`lights_read.frame`
//! with bytes, or the lighting lens's `lighting.frame`): the stage lit by
//! exactly that, no network listened to (a show's moment in 3D, offline).
//!
//! The wire is its only input, so it can't show anything but what was
//! sent: run the engine with a DMX output (Art-Net or sACN) and the viewer
//! shows the engine's output, following the transport. With nothing on the
//! network every fixture renders dark. A still waits (`--wait`, default 10
//! s) for the first frame to arrive and renders it.

use bevy::math::Vec3;
use stage_viz::gdtf_geometry::GdtfLibrary;
use stage_viz::{Grade, Input, RenderQuality, Venue, ViewPreset, VizConfig, run};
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
    // Where the listeners bind: 5568 and 6454 unless another viewer has them.
    sacn_port: u16,
    artnet_port: u16,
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
    // A framed still's own view height, degrees.
    fov: Option<f32>,
    camera_preset: Option<String>,
    env_lights: Vec<(String, bool)>,
    wait: std::time::Duration,
    // One frame from a file instead of the wire.
    frame: Option<PathBuf>,
    // Studio's panel: the socket Studio listens on.
    embed: Option<PathBuf>,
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
            // Off: Bevy's auto exposure faults Apple's GPU (`VizSettings::auto_exposure`).
            auto_exposure: false,
            grade: Grade::Neutral,
            ambient: 0.15,
            max_universe: 4,
            sacn_port: stage_viz::dmx::SACN_PORT,
            artnet_port: stage_viz::dmx::ARTNET_PORT,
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
            fov: None,
            camera_preset: None,
            env_lights: Vec::new(),
            wait: std::time::Duration::from_secs(10),
            frame: None,
            embed: None,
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
                "--sacn-port" => cfg.sacn_port = next("a UDP port")?.parse()?,
                "--artnet-port" => cfg.artnet_port = next("a UDP port")?.parse()?,
                "--show-props" => cfg.show_props = true,
                "--hide-props" => cfg.show_props = false,
                "--settle-frames" => cfg.settle_frames = next("a number")?.parse()?,
                "--eye" => cfg.eye = Some(parse_point(&next("x,y,z in metres")?)?),
                "--look" => cfg.look = Some(parse_point(&next("x,y,z in metres")?)?),
                "--fov" => cfg.fov = Some(next("a vertical field of view in degrees")?.parse()?),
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
                "--frame" => cfg.frame = Some(PathBuf::from(next("a frame's JSON file")?)),
                "--embed" => cfg.embed = Some(PathBuf::from(next("the socket Studio listens on")?)),
                "--wait" => cfg.wait = std::time::Duration::from_secs_f64(next("seconds")?.parse()?),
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
    // A still with no view, eye or camera asked for frames the whole rig.
    if args.snapshot.is_some() && args.eye.is_none() && args.camera_preset.is_none() && !args.given("--view") {
        let rig: Vec<Vec3> = venue.fixtures.iter().filter(|f| f.patched).map(|f| f.position.to_vec3()).collect();
        #[expect(clippy::cast_precision_loss, clippy::as_conversions, reason = "a picture's aspect")]
        let aspect = args.width as f32 / args.height.max(1) as f32;
        if let Some((eye, look, fov)) = ViewPreset::frame_rig(&rig, venue.bounds(), aspect) {
            args.eye = Some(eye);
            args.look = Some(look);
            args.fov = Some(fov);
        }
    }
    tracing::info!(
        venue = %args.venue_dir.display(),
        fixtures = venue.fixtures.len(),
        room_objects = venue.room.len(),
        "stage-viz: venue loaded"
    );
    let input = input(&args, &venue)?;
    let gdtf = load_gdtf(args.gdtf_dir.as_deref())?;
    let embed = args.embed.clone();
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
        wait: args.wait,
        show_props: args.show_props,
        camera: args.eye.zip(args.look),
        camera_fov: args.fov,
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
        venue_dir: Some(args.venue_dir.clone()),
    };
    match embed {
        Some(socket) => stage_viz::embed::serve(config, &socket, args.venue_dir.clone(), gdtf, args.max_universe),
        None => {
            run(config, &input, gdtf);
            Ok(())
        }
    }
}

/// The listeners: sACN on universes `1..=max_universe`, Art-Net by the
/// venue's port addresses.
fn input(args: &Args, _venue: &Venue) -> anyhow::Result<Input> {
    Ok(Input {
        max_universe: args.max_universe,
        sacn_port: args.sacn_port,
        artnet_port: args.artnet_port,
        frame: args.frame.as_deref().map(read_frame).transpose()?,
    })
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

/// The frame in the file at `path` (`--frame`).
fn read_frame(path: &Path) -> anyhow::Result<Vec<(u16, Vec<u8>)>> {
    let text = std::fs::read_to_string(path).map_err(|why| anyhow::anyhow!("--frame {}: {why}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|why| anyhow::anyhow!("--frame {}: not JSON: {why}", path.display()))?;
    stage_viz::dmx::frame_from_json(&value).map_err(|why| anyhow::anyhow!("--frame {}: {why}", path.display()))
}
