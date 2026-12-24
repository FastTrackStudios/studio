//! `arrangement-raw`: the arrangement and nothing else. The golden session's
//! lanes (`timeline_view::lanes_for`) painted by the canvas's own painter
//! (`arrangement_canvas::Painter`) into a winit window through anyrender's
//! vello renderer: no Dioxus, no Blitz, no page. The golden bench's script
//! moves the camera one step for each frame the screen presents (scroll,
//! zoom, the rows' zoom, deep zoom, fast pans back and forth) while the
//! playhead runs; each phase's frames, and where their time went (the
//! painter, vello's encode-render-present), are printed at the end.
//!
//! ```text
//! arrangement-raw [--once]     # --once: the script, then close
//! FTS_PRESENT=immediate arrangement-raw   # no vsync: how fast it could go
//! ```

use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use anyrender::{PaintScene as _, WindowRenderer as _};
use arrangement_canvas::{Camera, Lanes, Painter};
use kurbo::Affine;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// The committed peaks of the golden session's played files, read once
/// each (the contract's fake store, answering from the fixture, as the
/// showcase does).
fn golden_peaks() -> media::PeakStoreRef {
    use std::{collections::HashMap, sync::Mutex};
    let held: Mutex<HashMap<String, Option<Arc<media::MediaPeaks>>>> = Mutex::default();
    let store = media::FakePeakStore::new();
    store.on_peaks(move |id| {
        let mut held = held.lock().ok()?;
        held.entry(id.0.clone()).or_insert_with(|| golden_session::peaks(&id.0)).clone()
    });
    Arc::new(store)
}

/// One phase of the script: its name, frames, and the camera on frame `n`
/// from the camera as the phase began.
struct Phase {
    name: &'static str,
    frames: u32,
    step: fn(n: u32, start: &Camera, lanes: &Lanes) -> Camera,
}

fn zoomed(camera: &Camera, factor: f64) -> Camera {
    // About the middle of the view, as a zoom about the pointer there.
    let middle = camera.scroll + camera.width / 2.0 / camera.zoom;
    let zoom = (camera.zoom * factor).clamp(0.5, 20_000.0);
    Camera {
        zoom,
        scroll: (middle - camera.width / 2.0 / zoom).max(0.0),
        ..*camera
    }
}

fn panned(n: u32) -> f64 {
    let (turn, px) = (8u32, 300.0);
    let into = f64::from(n % turn + 1);
    if (n / turn).is_multiple_of(2) {
        into * px
    } else {
        (f64::from(turn) - into) * px
    }
}

/// The furthest the rows scroll down.
fn deepest(s: &Camera, l: &Lanes) -> f64 {
    (l.height() * s.rows - s.height + l.top).max(0.0)
}

/// Where the song ends, seconds.
fn song_end(l: &Lanes) -> f64 {
    l.runs.iter().map(|run| run.shown.start + run.shown.length).fold(0.0, f64::max)
}

/// Bands of rows a screen tall, top to bottom, and the song's length a
/// screen wide at `zoom`: how many of each, to see every item.
fn bands(s: &Camera, l: &Lanes, zoom: f64) -> (u32, u32) {
    let down = (deepest(s, l) / (s.height - l.top).max(1.0)).ceil() as u32 + 1;
    let across = (song_end(l) * zoom / s.width.max(1.0)).ceil() as u32;
    (down, across.max(1))
}

/// Band `n` of a sweep at `zoom` over `frames` frames: every band of rows
/// panned across the whole song, `frames / bands` frames a band.
fn swept(n: u32, frames: u32, s: &Camera, l: &Lanes, zoom: f64) -> Camera {
    let (down, _) = bands(s, l, zoom);
    let each = (frames / down).max(1);
    let (band, into) = (n / each, n % each);
    let top = (f64::from(band) * (s.height - l.top)).min(deepest(s, l));
    let across = (song_end(l) - s.width / zoom).max(0.0);
    Camera {
        zoom,
        top,
        scroll: across * f64::from(into) / f64::from(each.max(2) - 1),
        rows: 1.0,
        ..*s
    }
}

