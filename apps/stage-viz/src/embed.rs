//! `stage-viz --embed <socket>`: the viewer as a panel in Studio's window,
//! in a process of its own (`stage_link`; `features/lighting/WIRING.md`,
//! "The 3D stage in Studio's window").
//!
//! The offscreen app a still renders with ([`Headless`]), pumped here by
//! hand: each frame its picture is read back from the GPU (Bevy's
//! `Readback`) into a free slot of the shared ring and announced; Studio
//! uploads it and hands the slot back. The panel's size is the render's;
//! its pointer and keys move the main view, as old Studio's pane did
//! (drag to turn, right- or Shift-drag to move, the wheel to come closer,
//! the number keys for the room's presets, Alt/Ctrl with a number to save
//! the view on it).
//!
//! The lights arrive as sACN on `127.0.0.1:<port>`, a port this process
//! bound and tells Studio. The socket closing (Studio gone, or done with
//! the panel) ends the process.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::asset::Assets;
use bevy::image::Image;
use bevy::prelude::{Handle, On};
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::render_resource::Extent3d;
use stage_link::ring::{Layout, Ring};
use stage_link::wire::{self, Button, Phase, ToStudio, ToViewer};

use crate::app::{Headless, VizConfig};
use crate::camera::{ActiveCamera, CameraPreset, CameraState, CameraTarget};
use crate::gdtf_geometry::GdtfLibrary;
use crate::orbit::Orbit;
use crate::DmxUniverses;

/// Frames in the ring: one Studio shows, one in flight, one being drawn.
const SLOTS: u8 = 3;

/// The fastest the viewer draws: a display's rate.
const FRAME: Duration = Duration::from_millis(16);

/// How long the viewer waits for Studio's next word when it has no slot
/// to draw into.
const WAIT: Duration = Duration::from_millis(50);

/// GPU copies are rows of a multiple of 256 bytes (`wgpu`'s
/// `COPY_BYTES_PER_ROW_ALIGNMENT`): the readback's rows, so the ring's.
const ROW_ALIGN: u32 = 256;

/// A row of `width` RGBA pixels as the GPU copies it.
#[must_use]
pub fn stride(width: u32) -> u32 {
    width.saturating_mul(4).div_ceil(ROW_ALIGN).saturating_mul(ROW_ALIGN)
}

/// What Studio said, as the reader thread passes it on.
enum Heard {
    Said(ToViewer),
    /// The socket closed: Studio is gone or done.
    Gone,
}

/// The viewer serving Studio's panel on `socket`, the venue's folder at
/// `venue_dir` (where a saved view goes), until Studio closes the socket.
///
/// # Errors
/// The socket or the loopback port couldn't be opened, or the first
/// buffers couldn't be made.
pub fn serve(config: VizConfig, socket: &Path, venue_dir: PathBuf, gdtf: Option<GdtfLibrary>, max_universe: u16) -> anyhow::Result<()> {
    let stream = UnixStream::connect(socket).map_err(|why| anyhow::anyhow!("{}: {why}", socket.display()))?;
    let mut to_studio = stream.try_clone()?;
    let said = listen(stream);
    // The lights: sACN on a loopback port of our own.
    let udp = std::net::UdpSocket::bind(("127.0.0.1", 0))?;
    let sacn_port = udp.local_addr()?.port();
    let dmx = DmxUniverses::new();
    crate::dmx::spawn_sacn_on_socket(dmx.clone(), max_universe, udp);
    let (width, height) = (config.width.max(1), config.height.max(1));
    let mut panel = Panel::start(config, dmx, gdtf, venue_dir, (width, height))?;
    send(&mut to_studio, &ToStudio::Ready { version: wire::VERSION, sacn_port })?;
    send(&mut to_studio, &panel.buffers())?;
    tracing::info!(sacn_port, width, height, "stage-viz: serving Studio's panel");
    panel.run(&said, &mut to_studio)
}

/// Studio's messages, read on a thread of their own into a channel.
fn listen(stream: UnixStream) -> Receiver<Heard> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            match wire::read::<ToViewer>(&line) {
                Ok(message) => {
                    if tx.send(Heard::Said(message)).is_err() {
                        return;
                    }
                }
                Err(why) => tracing::warn!(%why, "stage-viz: Studio said something else"),
            }
        }
        let _ = tx.send(Heard::Gone);
    });
    rx
}

