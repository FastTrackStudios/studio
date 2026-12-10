//! The 3D stage drawn in this process: iOS runs no second process, so the
//! desktop's pane (the `stage-viz` program, `stage_pane`) isn't an answer
//! on a phone. Drawn at what a phone may spend (`stage_3d::budget::Spend`),
//! its pictures drawn by a Blitz widget on the window's own device; lit by
//! the sACN the app's engine sends it on a loopback port (`Hub::route_stage`,
//! as the desktop's pane is), or until any arrives, by the recording shipped
//! with the app (`stage_3d::recording`).
//!
//! The fixture profiles, the stage's meshes and the recording are the
//! app's resources (`scripts/bundle/ios.sh` copies them in), found beside
//! the program; on a desktop run, in the checkout.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use stage_3d::budget::{Screen, Spend};
use stage_3d::offscreen::Offscreen;
use stage_3d::recording::{Lights, Recording};

/// The venue the phone shows: Room 138, the one the recording was made in.
pub const VENUE: &str = "room138-cbu";

/// The recording's file, its rate and universes (the goldens' README).
pub const RECORDING: (&str, u32, &[u16]) = ("lights.frames.zz", 40, &[1]);

/// Where the stage's files are: the app's resources, beside the program
/// (`scripts/bundle/ios.sh` puts them there), else the checkout's.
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
    /// In `resources` (the .app's folder), as `scripts/bundle/ios.sh` lays them out.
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
    /// What the wire writes, or the phone's own engine: what the stage
    /// plays once anything arrives.
    pub live: stage_3d::DmxUniverses,
    /// The look held on the rig in Realtime (none: the wire or the
    /// recording), and the house look's bytes it starts from.
    pub held: stage_3d::recording::Held,
    pub house: Vec<(u16, u16, u8)>,
    /// The venue's name, said on the tab.
    pub venue_name: String,
    /// How many pages show the stage now: it draws while any does. A
    /// count, not a flag: the page shown again mounts before the one it
    /// replaces drops, and a flag left the stage paused (a black feed).
    pub showing: std::cell::Cell<u32>,
}

impl Stage {
    /// A page's feed (`page`, whether it counts now) shown or hidden.
    pub fn show(&self, page: &std::cell::Cell<bool>, shown: bool) {
        if page.replace(shown) == shown {
            return;
        }
        let now = if shown { self.showing.get() + 1 } else { self.showing.get().saturating_sub(1) };
        self.showing.set(now);
        self.offscreen.shown(now > 0);
    }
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
        .inspect_err(|why| tracing::warn!(dir = %files.gdtf.display(), error = %why, "phone: no fixture profiles; each fixture draws from its category's mesh"))
        .ok();
    let most = venue.fixtures.iter().filter_map(|fixture| fixture.universe).max().unwrap_or(1).max(1);
    let (stage, live) = (stage_3d::DmxUniverses::new(), stage_3d::DmxUniverses::new());
    stage_3d::dmx::spawn_sacn_listener(live.clone(), most, sacn_port);
    let heard = live.clone();
    let recording = std::fs::read(&files.recording)
        .map_err(|why| why.to_string())
        .and_then(|packed| Recording::from_packed(&packed, RECORDING.1, RECORDING.2));
    if let Err(why) = &recording {
        tracing::warn!(file = %files.recording.display(), error = %why, "phone: no recording; the stage is dark until sACN arrives");
    }
    let lights = Arc::new(Mutex::new(Lights::Dark));
    // The player runs as long as the app does.
    let held = stage_3d::recording::Held::default();
    let house = stage_3d::look::Look::HOUSE.bytes(venue.patch());
    drop(stage_3d::recording::play(stage.clone(), live, recording.ok(), held.clone(), Arc::default(), lights.clone()));
    let spend = spend_asked(std::env::var("STUDIO_IOS_STAGE").ok().as_deref()).unwrap_or_else(|| Spend::on(Screen::Phone));
    tracing::info!(scale = spend.scale, fps = spend.fps, taa = spend.quality.taa, fog_steps = spend.quality.fog_steps, "phone: the stage's spend");
    let (min, max) = venue.bounds();
    let cameras = stage_3d::Cameras::load_or_builtin(&files.venue, min, max);
    let mut config = stage_3d::VizConfig { cameras, ..stage_3d::VizConfig::headless(venue, shown.0, shown.1) };
    config.assets_dir = files.assets.display().to_string();
    config.venue_dir = Some(files.venue.clone());
    look(&files.venue, &mut config);
    let venue_name = files.name.clone();
    // On Apple GPUs the stage's textures are drawn as they are (`gpu`): no
    // picture leaves the GPU. Elsewhere (a desktop run) each is read back.
    let offscreen = if cfg!(target_vendor = "apple") { Offscreen::start_textures(config, stage, gdtf, spend, shown) } else { Offscreen::start(config, stage, gdtf, spend, shown) };
    Ok(Stage { offscreen, lights, live: heard, held, house, venue_name, showing: std::cell::Cell::new(0) })
}