fn phases() -> Vec<Phase> {
    vec![
        Phase {
            name: "playing",
            frames: 240,
            step: |_, s, _| *s,
        },
        Phase {
            name: "scroll down",
            frames: 120,
            step: |n, s, l| Camera {
                top: (s.top + 40.0 * f64::from(n + 1)).min(deepest(s, l)),
                ..*s
            },
        },
        Phase {
            name: "scroll up",
            frames: 120,
            step: |n, s, _| Camera {
                top: (s.top - 40.0 * f64::from(n + 1)).max(0.0),
                ..*s
            },
        },
        Phase {
            name: "scroll across",
            frames: 120,
            step: |n, s, _| Camera {
                scroll: s.scroll + 30.0 * f64::from(n + 1) / s.zoom,
                ..*s
            },
        },
        Phase {
            name: "zoom in",
            frames: 60,
            step: |n, s, _| zoomed(s, 1.06f64.powi(n as i32 + 1)),
        },
        Phase {
            name: "zoom out",
            frames: 60,
            step: |n, s, _| zoomed(s, 1.06f64.powi(-(n as i32 + 1))),
        },
        Phase {
            name: "rows zoom",
            frames: 80,
            step: |n, s, _| Camera {
                rows: (s.rows
                    * if n < 40 {
                        1.02f64.powi(n as i32 + 1)
                    } else {
                        1.02f64.powi(80 - n as i32 - 1)
                    })
                .clamp(0.25, 8.0),
                ..*s
            },
        },
        Phase {
            name: "zoom out to the song",
            frames: 40,
            step: |n, s, _| zoomed(s, 0.9f64.powi(n as i32 + 1)),
        },
        Phase {
            name: "zoom in deep",
            frames: 90,
            step: |n, s, _| zoomed(s, 1.1f64.powi(n as i32 + 1)),
        },
        Phase {
            name: "scroll across deep",
            frames: 120,
            step: |n, s, _| Camera {
                scroll: s.scroll + 30.0 * f64::from(n + 1) / s.zoom,
                ..*s
            },
        },
        Phase {
            name: "zoom out from deep",
            frames: 70,
            step: |n, s, _| zoomed(s, 1.1f64.powi(-(n as i32 + 1))),
        },
        Phase {
            name: "pan fast",
            frames: 240,
            step: |n, s, _| Camera {
                scroll: (s.scroll + panned(n) / s.zoom).max(0.0),
                ..*s
            },
        },
        Phase {
            name: "zoom in further",
            frames: 20,
            step: |n, s, _| zoomed(s, 1.15f64.powi(n as i32 + 1)),
        },
        Phase {
            name: "pan fast deep",
            frames: 240,
            step: |n, s, _| Camera {
                scroll: (s.scroll + panned(n) / s.zoom).max(0.0),
                ..*s
            },
        },
        // The whole session: every row and every item drawn at least once.
        Phase {
            name: "whole height down",
            frames: 300,
            step: |n, s, l| Camera {
                zoom: 40.0,
                scroll: 0.0,
                rows: 1.0,
                top: deepest(&Camera { rows: 1.0, ..*s }, l) * f64::from(n) / 299.0,
                ..*s
            },
        },
        Phase {
            name: "whole height up",
            frames: 150,
            step: |n, s, l| Camera {
                zoom: 40.0,
                scroll: 0.0,
                rows: 1.0,
                top: deepest(&Camera { rows: 1.0, ..*s }, l) * (1.0 - f64::from(n) / 149.0),
                ..*s
            },
        },
        Phase {
            name: "sweep every row band",
            frames: 540,
            step: |n, s, l| swept(n, 540, s, l, 40.0),
        },
        // At ten times the zoom, a jump a frame to another place in the
        // song and the rows: nothing there drawn yet.
        Phase {
            name: "jump around deep",
            frames: 240,
            step: |n, s, l| {
                let (across, down) = (12u32, bands(s, l, 400.0).0.max(1));
                let (a, d) = ((n * 7) % across, (n * 5) % down);
                let top = (f64::from(d) * (s.height - l.top)).min(deepest(&Camera { rows: 1.0, ..*s }, l));
                Camera {
                    zoom: 400.0,
                    rows: 1.0,
                    top,
                    scroll: (song_end(l) - s.width / 400.0).max(0.0) * f64::from(a) / f64::from(across - 1),
                    ..*s
                }
            },
        },
        Phase {
            name: "zoom in at the bottom",
            frames: 60,
            step: |n, s, l| {
                zoomed(
                    &Camera {
                        zoom: 40.0,
                        rows: 1.0,
                        top: deepest(&Camera { rows: 1.0, ..*s }, l),
                        scroll: song_end(l) / 2.0,
                        ..*s
                    },
                    1.06f64.powi(n as i32 + 1),
                )
            },
        },
        Phase {
            name: "zoom out at the bottom",
            frames: 60,
            step: |n, s, _| zoomed(s, 1.06f64.powi(-(n as i32 + 1))),
        },
        Phase {
            name: "rows zoom at the bottom",
            frames: 80,
            step: |n, s, l| Camera {
                rows: (if n < 40 {
                    1.02f64.powi(n as i32 + 1)
                } else {
                    1.02f64.powi(80 - n as i32 - 1)
                })
                .clamp(0.25, 8.0),
                top: deepest(&Camera { rows: 1.0, ..*s }, l),
                ..*s
            },
        },
    ]
}

