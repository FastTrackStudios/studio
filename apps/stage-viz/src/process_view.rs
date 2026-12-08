//! `stage-viz --process-view`: the viewer as an architect process view, a
//! pane in Studio's window drawn by this process (`architect-process-view`;
//! `features/lighting/WIRING.md`, "The 3D stage in Studio's window").
//!
//! Studio starts it with its end of a socket pair in `ARCHITECT_VIEW_FD`
//! and says hello with the pane's size. From then on: the offscreen app a
//! still renders with ([`Headless`]) is stepped whenever the pane can take
//! a frame, its picture read back from the GPU and handed to the guest
//! ring as shared memory (`Ring::cpu`, `present_pixels`); a resize renders
//! at the pane's new size; the pane's pointer, wheel and keys become the
//! same [`CameraInput`]s the viewer's own window makes (`controls`). The
//! socket closing (Studio gone, or the pane closed) ends the process.
//!
//! The frames go by shared memory, one copy each way, which the process
//! view design allows ("or copy it into the shared frame"): Bevy renders on
//! its own device here. Exporting Bevy's target as an `IOSurface` or a
//! dma-buf (Bevy built on a device made for sharing, `RenderCreation::manual`)
//! is the next step; nothing in Studio changes for it.
//!
//! The lights arrive as sACN on `127.0.0.1:<--sacn-port>`, a port Studio
//! picked free and routes the engine's universes to.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use architect_process_view::guest::{self, Event, Ring};
use architect_process_view::sock::Socket;
use architect_process_view::{Button, ViewInput};
use bevy::asset::Assets;
use bevy::image::Image;
use bevy::prelude::{Handle, On};
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::render_resource::Extent3d;

use crate::DmxUniverses;
use crate::app::{Headless, VizConfig};
use crate::camera::ActiveCamera;
use crate::controls::{CameraInput, CameraInputs, DOUBLE_CLICK_SECS};
use crate::gdtf_geometry::GdtfLibrary;

/// Frames in the ring: one shown, one in flight, one being drawn.
const SLOTS: u8 = 3;

/// The fastest the viewer draws: a display's rate.
const FRAME: Duration = Duration::from_millis(16);

/// GPU copies are rows of a multiple of 256 bytes: the readback's.
const ROW_ALIGN: usize = 256;

/// Serve Studio's pane until it closes, lit by sACN on `sacn_port`.
///
/// # Errors
/// No socket in `ARCHITECT_VIEW_FD`, no hello, the loopback port taken,
/// or the ring couldn't be made.
pub fn serve(config: VizConfig, gdtf: Option<GdtfLibrary>, sacn_port: u16, max_universe: u16) -> anyhow::Result<()> {
    let socket =
        Socket::from_env().map_err(|why| anyhow::anyhow!("the pane's socket ({}): {why}", architect_process_view::sock::FD_ENV))?;
    let hello = guest::wait_for_hello(&socket)?;
    let udp = std::net::UdpSocket::bind(("127.0.0.1", sacn_port))?;
    let dmx = DmxUniverses::new();
    crate::dmx::spawn_sacn_on_socket(dmx.clone(), max_universe, udp);
    let mut ring = Ring::cpu(socket, &hello, SLOTS)?;
    let size = ring.size();
    let mut pane = Pane::start(config, dmx, gdtf, size);
    tracing::info!(sacn_port, width = size.0, height = size.1, "stage-viz: serving Studio's pane");
    pane.run(&mut ring)
}

/// The offscreen app and the pane's pointer.
struct Pane {
    headless: Headless,
    target: Handle<Image>,
    picture: Arc<Mutex<Option<Vec<u8>>>>,
    size: (u32, u32),
    pointer: PanePointer,
    packed: Vec<u8>,
}

impl Pane {
    fn start(config: VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, size: (u32, u32)) -> Pane {
        let mut headless = Headless::build(
            VizConfig {
                width: size.0,
                height: size.1,
                ..config
            },
            dmx,
            gdtf,
        );
        let target = headless.target_image();
        // The pane owns the keyboard: Studio sends the keys.
        if let Some(mut active) = headless.world_mut().get_resource_mut::<ActiveCamera>() {
            active.keys = false;
        }
        let picture: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
        let into = picture.clone();
        headless
            .world_mut()
            .spawn(Readback::texture(target.clone()))
            .observe(move |read: On<ReadbackComplete>| {
                *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(read.data.clone());
            });
        Pane {
            headless,
            target,
            picture,
            size,
            pointer: PanePointer::default(),
            packed: Vec::new(),
        }
    }

