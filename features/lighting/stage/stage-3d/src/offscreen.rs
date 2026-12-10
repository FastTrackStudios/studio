//! The stage drawn off screen on a thread of its own, each picture read
//! back for a host in the same process that draws it itself: the phone's
//! Lights tab (iOS runs no second process, so Studio's pane, a process of
//! its own, isn't an answer there).
//!
//! The same offscreen app a still and Studio's pane render with
//! ([`Headless`]), stepped no faster than [`Spend::fps`], at
//! [`Spend::picture_size`] of what the host shows it at; the newest picture
//! is kept for the host to take, rows packed. What each step takes is
//! measured ([`Timing`]): the stage's frame time on the device.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::asset::Assets;
use bevy::image::Image;
use bevy::prelude::On;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::render_resource::Extent3d;

use crate::app::{Headless, VizConfig};
use crate::budget::Spend;
use crate::gdtf_geometry::GdtfLibrary;
use crate::DmxUniverses;

/// GPU copies are rows of a multiple of 256 bytes: the readback's.
const ROW_ALIGN: usize = 256;

/// How many steps a [`Timing`] averages.
const WINDOW: usize = 60;

/// A picture of the stage: `width` × `height` RGBA (sRGB), rows packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Counts up from 1, one a picture.
    pub number: u64,
}

/// What the stage's steps have taken, over the last [`WINDOW`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timing {
    /// Pictures made since the start.
    pub pictures: u64,
    /// The mean step, ms: the frame time.
    pub mean_ms: f64,
    /// The longest step, ms.
    pub worst_ms: f64,
}

/// The last steps' times, and what they come to.
#[derive(Debug, Default)]
struct Steps {
    ms: Vec<f64>,
    pictures: u64,
}

impl Steps {
    fn add(&mut self, ms: f64) {
        if self.ms.len() == WINDOW {
            self.ms.remove(0);
        }
        self.ms.push(ms);
    }

    fn timing(&self) -> Timing {
        let n = self.ms.len().max(1);
        #[expect(clippy::cast_precision_loss, reason = "at most WINDOW steps")]
        let mean_ms = self.ms.iter().sum::<f64>() / n as f64;
        Timing { pictures: self.pictures, mean_ms, worst_ms: self.ms.iter().copied().fold(0.0, f64::max) }
    }
}

/// The stage's picture on the GPU: the texture the stage draws into on a
/// device its host lent ([`Offscreen::lend`]), which the host samples where
/// it is. `number` counts the frames drawn into it, from 1.
#[derive(Debug, Clone)]
pub struct GpuPicture {
    pub texture: wgpu::Texture,
    pub width: u32,
    pub height: u32,
    pub number: u64,
}

/// What the stage's thread and its host share.
#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Arc<Picture>>>,
    /// Drawing on a lent device: the texture and the frames drawn into it.
    latest_gpu: Mutex<Option<GpuPicture>>,
    /// The device lent, until the thread takes it.
    lent: Mutex<Option<crate::shared_gpu::SharedGpu>>,
    /// The size the host shows the stage at, physical pixels.
    shown: Mutex<(u32, u32)>,
    steps: Mutex<Steps>,
    stop: AtomicBool,
    /// Nobody's looking: the thread draws nothing until shown again.
    paused: AtomicBool,
}

/// The stage, drawing on its own thread until dropped.
pub struct Offscreen {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Offscreen {
    /// The stage `config` says, lit by `dmx`, drawn for a host showing it
    /// `shown` pixels across and down, spending what `spend` says.
    #[must_use]
    pub fn start(config: VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, spend: Spend, shown: (u32, u32)) -> Offscreen {
        let shared = Arc::new(Shared { shown: Mutex::new(shown), ..Shared::default() });
        let on_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("stage-3d".to_owned())
            .spawn(move || draw(&config, dmx, gdtf, spend, &on_thread))
            .ok();
        Offscreen { shared, thread }
    }

    /// The stage, drawn on the device its host lends ([`Offscreen::lend`]):
    /// nothing is drawn until then, and no picture leaves the GPU
    /// ([`Offscreen::latest_gpu`]).
    #[must_use]
    pub fn start_shared(config: VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, spend: Spend, shown: (u32, u32)) -> Offscreen {
        let shared = Arc::new(Shared { shown: Mutex::new(shown), ..Shared::default() });
        let on_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("stage-3d".to_owned())
            .spawn(move || draw_shared(&config, dmx, gdtf, spend, &on_thread))
            .ok();
        Offscreen { shared, thread }
    }