/// One presented frame: since the last (ms), the painter (ms), vello (ms),
/// and the painter's sections (grounds and grid, take lanes, items, heads,
/// ruler and bands).
/// A frame: since the last, painting, vello (ms), the painter's sections,
/// pages placed, pages left for later, the zoom, vello's encoding of the
/// scene (ms, the CPU's part of vello's).
type Timed = (f64, f64, f64, [f32; 5], usize, usize, f64, f64, (usize, usize, usize, usize));

struct App {
    window: Option<Arc<Window>>,
    /// The window's (taken while a frame renders into it).
    renderer: Option<anyrender_vello::VelloWindowRenderer>,
    painter: Painter,
    lanes: Rc<Lanes>,
    camera: Camera,
    phases: Vec<Phase>,
    phase: usize,
    frame: u32,
    start: Camera,
    last: Option<Instant>,
    began: Instant,
    /// Frames to wait before the script (the first fits made).
    wait: u32,
    done: Vec<(&'static str, Vec<Timed>)>,
    finished: bool,
    once: bool,
    /// The camera the last frame drew: whether this one moves.
    drawn: Option<Camera>,
    /// `--free`: no script; the view moved by hand ([`Free`]).
    free: Option<Free>,
}

/// The view moved by hand (`--free`): where the pointer is (window pixels),
/// a middle-button pan's last point, the keys held, whether it plays and
/// from where, and the frames since the title was last set.
#[derive(Default)]
struct Free {
    pointer: (f64, f64),
    panning: Option<(f64, f64)>,
    keys: winit::keyboard::ModifiersState,
    playing: Option<(Instant, f64)>,
    at: f64,
    frames: (u32, Option<Instant>),
}

impl App {
    fn frame(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let size = window.inner_size();
        let scale = window.scale_factor();
        let Some(mut renderer) = self.renderer.take() else { return };
        self.frame_into(
            (f64::from(size.width) / scale, f64::from(size.height) / scale),
            scale,
            &mut |scene| {
                let mut encoded = 0.0;
                renderer.render(|painter| {
                    let encoding = Instant::now();
                    painter.append_scene(scene, Affine::IDENTITY);
                    encoded = encoding.elapsed().as_secs_f64() * 1e3;
                });
                encoded
            },
        );
        self.renderer = Some(renderer);
        // By hand: the frames a second in the title, twice a second.
        if let Some(free) = &mut self.free {
            let now = Instant::now();
            free.frames.0 += 1;
            let since = *free.frames.1.get_or_insert(now);
            if now.duration_since(since).as_secs_f64() >= 0.5 {
                let fps = f64::from(free.frames.0) / now.duration_since(since).as_secs_f64();
                window.set_title(&format!(
                    "Arrangement (raw): {fps:.0} fps, {:.1} px/s, {} rows",
                    self.camera.zoom,
                    self.lanes.rows.len()
                ));
                free.frames = (0, Some(now));
            }
        }
    }

