//! A setlist's Lights tab: the 3D stage, drawn in this process (iOS runs
//! no second process, so Studio's pane, the `stage-viz` program, isn't an
//! answer here) at what a phone may spend (`stage_3d::budget::Spend`), its
//! pictures drawn by a Blitz widget on the window's own device.
//!
//! The lights: the sACN the desktop's engine sends on the venue's network
//! (its DMX output pointed at this phone, `--dmx-to <phone>`: unicast, as
//! multicast needs an entitlement Apple grants by request), once anything
//! arrives; until then the recording shipped with the app, played on a
//! loop (`stage_3d::recording`). Joining the desktop's session would give
//! the same frames, but the rewrite's sessions don't reach past one
//! machine yet; sACN is what the engine already puts on the network.
//!
//! The venue, the fixture profiles, the stage's meshes and the recording
//! are the app's resources (`ios/build.sh` copies them in), found beside
//! the program; on a desktop run, in the checkout.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use stage_3d::budget::{Screen, Spend};
use stage_3d::offscreen::{Offscreen, Timing};
use stage_3d::recording::{Lights, Recording};

/// The venue the phone shows: Room 138, the one the recording was made in.
pub const VENUE: &str = "room138-cbu";

/// The recording's file, its rate and universes (the goldens' README).
pub const RECORDING: (&str, u32, &[u16]) = ("lights.frames.zz", 40, &[1]);

/// Where the stage's files are: the app's resources, beside the program
/// (`ios/build.sh` puts them there), else the checkout's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageFiles {
    /// The venue's name, as the tab says it.
    pub name: String,
    pub venue: PathBuf,
    pub gdtf: PathBuf,
    pub assets: PathBuf,
    pub recording: PathBuf,
}

impl StageFiles {
    /// In `resources` (the .app's folder), as `ios/build.sh` lays them out.
    pub fn bundled(resources: &Path) -> StageFiles {
        let stage = resources.join("stage");
        StageFiles { name: VENUE.to_owned(), venue: stage.join("venue"), gdtf: stage.join("gdtf"), assets: stage.join("assets"), recording: stage.join(RECORDING.0) }
    }

    /// The bundle's if it's there, else the checkout's (a desktop run).
    pub fn find(resources: Option<&Path>) -> StageFiles {
        match resources.map(StageFiles::bundled) {
            Some(files) if files.venue.is_dir() => files,
            _ => {
                let data = lighting_data::root().join("data");
                StageFiles {
                    name: VENUE.to_owned(),
                    venue: data.join("venues").join(VENUE),
                    gdtf: data.join("gdtf"),
                    assets: PathBuf::from(stage_3d::app::default_assets_dir()),
                    recording: data.join("goldens/out-of-the-black.frames.zz"),
                }
            }
        }
    }
}

/// The stage and where its lights come from, once started: one for the
/// app, kept while it runs (built once: Bevy's start-up is seconds).
pub struct Stage {
    pub offscreen: Offscreen,
    pub lights: Arc<Mutex<Lights>>,
    /// The venue's name, said on the tab.
    pub venue_name: String,
}