/// The stage's spend asked for by `STUDIO_IOS_STAGE`, `preset:scale:fps`
/// (`low:0.75:60`; `potato`, `low` or `medium`), to measure another on the
/// bench; anything else, none (the phone's own).
fn spend_asked(asked: Option<&str>) -> Option<Spend> {
    let mut parts = asked?.split(':');
    let preset = match parts.next()? {
        "potato" => stage_3d::app::Preset::Potato,
        "low" => stage_3d::app::Preset::Low,
        "medium" => stage_3d::app::Preset::Medium,
        _ => return None,
    };
    let scale = parts.next()?.parse::<f32>().ok()?;
    let fps = parts.next()?.parse::<u32>().ok()?;
    let quality = stage_3d::app::RenderQuality { shadow_maps: 0, ssr: false, ssao: false, dof: false, ..stage_3d::app::RenderQuality::preset(preset) };
    Some(Spend { quality, scale, fps })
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

thread_local! {
    // layout:allow(static) the one stage of the app (Bevy's start-up is seconds): started on the first venue shown, kept while the app runs
    static STAGE: std::cell::RefCell<Option<(PathBuf, u16, Rc<Result<Stage, String>>)>> = const { std::cell::RefCell::new(None) };
}

/// The app's stage on `venue`, lit by the sACN on `port` (the engine's,
/// routed there by `Hub::route_stage`), for a feed `shown` pixels across
/// and down: started the first time, the same stage after. Another venue
/// later is said, and the first kept (the stage loads one venue).
fn stage_on(venue: &Path, port: u16, shown: (u32, u32)) -> (u16, Rc<Result<Stage, String>>) {
    STAGE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some((first, port, stage)) = slot.as_ref() {
            if first != venue {
                tracing::warn!(shown = %first.display(), asked = %venue.display(), "phone: the stage shows the venue it started on");
            }
            return (*port, stage.clone());
        }
        let resources = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        let files = StageFiles { name: venue.file_stem().map_or_else(|| VENUE.to_owned(), |name| name.to_string_lossy().into_owned()), venue: venue.to_path_buf(), ..StageFiles::find(resources.as_deref()) };
        crate::phone::layout_log::say(&format!("the stage started on {}: {}x{} px", files.name, shown.0, shown.1));
        let stage = Rc::new(start(&files, port, shown));
        *slot = Some((venue.to_path_buf(), port, stage.clone()));
        (port, stage)
    })
}

/// The port the app's stage listens on, once started (the engine is
/// routed there), else `port`.
pub fn port_or(port: u16) -> u16 {
    STAGE.with(|slot| slot.borrow().as_ref().map_or(port, |(_, port, _)| *port))
}