    /// One frame of the script at `size` (logical pixels), `scale` device
    /// pixels a logical one: its step taken, painted, and rendered by
    /// `render` (which says how long encoding took, ms); timed.
    fn frame_into(&mut self, (width, height): (f64, f64), scale: f64, render: &mut dyn FnMut(anyrender::Scene) -> f64) {
        let now = Instant::now();
        let since = self.last.replace(now).map(|last| now.duration_since(last).as_secs_f64() * 1e3);
        // The script's step.
        let base = Camera {
            width: (width - self.lanes.panel).max(0.0),
            height,
            ..self.camera
        };
        // `--free` or ARRANGEMENT_RAW_HOLD=1: the view as it's moved (or held).
        if self.free.is_some() || std::env::var_os("ARRANGEMENT_RAW_HOLD").is_some() {
            self.camera = base;
        } else if self.wait > 0 {
            self.wait -= 1;
            self.camera = base;
        } else if let Some(phase) = self.phases.get(self.phase) {
            if self.frame == 0 {
                self.start = base;
                self.done.push((phase.name, Vec::new()));
            }
            self.camera = Camera {
                width: base.width,
                height: base.height,
                ..(phase.step)(self.frame, &self.start, &self.lanes)
            };
            self.frame += 1;
            if self.frame > phase.frames {
                (self.phase, self.frame) = (self.phase + 1, 0);
            }
        } else if !self.finished {
            self.finish();
        }
        // The playhead, a second a second from the song's start (by hand:
        // where it was stopped, or moving while it plays).
        let play = match &self.free {
            Some(free) => Some((
                free.playing
                    .map_or(free.at, |(from, at)| at + now.duration_since(from).as_secs_f64()),
                if free.playing.is_some() { 90.0 } else { 0.0 },
            )),
            None => Some((now.duration_since(self.began).as_secs_f64(), 90.0)),
        };
        let painting = Instant::now();
        let mut scene = anyrender::Scene::new();
        // Moving since the last frame: the painter keeps to its time and
        // finishes on later frames (as the window's canvas does).
        let moved = self.drawn.is_none_or(|drawn| {
            (drawn.scroll, drawn.zoom, drawn.top, drawn.rows) != (self.camera.scroll, self.camera.zoom, self.camera.top, self.camera.rows)
        });
        self.drawn = Some(self.camera);
        self.painter.set_hurry(moved);
        // ARRANGEMENT_RAW_EMPTY=1: a frame of one rectangle (what vello costs
        // with next to nothing to draw).
        let drawn = if std::env::var_os("ARRANGEMENT_RAW_EMPTY").is_some() {
            use anyrender::PaintScene as _;
            scene.fill(
                peniko::Fill::NonZero,
                Affine::IDENTITY,
                peniko::Color::from_rgb8(30, 30, 34),
                None,
                &kurbo::Rect::new(0.0, 0.0, 100.0, 100.0),
            );
            arrangement_canvas::Painted::default()
        } else {
            self.painter.paint(&self.lanes, &self.camera, play, scale, &mut scene)
        };
        let painted = painting.elapsed().as_secs_f64() * 1e3;
        let rendering = Instant::now();
        let encoded = render(scene);
        let rendered = rendering.elapsed().as_secs_f64() * 1e3;
        if self.frame > 1
            && let (Some(since), Some((_, times))) = (since, self.done.last_mut())
        {
            times.push((
                since,
                painted,
                rendered,
                drawn.sections,
                drawn.placed,
                drawn.pending,
                self.camera.zoom,
                encoded,
                (drawn.fitted, drawn.recorded, drawn.instanced.0, drawn.instanced.1),
            ));
        }
    }