/// Start the stage on `files`' venue, lit by sACN on `sacn_port` or the
/// recording, for a tab `shown` pixels across and down.
///
/// # Errors
///
/// The venue doesn't load (the words).
pub fn start(files: &StageFiles, sacn_port: u16, shown: (u32, u32)) -> Result<Stage, String> {
    stage_3d::paths::set_gdtf_dir(files.gdtf.clone());
    let venue = stage_3d::Venue::load(&files.venue).map_err(|why| format!("{}: {why}", files.venue.display()))?;
    let gdtf = stage_3d::gdtf_geometry::GdtfLibrary::load_dir(&files.gdtf)
        .inspect_err(|why| tracing::warn!(dir = %files.gdtf.display(), error = %why, "studio-ios: no fixture profiles; each fixture draws from its category's mesh"))
        .ok();
    let most = venue.fixtures.iter().filter_map(|fixture| fixture.universe).max().unwrap_or(1).max(1);
    let (stage, live) = (stage_3d::DmxUniverses::new(), stage_3d::DmxUniverses::new());
    stage_3d::dmx::spawn_sacn_listener(live.clone(), most, sacn_port);
    let recording = std::fs::read(&files.recording)
        .map_err(|why| why.to_string())
        .and_then(|packed| Recording::from_packed(&packed, RECORDING.1, RECORDING.2));
    if let Err(why) = &recording {
        tracing::warn!(file = %files.recording.display(), error = %why, "studio-ios: no recording; the stage is dark until sACN arrives");
    }
    let lights = Arc::new(Mutex::new(Lights::Dark));
    // The player runs as long as the app does.
    drop(stage_3d::recording::play(stage.clone(), live, recording.ok(), Arc::default(), lights.clone()));
    let spend = Spend::on(Screen::Phone);
    let (min, max) = venue.bounds();
    let cameras = stage_3d::Cameras::load_or_builtin(&files.venue, min, max);
    let mut config = stage_3d::VizConfig { cameras, ..stage_3d::VizConfig::headless(venue, shown.0, shown.1) };
    config.assets_dir = files.assets.display().to_string();
    config.venue_dir = Some(files.venue.clone());
    look(&files.venue, &mut config);
    let venue_name = files.name.clone();
    Ok(Stage { offscreen: Offscreen::start(config, stage, gdtf, spend, shown), lights, venue_name })
}

/// The venue's own look (`venue.ig-venue`'s `look`: haze, exposure,
/// ambient, the rig's output), as `stage-viz` reads it.
fn look(venue: &Path, config: &mut stage_3d::VizConfig) {
    let look = std::fs::read_to_string(venue.join("venue.ig-venue"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|doc| doc.get("look").cloned());
    #[expect(clippy::cast_possible_truncation, reason = "a look's dials are small")]
    let number = |key: &str| look.as_ref().and_then(|look| look.get(key)).and_then(serde_json::Value::as_f64).map(|v| v as f32);
    if let Some(haze) = number("haze") {
        config.haze = haze;
    }
    if let Some(stops) = number("exposure") {
        config.exposure = stops;
    }
    if let Some(ambient) = number("ambient") {
        config.ambient = ambient;
    }
    if let Some(output) = number("output") {
        stage_3d::fixture_profile::set_output_scale(output);
    }
}

/// What the Lights tab says over the stage: where the lights come from,
/// and the frame time.
pub fn caption(lights: Lights, venue: &str, timing: Timing) -> String {
    let from = match lights {
        Lights::Live => "live sACN",
        Lights::Recorded => "recorded show",
        Lights::Dark => "waiting for sACN",
    };
    if timing.pictures == 0 {
        return format!("{venue} · {from} · starting…");
    }
    format!("{venue} · {from} · {:.1} ms a frame", timing.mean_ms)
}

/// The Lights tab's page: the stage filling it, a line saying where its
/// lights come from and what a frame takes.
#[component]
pub fn LightsPage() -> Element {
    let stage: Option<Rc<Result<Stage, String>>> = try_use_context();
    let Some(stage) = stage else { return rsx! {} };
    let stage = match stage.as_ref() {
        Ok(_) => stage,
        Err(why) => return rsx! { div { style: "margin:auto; color:#9aa0aa; font:14px system-ui; padding:24px;", "{why}" } },
    };
    use_hook({
        let stage = stage.clone();
        move || {
            if let Ok(stage) = stage.as_ref() {
                stage.offscreen.shown(true);
            }
        }
    });
    use_drop({
        let stage = stage.clone();
        move || {
            if let Ok(stage) = stage.as_ref() {
                stage.offscreen.shown(false);
            }
        }
    });
    // The caption, four times a second, a render only when it changed.
    let mut said = use_signal(String::new);
    let watched = stage.clone();
    use_future(move || {
        let watched = watched.clone();
        async move {
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(250)).await;
                if let Ok(stage) = watched.as_ref() {
                    let lights = *stage.lights.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let now = caption(lights, &stage.venue_name, stage.offscreen.timing());
                    if *said.peek() != now {
                        said.set(now);
                    }
                }
            }
        }
    });
    let widget = use_hook({
        let stage = stage.clone();
        move || CustomWidgetAttr::new(StageWidget { stage, gpu: None, texture: None, shown: 0 })
    });
    rsx! {
        div { "data-lights": "", style: "position:relative; flex:1 1 0px; min-height:0; background:#000;",
            object { "data": widget, style: "position:absolute; inset:0; width:100%; height:100%; display:block;" }
            div { "data-lights-caption": "{said}", style: "position:absolute; left:12px; right:12px; top:10px; color:#c8ccd4; font:12px system-ui, sans-serif; text-shadow:0 1px 2px #000;", "{said}" }
        }
    }
}