fn send(to_studio: &mut UnixStream, message: &ToStudio) -> std::io::Result<()> {
    to_studio.write_all(wire::line(message).as_bytes())
}

/// The offscreen app, its ring, and the panel's camera.
struct Panel {
    headless: Headless,
    target: Handle<Image>,
    /// The newest picture read back, and the size it was drawn at.
    picture: Arc<Mutex<Option<Vec<u8>>>>,
    size: (u32, u32),
    ring: Ring,
    buffers: u64,
    /// Which slots are this side's to draw into.
    free: Vec<bool>,
    seq: u64,
    orbit: Orbit,
    /// Where a drag started from, and whether it moves (else turns).
    drag: Option<(f32, f32, bool)>,
    venue_dir: PathBuf,
}

impl Panel {
    fn start(config: VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, venue_dir: PathBuf, size: (u32, u32)) -> anyhow::Result<Panel> {
        let mut headless = Headless::build(VizConfig { width: size.0, height: size.1, ..config }, dmx, gdtf);
        let target = headless.target_image();
        // The panel owns the keyboard: the number keys come from Studio.
        if let Some(mut active) = headless.world_mut().get_resource_mut::<ActiveCamera>() {
            active.keys = false;
        }
        let picture: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
        let into = picture.clone();
        headless.world_mut().spawn(Readback::texture(target.clone())).observe(move |read: On<ReadbackComplete>| {
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(read.data.clone());
        });
        let ring = Ring::create(Layout { width: size.0, height: size.1, stride: stride(size.0), slots: SLOTS })?;
        Ok(Panel {
            headless,
            target,
            picture,
            size,
            ring,
            buffers: 1,
            free: vec![true; usize::from(SLOTS)],
            seq: 0,
            orbit: Orbit::default(),
            drag: None,
            venue_dir,
        })
    }

    fn buffers(&self) -> ToStudio {
        let layout = self.ring.layout();
        ToStudio::Buffers { id: self.buffers, name: self.ring.name().to_owned(), width: layout.width, height: layout.height, stride: layout.stride, slots: layout.slots }
    }