    fn finish(&mut self) {
        use std::fmt::Write as _;
        self.finished = true;
        eprintln!("arrangement-raw: the item pages\n{}", self.painter.census());
        // Every frame, with ARRANGEMENT_RAW_FRAMES=<file.tsv>.
        if let Ok(path) = std::env::var("ARRANGEMENT_RAW_FRAMES") {
            let lines: Vec<String> = self
                .done
                .iter()
                .flat_map(|(name, times)| {
                    times.iter().enumerate().map(move |(n, t)| {
                        format!(
                            "{name}\t{n}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{:.3}\t{:.3}\t{}\t{}\t{}\t{}",
                            t.0, t.1, t.2, t.4, t.5, t.6, t.7, t.8.0, t.8.1, t.8.2, t.8.3
                        )
                    })
                })
                .collect();
            if let Err(why) = std::fs::write(&path, lines.join("\n")) {
                eprintln!("arrangement-raw: {path}: {why}");
            }
        }
        let mut out = String::new();
        let _ = writeln!(
            out,
            "arrangement-raw: the golden session's arrangement alone on this screen (240 fps: 4.17 ms)\n"
        );
        let _ = writeln!(
            out,
            "| phase | frames | fps | mean ms | p99 ms | worst ms | over 4.17 ms | painter mean ms | painter p99 ms | vello mean ms | vello p99 ms | grounds+grid | take lanes | items | heads | ruler+bands |"
        );
        let _ = writeln!(
            out,
            "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
        );
        let p99 = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v.get(((v.len() as f64 - 1.0) * 0.99).round() as usize).copied().unwrap_or(0.0)
        };
        for (name, times) in &self.done {
            let n = times.len().max(1) as f64;
            let total: f64 = times.iter().map(|t| t.0).sum();
            let worst = times.iter().map(|t| t.0).fold(0.0, f64::max);
            let over = times.iter().filter(|t| t.0 > 1000.0 / 240.0).count();
            let mean = |f: fn(&Timed) -> f64| times.iter().map(f).sum::<f64>() / n;
            let section = |i: usize| times.iter().map(|t| f64::from(t.3[i])).sum::<f64>() / n;
            let _ = writeln!(
                out,
                "| {name} | {} | {:.0} | {:.2} | {:.2} | {worst:.2} | {over} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} |",
                times.len(),
                1000.0 * n / total.max(f64::EPSILON),
                total / n,
                p99(times.iter().map(|t| t.0).collect()),
                mean(|t| t.1),
                p99(times.iter().map(|t| t.1).collect()),
                mean(|t| t.2),
                p99(times.iter().map(|t| t.2).collect()),
                section(0),
                section(1),
                section(2),
                section(3),
                section(4)
            );
        }
        println!("{out}");
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // A stable app id, so a window rule can place it (fullscreen on the main display).
        #[cfg(target_os = "linux")]
        let attributes = {
            use winit::platform::wayland::WindowAttributesExtWayland as _;
            // ARRANGEMENT_RAW_APP_ID: another id, so the rule doesn't place it (a check's screenshot).
            let id = std::env::var("ARRANGEMENT_RAW_APP_ID").unwrap_or_else(|_| "studio-arrangement-raw".to_owned());
            Window::default_attributes().with_name(id.clone(), id)
        };
        #[cfg(not(target_os = "linux"))]
        let attributes = Window::default_attributes();
        let attributes = attributes.with_title("Arrangement (raw)").with_maximized(true);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(why) => {
                eprintln!("arrangement-raw: no window: {why}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        self.renderer
            .as_mut()
            .expect("the window's renderer")
            .resume(window.clone(), size.width, size.height, || {});
        self.renderer.as_mut().expect("the window's renderer").complete_resume();
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_size(size.width, size.height);
                }
            }
            WindowEvent::ModifiersChanged(keys) => {
                if let Some(free) = &mut self.free {
                    free.keys = keys.state();
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.moved((position.x, position.y)),
            WindowEvent::MouseInput {
                state,
                button: winit::event::MouseButton::Middle,
                ..
            } => {
                if let Some(free) = &mut self.free {
                    free.panning = (state == winit::event::ElementState::Pressed).then_some(free.pointer);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    winit::event::MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * 60.0, f64::from(y) * 60.0),
                    winit::event::MouseScrollDelta::PixelDelta(at) => (at.x, at.y),
                };
                self.wheel((x, y));
            }
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        logical_key,
                        state: winit::event::ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => self.key(&logical_key),
            WindowEvent::RedrawRequested => {
                self.frame();
                if self.finished && self.once {
                    event_loop.exit();
                } else if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }
}

impl App {
    /// The scale of the window (device pixels a logical one).
    fn scale(&self) -> f64 {
        self.window.as_ref().map_or(1.0, |window| window.scale_factor())
    }

    /// The deepest the rows scroll, at the view's height.
    fn deepest_now(&self) -> f64 {
        deepest(&self.camera, &self.lanes)
    }