/// The stage's pictures, each written into a texture of the window's own
/// device and drawn filling the widget.
struct StageWidget {
    stage: Rc<Result<Stage, String>>,
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    /// The texture the renderer holds for us, its id and size.
    texture: Option<(wgpu::Texture, anyrender::ResourceId, (u32, u32))>,
    /// The number of the picture last written.
    shown: u64,
}

impl StageWidget {
    fn offscreen(&self) -> Option<&Offscreen> {
        self.stage.as_ref().as_ref().ok().map(|stage| &stage.offscreen)
    }
}

impl blitz_dom::Widget for StageWidget {
    fn can_create_surfaces(&mut self, render_ctx: &mut dyn anyrender::RenderContext) {
        if let Some(ctx) = render_ctx.renderer_specific_context()
            && let Ok(handle) = ctx.downcast::<wgpu_context::DeviceHandle>()
        {
            self.gpu = Some((handle.device.clone(), handle.queue.clone()));
        }
    }

    fn destroy_surfaces(&mut self) {
        self.gpu = None;
        self.texture = None;
    }

    fn requires_redraw(&self) -> bool {
        self.offscreen().and_then(Offscreen::latest).is_some_and(|picture| picture.number != self.shown)
    }

    fn needs_redraw(&self) -> bool {
        self.requires_redraw()
    }

    fn paint(&mut self, ctx: &mut dyn anyrender::RenderContext, _styles: &blitz_dom::node::ComputedStyles, width: u32, height: u32, _scale: f64) -> anyrender::Scene {
        use anyrender::PaintScene as _;
        let mut scene = anyrender::Scene::new();
        if self.gpu.is_none() {
            self.can_create_surfaces(ctx);
        }
        let Some(offscreen) = self.offscreen() else { return scene };
        offscreen.show_at((width, height));
        let Some(picture) = offscreen.latest() else { return scene };
        let Some((device, queue)) = &self.gpu else { return scene };
        let size = (picture.width, picture.height);
        if self.texture.as_ref().is_none_or(|(_, _, had)| *had != size) {
            if let Some((_, id, _)) = self.texture.take() {
                ctx.unregister_resource(id);
            }
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("stage-3d picture"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let Ok(id) = ctx.try_register_custom_resource(Box::new(texture.clone())) else { return scene };
            self.texture = Some((texture, id, size));
        }
        let Some((texture, id, _)) = &self.texture else { return scene };
        if picture.number != self.shown {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &picture.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
                wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            );
            self.shown = picture.number;
        }
        // The picture (a share of the widget's pixels) stretched over the
        // widget. A widget's scene is in the device's pixels: its layer's
        // texture is the box's physical size.
        let (w, h) = (f64::from(width), f64::from(height));
        scene.fill(
            peniko::Fill::NonZero,
            kurbo::Affine::IDENTITY,
            anyrender::Paint::Resource(peniko::ImageBrush { image: *id, sampler: peniko::ImageSampler::default() }),
            Some(kurbo::Affine::scale_non_uniform(w / f64::from(size.0), h / f64::from(size.1))),
            &kurbo::Rect::new(0.0, 0.0, w, h),
        );
        scene
    }
}