    /// The host's device, for a stage started with
    /// [`Offscreen::start_shared`]: it draws on it from now on. Only the
    /// first one lent counts.
    pub fn lend(&self, gpu: crate::shared_gpu::SharedGpu) {
        let mut lent = self.shared.lent.lock().unwrap_or_else(PoisonError::into_inner);
        if lent.is_none() {
            *lent = Some(gpu);
        }
    }

    /// The texture the stage draws into on the lent device, once it does.
    #[must_use]
    pub fn latest_gpu(&self) -> Option<GpuPicture> {
        self.shared.latest_gpu.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The newest picture, if one has been made.
    #[must_use]
    pub fn latest(&self) -> Option<Arc<Picture>> {
        self.shared.latest.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The host shows the stage at `shown` pixels now: the next pictures
    /// are made for that.
    pub fn show_at(&self, shown: (u32, u32)) {
        *self.shared.shown.lock().unwrap_or_else(PoisonError::into_inner) = shown;
    }

    /// Whether anyone's looking: a stage not shown draws nothing (a phone's
    /// battery), and picks up where it was when shown again.
    pub fn shown(&self, shown: bool) {
        self.shared.paused.store(!shown, Ordering::Relaxed);
    }

    /// What the steps have taken.
    #[must_use]
    pub fn timing(&self) -> Timing {
        self.shared.steps.lock().unwrap_or_else(PoisonError::into_inner).timing()
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // A thread that panicked has nothing left to stop.
            let _ = thread.join();
        }
    }
}

/// The stage's thread: built, then stepped no faster than `spend.fps`,
/// each picture read back and kept, until stopped.
fn draw(config: &VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, spend: Spend, shared: &Shared) {
    let shown = *shared.shown.lock().unwrap_or_else(PoisonError::into_inner);
    let mut size = spend.picture_size(shown);
    let config = VizConfig { width: size.0, height: size.1, quality: spend.quality, ..config.clone() };
    let mut headless = Headless::build(config, dmx, gdtf);
    let target = headless.target_image();
    let read: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
    let into = read.clone();
    headless.world_mut().spawn(Readback::texture(target.clone())).observe(move |done: On<ReadbackComplete>| {
        *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(done.data.clone());
    });
    let span = tracing::info_span!("stage_3d.offscreen", width = size.0, height = size.1, fps = spend.fps).entered();
    let mut last = Instant::now().checked_sub(spend.frame_time()).unwrap_or_else(Instant::now);
    let mut number = 0;
    while !shared.stop.load(Ordering::Relaxed) {
        if shared.paused.load(Ordering::Relaxed) {
            std::thread::sleep(spend.frame_time() * 4);
            continue;
        }
        let wanted = spend.picture_size(*shared.shown.lock().unwrap_or_else(PoisonError::into_inner));
        if wanted != size {
            if let Some(mut image) = headless.world_mut().resource_mut::<Assets<Image>>().get_mut(&target) {
                image.resize(Extent3d { width: wanted.0, height: wanted.1, depth_or_array_layers: 1 });
            }
            size = wanted;
            *read.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        let wait = spend.frame_time().saturating_sub(last.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        last = Instant::now();
        headless.step();
        let ms = last.elapsed().as_secs_f64() * 1e3;
        let Some(padded) = read.lock().unwrap_or_else(PoisonError::into_inner).take() else { continue };
        let Some(rgba) = packed(&padded, size) else { continue };
        number += 1;
        *shared.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(Picture { width: size.0, height: size.1, rgba, number }));
        let mut steps = shared.steps.lock().unwrap_or_else(PoisonError::into_inner);
        steps.add(ms);
        steps.pictures = number;
        if number % 150 == 0 {
            let timing = steps.timing();
            tracing::info!(pictures = number, mean_ms = timing.mean_ms, worst_ms = timing.worst_ms, "stage-3d: frame time");
        }
    }
    drop(span);
}

/// The stage's thread on a lent device: waits for it, builds the app on
/// it drawing into a texture of that device, then steps no faster than
/// `spend.fps`. The texture is made again when the host's size changes.
fn draw_shared(config: &VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, spend: Spend, shared: &Shared) {
    let gpu = loop {
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        if let Some(gpu) = shared.lent.lock().unwrap_or_else(PoisonError::into_inner).take() {
            break gpu;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let shown = *shared.shown.lock().unwrap_or_else(PoisonError::into_inner);
    let mut size = spend.picture_size(shown);
    let (mut texture, view) = target(&gpu.device, size);
    let config = VizConfig { width: size.0, height: size.1, quality: spend.quality, ..config.clone() };
    let mut headless = Headless::build_shared(config, dmx, gdtf, &gpu, view);
    let span = tracing::info_span!("stage_3d.offscreen", width = size.0, height = size.1, fps = spend.fps, gpu = "shared").entered();
    // The last frame's GPU work is done; the time from one frame's start to
    // its work done is the step's.
    let done = Arc::new(AtomicBool::new(true));
    let mut gpu_started = Instant::now();
    let mut last = Instant::now().checked_sub(spend.frame_time()).unwrap_or_else(Instant::now);
    let mut number = 0;
    while !shared.stop.load(Ordering::Relaxed) {
        if shared.paused.load(Ordering::Relaxed) {
            std::thread::sleep(spend.frame_time() * 4);
            continue;
        }
        let wanted = spend.picture_size(*shared.shown.lock().unwrap_or_else(PoisonError::into_inner));
        if wanted != size {
            let (made, view) = target(&gpu.device, wanted);
            headless
                .world_mut()
                .resource_mut::<bevy::render::texture::ManualTextureViews>()
                .insert(bevy::camera::ManualTextureViewHandle(0), view);
            texture = made;
            size = wanted;
        }
        let wait = spend.frame_time().saturating_sub(last.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        // The last frame's GPU work not done yet: no new frame on top of it
        // (the GPU would fall behind, and the window's frames with it).
        if !done.load(Ordering::Acquire) {
            // Non-blocking: it runs the callbacks of work done, nothing else.
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            std::thread::sleep(std::time::Duration::from_millis(2));
            continue;
        }
        let ms = gpu_started.elapsed().as_secs_f64() * 1e3;
        last = Instant::now();
        headless.step_unwaited();
        done.store(false, Ordering::Release);
        let flag = done.clone();
        gpu.queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
        gpu_started = last;
        number += 1;
        *shared.latest_gpu.lock().unwrap_or_else(PoisonError::into_inner) = Some(GpuPicture { texture: texture.clone(), width: size.0, height: size.1, number });
        let mut steps = shared.steps.lock().unwrap_or_else(PoisonError::into_inner);
        steps.add(ms);
        steps.pictures = number;
        if number % 150 == 0 {
            let timing = steps.timing();
            tracing::info!(pictures = number, mean_ms = timing.mean_ms, worst_ms = timing.worst_ms, "stage-3d: frame time");
        }
    }
    drop(span);
}

/// A texture for the stage to draw into and its host to sample: stored as
/// plain RGBA8, drawn through an sRGB view, so what the host samples is the
/// sRGB bytes a readback would have given (its pictures are sRGB).
fn target(device: &wgpu::Device, size: (u32, u32)) -> (wgpu::Texture, bevy::render::texture::ManualTextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("stage-3d shared target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor { format: Some(wgpu::TextureFormat::Rgba8UnormSrgb), ..wgpu::TextureViewDescriptor::default() });
    let manual = bevy::render::texture::ManualTextureView {
        texture_view: view.into(),
        size: bevy::math::UVec2::new(size.0, size.1),
        view_format: wgpu::TextureFormat::Rgba8UnormSrgb,
    };
    (texture, manual)
}

/// A readback's rows (each padded to [`ROW_ALIGN`]) packed, for a picture
/// `size` across and down; `None` when it's another size's (read back
/// before a resize).
#[must_use]
pub fn packed(padded: &[u8], size: (u32, u32)) -> Option<Vec<u8>> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let row = width * 4;
    let stride = row.div_ceil(ROW_ALIGN) * ROW_ALIGN;
    if padded.len() != stride * height {
        return None;
    }
    let mut rgba = Vec::with_capacity(row * height);
    for line in padded.chunks_exact(stride) {
        rgba.extend_from_slice(line.get(..row)?);
    }
    Some(rgba)
}