    /// The pointer moved (window pixels): a middle-button drag pans.
    fn moved(&mut self, at: (f64, f64)) {
        let scale = self.scale();
        let Some(free) = &mut self.free else { return };
        free.pointer = at;
        // Only while the middle button is held (its press set `panning`).
        if let Some(last) = free.panning {
            free.panning = Some(at);
            let (dx, dy) = ((at.0 - last.0) / scale, (at.1 - last.1) / scale);
            let zoom = self.camera.zoom.max(f64::EPSILON);
            self.camera.scroll = (self.camera.scroll - dx / zoom).max(0.0);
            self.camera.top = (self.camera.top - dy).clamp(0.0, deepest(&self.camera, &self.lanes));
        }
    }

    /// The wheel turned (pixels): rows down; with Shift, across; with Ctrl,
    /// zoomed about the pointer; with Alt, the rows' zoom.
    fn wheel(&mut self, (x, y): (f64, f64)) {
        let scale = self.scale();
        let Some(free) = &self.free else { return };
        let (keys, pointer) = (free.keys, free.pointer);
        let zoom = self.camera.zoom.max(f64::EPSILON);
        if keys.control_key() {
            let factor = 1.0015f64.powf(y);
            let lanes_x = (pointer.0 / scale - self.lanes.panel).max(0.0);
            let at = self.camera.scroll + lanes_x / zoom;
            let zoom = (zoom * factor).clamp(0.5, 20_000.0);
            self.camera.zoom = zoom;
            self.camera.scroll = (at - lanes_x / zoom).max(0.0);
        } else if keys.alt_key() {
            self.camera.rows = (self.camera.rows * 1.0015f64.powf(y)).clamp(0.25, 8.0);
            self.camera.top = self.camera.top.min(self.deepest_now());
        } else if keys.shift_key() {
            let across = if x.abs() > 0.0 { x } else { y };
            self.camera.scroll = (self.camera.scroll - across / zoom).max(0.0);
        } else {
            self.camera.scroll = (self.camera.scroll - x / zoom).max(0.0);
            self.camera.top = (self.camera.top - y).clamp(0.0, self.deepest_now());
        }
    }