/// The 3D stage in this process, filling its box: the phone's
/// `stage_pane::StageLive`. Drawn while any feed shows it.
#[component]
pub fn StageFeed(venue: PathBuf, port: u16, #[props(default)] blind: bool) -> Element {
    let shown = use_hook(|| {
        // The feed's box: the window's width at 16:9, in the device's pixels.
        let (width, scale) = crate::phone::window_width();
        ((width * scale) as u32, (launcher_view::feed_height(width) * scale) as u32)
    });
    let (_, stage) = use_hook(|| stage_on(&venue, port, shown));
    let stage = match stage.as_ref() {
        Ok(_) => stage,
        Err(why) => return rsx! { div { "data-stage-3d": "stopped", style: "padding:6px 10px; font-size:12px; opacity:0.75;", "{why}" } },
    };
    let _ = blind;
    // This feed counts among those showing the stage while it's mounted.
    let page = use_hook(|| Rc::new(std::cell::Cell::new(false)));
    use_hook({
        let (stage, page) = (stage.clone(), page.clone());
        move || {
            if let Ok(stage) = stage.as_ref() {
                stage.show(&page, true);
            }
        }
    });
    use_drop({
        let (stage, page) = (stage.clone(), page.clone());
        move || {
            if let Ok(stage) = stage.as_ref() {
                stage.show(&page, false);
            }
        }
    });
    // The feed's widget. Its attribute gives the widget once (Blitz takes
    // it out), so when the feed's element is made again the new element got
    // none and the feed stayed black. The live widget, dropped with its
    // element, says so (`StageWidget::drop`); a new one is made for the
    // element that took its place.
    let mut generation = use_signal(|| 0_u32);
    let dropped = use_hook(|| Rc::new(std::cell::Cell::new(None::<u32>)));
    use_future({
        let dropped = dropped.clone();
        move || {
            let dropped = dropped.clone();
            async move {
                loop {
                    futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
                    if let Some(gone) = dropped.take()
                        && gone == *generation.peek()
                    {
                        generation += 1;
                    }
                }
            }
        }
    });
    let made = use_hook(|| Rc::new(std::cell::RefCell::new(None::<(u32, CustomWidgetAttr)>)));
    let now = generation();
    let widget = {
        let mut made = made.borrow_mut();
        if made.as_ref().is_none_or(|(at, _)| *at != now) {
            let fresh = StageWidget { stage: stage.clone(), gpu: None, textures: Vec::new(), shown: None, said: (false, false), generation: now, dropped: dropped.clone(), holds: Vec::new() };
            *made = Some((now, CustomWidgetAttr::new(fresh)));
        }
        made.as_ref().map(|(_, attr)| attr.clone()).expect("made just now")
    };
    rsx! {
        div { "data-stage-3d": "frames", style: "width:100%; height:100%; position:relative;",
            object { "data": widget, style: "position:absolute; inset:0; width:100%; height:100%; display:block;" }
        }
    }
}

/// The stage's pictures, drawn filling the widget as a layer over the page.
/// On Apple GPUs each of the stage's textures is taken into the window's
/// device as it is (`gpu::import`, once a texture); elsewhere each picture
/// read back is written into one texture of the window's.
struct StageWidget {
    stage: Rc<Result<Stage, String>>,
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    /// The textures the renderer holds for us: (slot, size, texture, id).
    textures: Vec<(usize, (u32, u32), wgpu::Texture, anyrender::ResourceId)>,
    /// The frame drawn last: its number and the resource it is.
    shown: Option<(u64, anyrender::ResourceId)>,
    /// Said once: the first paint, and the first that drew nothing (why).
    said: (bool, bool),
    /// Which of the page's widgets this is, and where it says it was
    /// dropped (its element gone: the page makes another).
    generation: u32,
    dropped: Rc<std::cell::Cell<Option<u32>>>,
    /// The stage's slots this widget's last paint sampled, held until the
    /// window's GPU is done with that frame (`paint`).
    holds: Vec<stage_3d::offscreen::SlotHold>,
}

impl Drop for StageWidget {
    fn drop(&mut self) {
        self.dropped.set(Some(self.generation));
    }
}