    /// Draw, and say each frame, until Studio closes the socket.
    fn run(&mut self, said: &Receiver<Heard>, to_studio: &mut UnixStream) -> anyhow::Result<()> {
        let mut last = Instant::now();
        loop {
            // What Studio said since the last frame; when there's nothing
            // to draw into (or it's too soon), waiting for it.
            let free = self.free.iter().any(|f| *f);
            let wait = if free { FRAME.saturating_sub(last.elapsed()) } else { WAIT };
            match said.recv_timeout(wait) {
                Ok(Heard::Said(message)) => {
                    self.take(message, to_studio)?;
                    while let Ok(heard) = said.try_recv() {
                        match heard {
                            Heard::Said(message) => self.take(message, to_studio)?,
                            Heard::Gone => return Ok(()),
                        }
                    }
                }
                Ok(Heard::Gone) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !self.free.iter().any(|f| *f) || last.elapsed() < FRAME {
                continue;
            }
            last = Instant::now();
            self.headless.step();
            self.show(last, to_studio)?;
        }
    }

    /// The newest picture into a free slot, and said.
    fn show(&mut self, began: Instant, to_studio: &mut UnixStream) -> anyhow::Result<()> {
        let Some(pixels) = self.picture.lock().unwrap_or_else(PoisonError::into_inner).take() else { return Ok(()) };
        let Some(slot) = self.free.iter().position(|f| *f) else { return Ok(()) };
        let Some(into) = self.ring.slot_mut(u8::try_from(slot)?) else { return Ok(()) };
        // A picture read back before a resize is the old size: skipped.
        if pixels.len() != into.len() {
            return Ok(());
        }
        into.copy_from_slice(&pixels);
        self.free[slot] = false;
        self.seq += 1;
        let render_us = u32::try_from(began.elapsed().as_micros()).unwrap_or(u32::MAX);
        send(to_studio, &ToStudio::Frame { buffers: self.buffers, slot: u8::try_from(slot)?, seq: self.seq, render_us })?;
        Ok(())
    }

    fn take(&mut self, message: ToViewer, to_studio: &mut UnixStream) -> anyhow::Result<()> {
        match message {
            ToViewer::Size { width, height } => {
                let size = (width.clamp(16, 8192), height.clamp(16, 8192));
                if size != self.size {
                    self.resize(size)?;
                    send(to_studio, &self.buffers())?;
                }
            }
            ToViewer::Release { buffers, slot } => {
                if buffers == self.buffers
                    && let Some(free) = self.free.get_mut(usize::from(slot))
                {
                    *free = true;
                }
            }
            ToViewer::Pointer { phase, x, y, button, shift } => self.pointer(phase, (x, y), button, shift),
            ToViewer::Wheel { dy, shift } => {
                self.orbit = self.current().map_or(self.orbit, |state| Orbit::from_state(&state));
                if shift {
                    self.orbit.pan(0.0, dy);
                } else {
                    self.orbit.zoom(dy);
                }
                self.put(self.orbit.state());
            }
            ToViewer::Key { key, down, save } => {
                if down {
                    self.key(&key, save);
                }
            }
        }
        Ok(())
    }

    /// A new size: the render target resized and a new ring for it (every
    /// slot of the old one is gone with it).
    fn resize(&mut self, size: (u32, u32)) -> anyhow::Result<()> {
        if let Some(mut image) = self.headless.world_mut().resource_mut::<Assets<Image>>().get_mut(&self.target) {
            image.resize(Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 });
        }
        self.ring = Ring::create(Layout { width: size.0, height: size.1, stride: stride(size.0), slots: SLOTS })?;
        self.size = size;
        self.buffers += 1;
        self.free = vec![true; usize::from(SLOTS)];
        *self.picture.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    /// Where the main view is now.
    fn current(&mut self) -> Option<CameraState> {
        self.headless.world_mut().get_resource::<ActiveCamera>().and_then(ActiveCamera::wide_state)
    }

    fn put(&mut self, state: CameraState) {
        if let Some(mut active) = self.headless.world_mut().get_resource_mut::<ActiveCamera>() {
            active.set_wide_free(state);
        }
    }

    #[expect(clippy::arithmetic_side_effects, reason = "pointer deltas are f32 and cannot panic")]
    fn pointer(&mut self, phase: Phase, (x, y): (f32, f32), button: Button, shift: bool) {
        match phase {
            Phase::Down => {
                // Right-drag, or Shift-drag, moves; a plain drag turns.
                self.drag = Some((x, y, button != Button::Primary || shift));
                self.orbit = self.current().map_or(self.orbit, |state| Orbit::from_state(&state));
            }
            Phase::Move => {
                if let Some((px, py, pan)) = self.drag {
                    let (dx, dy) = (x - px, y - py);
                    if pan {
                        self.orbit.pan(dx, dy);
                    } else {
                        self.orbit.turn(dx, dy);
                    }
                    self.drag = Some((x, y, pan));
                    self.put(self.orbit.state());
                }
            }
            Phase::Up => self.drag = None,
        }
    }

    /// The number keys cut the view to the room's presets; with Alt, Ctrl
    /// or the platform key, the view is saved on that number, in the
    /// room's `cameras.json`.
    fn key(&mut self, key: &str, save: bool) {
        let digit = key.len() == 1 && key.chars().all(|c| c.is_ascii_digit());
        if !digit {
            return;
        }
        if save {
            if let Some(state) = self.current() {
                self.save_view(key, &state);
            }
        } else if let Some(target) = CameraTarget::parse(key)
            && let Some(mut active) = self.headless.world_mut().get_resource_mut::<ActiveCamera>()
        {
            let _ = active.set_wide(&target);
        }
    }

    fn save_view(&mut self, digit: &str, state: &CameraState) {
        let Ok(slot) = digit.parse::<u8>() else { return };
        let venue_dir = self.venue_dir.clone();
        let Some(mut active) = self.headless.world_mut().get_resource_mut::<ActiveCamera>() else { return };
        let name = format!("View {digit}");
        let mut preset = CameraPreset::new(&name, state.eye.to_array(), state.look.to_array(), state.fov_deg);
        "saved from Studio's panel".clone_into(&mut preset.about);
        active.cameras.store(preset);
        active.cameras.set_slot(slot, &name);
        match active.cameras.save(&venue_dir) {
            Ok(()) => tracing::info!(camera.slot = slot, camera.name = %name, "stage-viz: view saved"),
            Err(error) => tracing::warn!(%error, "stage-viz: the view was not written to the room"),
        }
    }
}