    /// A key: Space plays or stops; Home goes to the song's start.
    fn key(&mut self, key: &winit::keyboard::Key) {
        use winit::keyboard::{Key, NamedKey};
        let Some(free) = &mut self.free else { return };
        match key {
            Key::Named(NamedKey::Space) => {
                free.playing = match free.playing.take() {
                    Some((from, at)) => {
                        free.at = at + from.elapsed().as_secs_f64();
                        None
                    }
                    None => Some((Instant::now(), free.at)),
                };
            }
            Key::Named(NamedKey::Home) => {
                (free.at, self.camera.scroll) = (0.0, 0.0);
                free.playing = free.playing.map(|_| (Instant::now(), 0.0));
            }
            _ => {}
        }
    }
}

/// `project` with an edit group over its drum tracks and hits at the beats.
fn with_fake_hits(project: &project::ProjectState) -> project::ProjectState {
    use editing::{ClassLabel, EditGroup, EditGroupId, Event, EventId, Flag, GroupTrack, Origin, Preset};
    use midi_editor_view_model::drum_families::{LaneRole, kit_role};
    let mut project = project.clone();
    let mut group = EditGroup::new(EditGroupId(900), "Fake hits", Preset::plain());
    for track in project.tracks.all() {
        let mut folders = Vec::new();
        let mut at = track.parent;
        while let Some(parent) = at.and_then(|id| project.tracks.get(id)) {
            folders.push(parent.name.as_str());
            at = parent.parent;
        }
        let class = match kit_role(&track.name, &folders) {
            LaneRole::Kick => "Kick",
            LaneRole::Snare => "Snare",
            LaneRole::Toms | LaneRole::Other => continue,
        };
        if project.items.on(track.id).next().is_some() {
            group.tracks.push(GroupTrack::new(track.id, [ClassLabel::new(class)]));
        }
    }
    let beat = 60.0 / 160.0;
    let mut events = Vec::new();
    for n in 0..1600u32 {
        let at = f64::from(n) * beat / 2.0;
        let (class, ghost) = match n % 8 {
            0 | 4 => ("Kick", false),
            2 | 6 => ("Snare", false),
            5 => ("Snare", true),
            _ => continue,
        };
        let mut flags = std::collections::BTreeSet::new();
        if ghost {
            flags.insert(Flag::Ghost);
        }
        events.push(Event {
            id: EventId::new(format!("{class}@{n}")),
            class: ClassLabel::new(class),
            at,
            take: Default::default(),
            peak_db: -6.0,
            confidence: 1.0,
            heard: Default::default(),
            flags,
            origin: if n.is_multiple_of(32) { Origin::Manual } else { Origin::Auto },
            found_at: None,
            note: String::new(),
            ride: None,
            placed: None,
            velocity: None,
        });
    }
    group.events = events;
    project.editing = editing::Editing::from_groups([group]);
    project
}

fn main() {
    let _telemetry = telemetry::setup::init("arrangement-raw");
    let once = std::env::args().any(|arg| arg == "--once");
    let building = Instant::now();
    let project = golden_session::project();
    let look = theme::look::Look::fts();
    let peaks = golden_peaks();
    // ARRANGEMENT_RAW_SHUT=Drums,Bass: those folders shut (their items drawn as folder items).
    // ARRANGEMENT_RAW_LANES=In,Out: those tracks' take lanes shown (every track by those names).
    let named = |var: &str| -> Vec<track::TrackId> {
        std::env::var(var)
            .map(|names| {
                names
                    .split(',')
                    .flat_map(|name| {
                        project
                            .tracks
                            .all()
                            .iter()
                            .filter(|track| track.name == name.trim())
                            .map(|track| track.id)
                            .collect::<Vec<_>>()
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (shut, with_lanes) = (named("ARRANGEMENT_RAW_SHUT"), named("ARRANGEMENT_RAW_LANES"));
    // ARRANGEMENT_RAW_FAKE_HITS=1: an edit group over the kit's drum tracks
    // with a kick on beats 1 and 3, a snare on 2 and 4 and a ghost between,
    // through the song (the golden session has none detected).
    let project = if std::env::var_os("ARRANGEMENT_RAW_FAKE_HITS").is_some() {
        Arc::new(with_fake_hits(&project))
    } else {
        project
    };
    let lanes = Rc::new(timeline_view::lanes_for(&project, &look, &peaks, true, (&shut, &with_lanes)));
    let tall = arrangement_canvas::Plan::of(&lanes, 1.0).height();
    let song = lanes.runs.iter().map(|run| run.shown.start + run.shown.length).fold(0.0, f64::max);
    eprintln!(
        "arrangement-raw: {} rows ({tall:.0} px tall), {} items, {} runs, {song:.0} s long; built in {:.0} ms",
        lanes.rows.len(),
        lanes.items.len(),
        lanes.runs.len(),
        building.elapsed().as_secs_f64() * 1e3
    );
    let camera = Camera {
        scroll: 0.0,
        zoom: 40.0,
        top: 0.0,
        width: 1.0,
        height: 1.0,
        rows: 1.0,
    };
    let instanced = Rc::new(std::cell::RefCell::new(arrangement_canvas::Instanced::new()));
    // Under the lanes, the theme's arrangement ground (as Studio paints it).
    let ground = ::theme::pages::paint_of(look.arrange.ground);
    let mut renderer =
        anyrender_vello::VelloWindowRenderer::with_options(anyrender_vello::VelloRendererOptions::default().base_color(ground));
    {
        // The items over vello's drawing, each frame.
        let instanced = instanced.clone();
        renderer.set_post_pass(Some(Box::new(move |device, queue, target, format, size| {
            instanced.borrow_mut().render(device, queue, target, format, size)
        })));
    }
    let mut app = App {
        window: None,
        renderer: Some(renderer),
        painter: {
            let mut painter = Painter::new();
            // ARRANGEMENT_RAW_MODE=chunks: rows recorded in chunks and drawn
            // by vello (the way before); else items drawn instanced on the GPU.
            if std::env::var("ARRANGEMENT_RAW_MODE").as_deref() == Ok("chunks") {
                painter.set_chunked(true);
            } else {
                painter.draw_instanced(instanced.clone());
                // Pages fitted on threads of their own (ARRANGEMENT_RAW_FITS=inline: here, within the frame).
                if std::env::var("ARRANGEMENT_RAW_FITS").as_deref() != Ok("inline") {
                    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(2).max(1));
                    painter.fit_on(arrangement_canvas::Fitters::new(threads));
                }
            }
            painter
        },
        lanes,
        camera,
        phases: phases(),
        phase: 0,
        frame: 0,
        start: camera,
        last: None,
        began: Instant::now(),
        wait: 120,
        done: Vec::new(),
        finished: false,
        once,
        drawn: None,
        free: std::env::args().any(|arg| arg == "--free").then(Free::default),
    };
    // `--offscreen`: the script drawn off screen on the GPU (no window, no
    // presenting, nothing read back; each frame waited for until the GPU
    // has finished it): the same frames as on the screen, whatever the
    // screen shows, at ARRANGEMENT_RAW_SIZE (5120x1440).
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--offscreen") {
        let (width, height) = std::env::var("ARRANGEMENT_RAW_SIZE")
            .ok()
            .and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
            .unwrap_or((5120u32, 1440u32));
        let mut renderer = <anyrender_vello::VelloImageRenderer as anyrender::ImageRenderer>::new(width, height);
        // From the arrangement's ground, as Studio paints it under the lanes.
        renderer.set_base_color(ground);
        {
            let instanced = instanced.clone();
            renderer.set_post_pass(Some(Box::new(move |device, queue, target, format, size| {
                instanced.borrow_mut().render(device, queue, target, format, size)
            })));
        }
        while !app.finished {
            app.frame_into((f64::from(width), f64::from(height)), 1.0, &mut |scene| {
                let mut encoded = 0.0;
                renderer.render_unread(|painter| {
                    let encoding = Instant::now();
                    painter.append_scene(scene, Affine::IDENTITY);
                    encoded = encoding.elapsed().as_secs_f64() * 1e3;
                });
                encoded
            });
        }
        return;
    }
    // `--shot <file.rgba>`: one frame drawn off screen (no window, nothing
    // on the screen), at ARRANGEMENT_RAW_SIZE (5120x1440) and
    // ARRANGEMENT_RAW_AT ("scroll,zoom,top,rows"), written as raw RGBA.
    if let Some(to) = args.iter().position(|arg| arg == "--shot").and_then(|i| args.get(i + 1)) {
        let (width, height) = std::env::var("ARRANGEMENT_RAW_SIZE")
            .ok()
            .and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
            .unwrap_or((5120u32, 1440u32));
        let at: Vec<f64> = std::env::var("ARRANGEMENT_RAW_AT")
            .map(|at| at.split(',').filter_map(|n| n.trim().parse().ok()).collect())
            .unwrap_or_default();
        let camera = Camera {
            scroll: at.first().copied().unwrap_or(0.0),
            zoom: at.get(1).copied().unwrap_or(40.0),
            top: at.get(2).copied().unwrap_or(0.0),
            rows: at.get(3).copied().unwrap_or(1.0),
            width: f64::from(width) - app.lanes.panel,
            height: f64::from(height),
        };
        let mut renderer = <anyrender_vello::VelloImageRenderer as anyrender::ImageRenderer>::new(width, height);
        // From the arrangement's ground, as Studio paints it under the lanes.
        renderer.set_base_color(ground);
        {
            let instanced = instanced.clone();
            renderer.set_post_pass(Some(Box::new(move |device, queue, target, format, size| {
                instanced.borrow_mut().render(device, queue, target, format, size)
            })));
        }
        let mut pixels = Vec::new();
        // Drawn until nothing's left for a later frame (fits, waveforms).
        for _ in 0..400 {
            let mut scene = anyrender::Scene::new();
            let drawn = app.painter.paint(&app.lanes, &camera, None, 1.0, &mut scene);
            anyrender::ImageRenderer::render_to_vec(&mut renderer, |painter| painter.append_scene(scene, Affine::IDENTITY), &mut pixels);
            if drawn.pending == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Err(why) = std::fs::write(to, &pixels) {
            eprintln!("arrangement-raw: {to}: {why}");
            std::process::exit(1);
        }
        eprintln!("arrangement-raw: {width}x{height} RGBA written to {to}");
        return;
    }
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(why) => {
            eprintln!("arrangement-raw: no event loop: {why}");
            std::process::exit(1);
        }
    };
    if let Err(why) = event_loop.run_app(&mut app) {
        eprintln!("arrangement-raw: {why}");
    }
}