impl StageWidget {
    /// The first paint that drew nothing, said once, and why.
    fn say_nothing(&mut self, why: &'static str) {
        if !self.said.1 {
            self.said.1 = true;
            tracing::info!(why, "phone: the stage's widget drew nothing");
        }
    }

    fn offscreen(&self) -> Option<&Offscreen> {
        self.stage.as_ref().as_ref().ok().map(|stage| &stage.offscreen)
    }

    /// The newest frame's number, whichever way the stage gives it.
    fn newest(&self) -> Option<u64> {
        let offscreen = self.offscreen()?;
        offscreen.latest_gpu().map(|picture| picture.number).or_else(|| offscreen.latest().map(|picture| picture.number))
    }

    /// The renderer's resource for `slot`'s texture at `size`, registered
    /// with `make` the first time.
    fn resource(&mut self, ctx: &mut dyn anyrender::RenderContext, slot: usize, size: (u32, u32), make: impl FnOnce() -> Option<wgpu::Texture>) -> Option<(anyrender::ResourceId, bool)> {
        if let Some((_, _, _, id)) = self.textures.iter().find(|(s, z, _, _)| *s == slot && *z == size) {
            return Some((*id, false));
        }
        // Another size: the old textures go.
        for (_, _, _, id) in self.textures.extract_if(.., |(_, z, _, _)| *z != size) {
            ctx.unregister_resource(id);
        }
        let texture = make()?;
        let id = ctx.try_register_custom_resource(Box::new(texture.clone())).ok()?;
        self.textures.push((slot, size, texture, id));
        Some((id, true))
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
        self.textures.clear();
        self.shown = None;
    }

    fn requires_redraw(&self) -> bool {
        self.newest().is_some_and(|number| self.shown.is_none_or(|(shown, _)| shown != number))
    }

    fn needs_redraw(&self) -> bool {
        self.requires_redraw()
    }

    /// The stage's texture fills the widget: drawn as a layer over the page
    /// kept, so a new frame of the stage repaints it alone, not the page.
    fn composite_texture(&self) -> Option<anyrender::ResourceId> {
        self.shown.map(|(_, id)| id)
    }

    fn paint(&mut self, ctx: &mut dyn anyrender::RenderContext, _styles: &blitz_dom::node::ComputedStyles, width: u32, height: u32, _scale: f64) -> anyrender::Scene {
        use anyrender::PaintScene as _;
        let mut scene = anyrender::Scene::new();
        if self.gpu.is_none() {
            self.can_create_surfaces(ctx);
        }
        if !self.said.0 {
            self.said.0 = true;
            tracing::info!(width, height, gpu = self.gpu.is_some(), "phone: the stage's widget paints");
            let picture = self.offscreen().and_then(Offscreen::latest_gpu).map(|picture| (picture.slot, picture.width, picture.height));
            crate::phone::layout_log::say(&format!("stage widget's first paint: {width}x{height} px (its content box), gpu {}, newest picture (slot, w, h) {picture:?}", self.gpu.is_some()));
        }
        let Some((device, queue)) = self.gpu.clone() else {
            self.say_nothing("no GPU device from the renderer");
            return scene;
        };
        // The last paint's frame is on the window's GPU now: its slots go
        // back to the stage once that work is done, not before (the stage
        // draws on a queue of its own and would clear what's still read).
        let before = std::mem::take(&mut self.holds);
        if !before.is_empty() {
            queue.on_submitted_work_done(move || drop(before));
        }
        let Some(offscreen) = self.offscreen() else { return scene };
        offscreen.show_at((width, height));
        let (gpu_picture, read_back) = (offscreen.latest_gpu().is_some(), offscreen.latest().is_some());
        let drawn = if let Some(picture) = offscreen.latest_gpu() {
            // The stage's own texture, as it is.
            let size = (picture.width, picture.height);
            let hold = offscreen.hold(picture.slot);
            self.resource(ctx, picture.slot, size, || gpu::import(&device, &picture)).map(|(id, _)| {
                self.holds.push(hold);
                (picture.number, id, size)
            })
        } else if let Some(picture) = offscreen.latest() {
            // Read back (not an Apple GPU): written into the one texture.
            let size = (picture.width, picture.height);
            self.resource(ctx, 0, size, || Some(gpu::texture(&device, size))).map(|(id, _)| {
                if self.shown.is_none_or(|(shown, _)| shown != picture.number)
                    && let Some((_, _, texture, _)) = self.textures.iter().find(|(_, _, _, had)| *had == id)
                {
                    gpu::write(&queue, texture, &picture);
                }
                (picture.number, id, size)
            })
        } else {
            None
        };
        let Some((number, id, size)) = drawn else {
            self.say_nothing(if gpu_picture || read_back { "the picture's texture didn't register" } else { "no picture yet" });
            return scene;
        };
        self.shown = Some((number, id));
        // The picture (a share of the widget's pixels) stretched over the
        // widget. A widget's scene is in the device's pixels: its layer's
        // texture is the box's physical size.
        let (w, h) = (f64::from(width), f64::from(height));
        scene.fill(
            peniko::Fill::NonZero,
            kurbo::Affine::IDENTITY,
            anyrender::Paint::Resource(peniko::ImageBrush { image: id, sampler: peniko::ImageSampler::default() }),
            Some(kurbo::Affine::scale_non_uniform(w / f64::from(size.0), h / f64::from(size.1))),
            &kurbo::Rect::new(0.0, 0.0, w, h),
        );
        scene
    }
}