    fn run(&mut self, ring: &mut Ring) -> anyhow::Result<()> {
        let mut last = Instant::now();
        loop {
            let wait = if ring.ready() {
                FRAME.saturating_sub(last.elapsed())
            } else {
                Duration::from_millis(50)
            };
            let mut event = ring.wait(Some(wait))?;
            while let Some(happened) = event.take() {
                match happened {
                    Event::Closed => return Ok(()),
                    Event::Resized { width, height, .. } => self.resize((width, height)),
                    Event::Input { input, .. } => self.input(&input),
                    Event::Expose | Event::Theme(_) => {}
                }
                event = ring.wait(Some(Duration::ZERO))?;
            }
            if !ring.ready() || last.elapsed() < FRAME {
                continue;
            }
            last = Instant::now();
            self.headless.step();
            self.present(ring, last)?;
        }
    }

    /// The newest picture, its rows packed, as the next frame.
    fn present(&mut self, ring: &mut Ring, began: Instant) -> anyhow::Result<()> {
        let Some(pixels) = self.picture.lock().unwrap_or_else(PoisonError::into_inner).take() else {
            return Ok(());
        };
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let row = width * 4;
        let stride = row.div_ceil(ROW_ALIGN) * ROW_ALIGN;
        // A picture read back before a resize is the old size: skipped.
        if pixels.len() != stride * height || ring.size() != self.size {
            return Ok(());
        }
        self.packed.clear();
        for line in pixels.chunks_exact(stride) {
            self.packed.extend_from_slice(&line[..row]);
        }
        ring.present_pixels(&self.packed, began)?;
        Ok(())
    }

    fn resize(&mut self, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        if let Some(mut image) = self.headless.world_mut().resource_mut::<Assets<Image>>().get_mut(&self.target) {
            image.resize(Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            });
        }
        self.size = size;
        *self.picture.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The pane's input as the window's would be (`controls`).
    fn input(&mut self, input: &ViewInput) {
        let inputs = self.pointer.input(input, Instant::now());
        self.headless.world_mut().resource_mut::<CameraInputs>().0.extend(inputs);
    }
}

/// The pane's pointer between events: the button held and where, and the
/// last press, for a double-click.
#[derive(Debug, Default)]
pub struct PanePointer {
    drag: Option<(Button, f32, f32)>,
    last_press: Option<(Instant, f32, f32)>,
}

impl PanePointer {
    /// What one of the pane's input events does to the camera: the
    /// window's [`CameraInput`]s, at `now`.
    #[expect(clippy::arithmetic_side_effects, reason = "pointer deltas are f32")]
    pub fn input(&mut self, input: &ViewInput, now: Instant) -> Vec<CameraInput> {
        match input {
            ViewInput::PointerDown { x, y, button, .. } => {
                let mut out = Vec::new();
                if *button == Button::Primary {
                    if let Some((then, px, py)) = self.last_press
                        && now.duration_since(then).as_secs_f32() <= DOUBLE_CLICK_SECS
                        && (px - x).hypot(py - y) < 6.0
                    {
                        out.push(CameraInput::FocusAt { x: *x, y: *y });
                        self.last_press = None;
                    } else {
                        self.last_press = Some((now, *x, *y));
                    }
                }
                self.drag = Some((*button, *x, *y));
                out
            }
            ViewInput::PointerMove { x, y, mods } => {
                let Some((button, px, py)) = self.drag else { return Vec::new() };
                let (dx, dy) = (x - px, y - py);
                self.drag = Some((button, *x, *y));
                let pan = button != Button::Primary || mods.contains(&"Shift");
                vec![if pan {
                    CameraInput::Pan { dx, dy }
                } else {
                    CameraInput::Orbit { dx, dy }
                }]
            }
            ViewInput::PointerUp { .. } => {
                self.drag = None;
                Vec::new()
            }
            ViewInput::Wheel { dx, dy, mods, .. } => {
                // A pinch reaches a pane as a Ctrl-scroll; a mouse wheel
                // as whole notches straight up or down; a trackpad's two
                // fingers as anything else, which pans.
                let notch = *dx == 0.0 && dy.abs() >= 30.0 && dy.fract() == 0.0;
                vec![if mods.contains(&"Ctrl") || notch {
                    CameraInput::Dolly { dy: *dy }
                } else {
                    CameraInput::Pan { dx: -dx, dy: -dy }
                }]
            }
            ViewInput::Key {
                key,
                down: true,
                modifiers,
            } => {
                let command = modifiers.iter().any(|m| matches!(*m, "Mod" | "Ctrl" | "Alt"));
                let digit = key.len() == 1 && key.chars().all(|c| c.is_ascii_digit());
                match key.as_str() {
                    "Escape" => vec![CameraInput::Back],
                    "s" | "S" if command => vec![CameraInput::Save { slot: None }],
                    "f" | "F" if !command => vec![CameraInput::FollowCuts(None)],
                    _ if digit => {
                        let slot = key.parse::<u8>().unwrap_or(0);
                        vec![if command {
                            CameraInput::Save { slot: Some(slot) }
                        } else {
                            CameraInput::Preset { slot }
                        }]
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }
}