/// The stage's textures in the window's device.
mod gpu {
    use stage_3d::offscreen::{GpuPicture, Picture};

    /// The texture the stage drew `picture` into (its own device's), as a
    /// texture of the window's `device`: the same Metal texture, no copy.
    /// Both devices are the one physical GPU, each with a queue of its own,
    /// so the stage's work never waits in the window's queue. The stage
    /// publishes a texture only once its frame is finished on the GPU, and
    /// draws into it again only once the window's GPU is done with it
    /// (`offscreen::SlotHold`).
    #[cfg(target_vendor = "apple")]
    pub fn import(device: &wgpu::Device, picture: &GpuPicture) -> Option<wgpu::Texture> {
        use objc2::Message as _;
        use wgpu::hal::api::Metal;
        // SAFETY: the stage's texture is a Metal texture (an Apple GPU), alive
        // as long as `picture` holds it; the raw handle is retained.
        let raw = unsafe { picture.texture.as_hal::<Metal>() }?.raw_handle().retain();
        let size = wgpu::Extent3d { width: picture.width, height: picture.height, depth_or_array_layers: 1 };
        // SAFETY: `raw` is a 2D RGBA8 texture of `size`, one layer, one mip,
        // made on the same MTLDevice as `device`'s (one GPU).
        let hal = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                raw,
                wgpu::TextureFormat::Rgba8Unorm,
                objc2_metal::MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent { width: picture.width, height: picture.height, depth: 1 },
                None,
            )
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("stage-3d picture (the stage's)"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        };
        // SAFETY: `hal` was made just now from a texture matching `desc`.
        Some(unsafe { device.create_texture_from_hal::<Metal>(hal, &desc, wgpu::TextureUses::RESOURCE) })
    }

    #[cfg(not(target_vendor = "apple"))]
    pub fn import(_device: &wgpu::Device, _picture: &GpuPicture) -> Option<wgpu::Texture> {
        None
    }

    /// A texture of the window's for pictures read back.
    pub fn texture(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage-3d picture"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    /// `picture`, read back, written into `texture`.
    pub fn write(queue: &wgpu::Queue, texture: &wgpu::Texture, picture: &Picture) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &picture.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(picture.width * 4), rows_per_image: Some(picture.height) },
            wgpu::Extent3d { width: picture.width, height: picture.height, depth_or_array_layers: 1 },
        );
    }
}
