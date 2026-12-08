//! The 3D stage as a pane of Studio's window: `stage-viz` in a process of
//! its own, an architect process view (`architect-process-view`;
//! `features/lighting/WIRING.md`, "The 3D stage in Studio's window").
//!
//! The pane is a panel kind like any other (`3d stage`), so screensets
//! and the window rules place it, and undocking it is popping it out. Its
//! program is started for the pane (one session per pane, by its id), on
//! the session's paired venue; another venue restarts it on that one. Its
//! frames are drawn by a Blitz widget that imports each one on the device
//! of the window painting it (`host::Importer`, per device: a pane in a
//! second window never draws a texture of the first's device). Its
//! pointer, wheel and keys go to the program, which moves its camera.
//!
//! The lights reach it as sACN on a loopback port picked free for this
//! Studio, every patched universe of the venue routed there from the
//! engine's DMX output while a pane shows the stage (`Hub::route_stage`).
//!
//! Until its first frame, and once it has stopped, the pane draws the 2D
//! stage under a line saying why, with Restart.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use architect_process_view::host::{self, Importer, Program, Session, Status};
use architect_process_view::{Button, ViewInput};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;

use crate::screen::Screen;

/// The environment variable naming the viewer's program, over the
/// `stage-viz` beside Studio's own.
pub const PROGRAM_ENV: &str = "STUDIO_STAGE_VIZ";

/// The viewer's program: `$STUDIO_STAGE_VIZ`, else `stage-viz` beside this
/// program (where `cargo build` and the packages put it).
#[must_use]
pub fn program_path() -> PathBuf {
    std::env::var_os(PROGRAM_ENV).map(PathBuf::from).unwrap_or_else(|| {
        std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("stage-viz"))).unwrap_or_else(|| PathBuf::from("stage-viz"))
    })
}

/// The loopback port this Studio's viewers hear sACN on: picked free once
/// (bound to port 0, the port the system gave read and let go).
#[must_use]
pub fn sacn_port() -> u16 {
    // layout:allow(static) one port a Studio process picks for its viewers' sACN
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| std::net::UdpSocket::bind(("127.0.0.1", 0)).and_then(|socket| socket.local_addr()).map_or(15_568, |addr| addr.port()))
}

/// What a session's stage shows: its paired venue's folder and the
/// universes its patch uses, resolved as the engine resolves it.
#[must_use]
pub fn wanted(project: &project::ProjectState) -> Option<(PathBuf, Vec<u16>)> {
    let venue = show_import::pairing::venue(project)?;
    let mut universes: Vec<u16> = venue.patch.fixtures().flat_map(|fixture| fixture.addresses.iter().map(|address| address.universe)).collect();
    universes.sort_unstable();
    universes.dedup();
    Some((venue.dir.clone(), universes))
}

/// The viewer's program for `venue`, lit on `port`.
#[must_use]
pub fn program(venue: &std::path::Path, universes: &[u16], port: u16) -> Program {
    let most = universes.iter().max().copied().unwrap_or(1).max(1);
    Program::new(program_path())
        .args(["--process-view".to_owned(), "--venue".to_owned(), venue.display().to_string(), "--sacn-port".to_owned(), port.to_string(), "--max-universe".to_owned(), most.to_string()])
        // Another venue is another program: the session starts it again.
        .stamp(venue.display().to_string())
}

/// The viewer's session: one per Studio, whichever panes show it. A pane
/// remounted (the window resized or made fullscreen, the layout rebuilt,
/// the pane moved) finds the same program running; another venue, or
/// Restart, starts that one again (the old process is killed first).
pub const KEY: &str = "stage 3d";

/// Start the 3D stage's viewer again, as the pane's Restart button does
/// (`workspace.restart_stage_3d`).
///
/// # Errors
///
/// No 3D stage has been shown in this Studio.
pub fn restart() -> Result<(), String> {
    let session = host::find(KEY).ok_or_else(|| "no 3D stage is running in this Studio: show the 3D stage first".to_owned())?;
    session.restart();
    tracing::info!(viewer.key = KEY, "the 3D stage: restarted");
    Ok(())
}

/// How long the viewer outlives the last pane showing it: a pane moving
/// (unmounted, then mounted again) keeps it; a pane closed stops it.
pub const LINGER: Duration = Duration::from_secs(3);

/// Panes showing the stage now, in this process.
// layout:allow(static) how many of this process's panes show its one viewer
static SHOWN: AtomicUsize = AtomicUsize::new(0);

/// Once per process: the thread that stops the viewer once no pane has
/// shown it for [`LINGER`].
fn reaper() {
    // layout:allow(static) the one reaper thread a Studio process starts
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("stage viewer reaper".into()).spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                for key in host::reap(LINGER, |_| true) {
                    tracing::info!(viewer.key = %key, "the 3D stage: no pane shows it, stopped");
                }
            }
        });
    });
}

/// The 3D stage pane, `instance` the dock's id for it.
///
/// A song switch gives the window a new copy of the project, empty until
/// it has synced: for a moment no venue is paired. The pane keeps the last
/// venue it showed through that (the viewer, its picture and the widget's
/// element stay as they are), so a switch changes the lights and nothing
/// else; only a session that has never shown a venue says none is paired.
#[component]
pub fn StagePane(instance: String) -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let last = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(PathBuf, Vec<u16>)>)));
    let now = wanted(&project);
    if now.is_some() && *last.borrow() != now {
        last.borrow_mut().clone_from(&now);
    }
    let shown = last.borrow().clone();
    match shown {
        Some((venue, universes)) => rsx! { StageLive { instance, venue, universes } },
        None => rsx! {
            div { "data-stage-3d": "unpaired", style: "width:100%; height:100%; display:flex; flex-direction:column;",
                div { style: "padding:6px 10px; font-size:12px; opacity:0.75;", "No venue paired with this session: the 3D stage shows a venue (pair one with patch_import.import_venue)." }
                div { style: "flex:1; min-height:0;", crate::screen::StagePanel {} }
            }
        },
    }
}

/// The pane on `venue`: every hook called on every render, and the
/// widget's element always in the same place (its attribute hands the
/// widget over once: an element made again would be blank).
#[component]
fn StageLive(instance: String, venue: PathBuf, universes: Vec<u16>) -> Element {
    let screen: Screen = use_context();
    let port = sacn_port();
    let session = host::session(KEY, &program(&venue, &universes, port));
    if let Some(hub) = &screen.platform.hub {
        hub.borrow_mut().route_stage(&instance, Some((port, universes.clone())));
    }
    use_hook(|| {
        reaper();
        SHOWN.fetch_add(1, Ordering::SeqCst);
        host::unpark(KEY);
    });
    let dropped = (screen.platform.hub.clone(), instance.clone());
    use_drop(move || {
        if let Some(hub) = &dropped.0 {
            hub.borrow_mut().route_stage(&dropped.1, None);
        }
        if SHOWN.fetch_sub(1, Ordering::SeqCst) == 1 {
            host::park(KEY);
        }
    });
    // What the pane says follows the viewer: read again four times a
    // second, a render only when it changed.
    let mut seen = use_signal(|| (0_u64, String::new()));
    let watched = session.clone();
    use_future(move || {
        let watched = watched.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(250)).await;
                let snapshot = watched.snapshot();
                let now = (u64::from(snapshot.frames > 0), format!("{:?}", snapshot.status));
                if *seen.peek() != now {
                    seen.set(now);
                }
            }
        }
    });
    let _ = seen();
    let widget = use_hook({
        let session = session.clone();
        move || CustomWidgetAttr::new(PaneWidget::new(session))
    });
    let snapshot = session.snapshot();
    let showing = matches!(snapshot.status, Status::Running) && snapshot.frames > 0;
    let said = match &snapshot.status {
        Status::Starting => format!("Starting the 3D stage on {}…", name_of(&venue)),
        Status::Running if snapshot.frames == 0 => format!("Starting the 3D stage on {}…", name_of(&venue)),
        Status::Running => String::new(),
        Status::Stopped(why) => format!("The 3D stage stopped: {why}"),
    };
    let stopped = matches!(snapshot.status, Status::Stopped(_));
    let input = session.clone();
    let send = move |what: ViewInput| input.input(what);
    let (down, moved, up, wheel, keys) = (send.clone(), send.clone(), send.clone(), send.clone(), send);
    let restart = session.clone();
    rsx! {
        div {
            "data-stage-3d": if showing { "frames" } else { "waiting" },
            tabindex: "0",
            style: "width:100%; height:100%; position:relative; outline:none;",
            onmousedown: move |event: MouseEvent| {
                let at = event.element_coordinates();
                down(ViewInput::PointerDown { x: at.x as f32, y: at.y as f32, button: button(&event), mods: mods(&event.modifiers()) });
            },
            onmousemove: move |event: MouseEvent| {
                let at = event.element_coordinates();
                moved(ViewInput::PointerMove { x: at.x as f32, y: at.y as f32, mods: mods(&event.modifiers()) });
            },
            onmouseup: move |event: MouseEvent| {
                let at = event.element_coordinates();
                up(ViewInput::PointerUp { x: at.x as f32, y: at.y as f32, button: button(&event), mods: mods(&event.modifiers()) });
            },
            onwheel: move |event: WheelEvent| {
                let delta = event.delta().strip_units();
                let at = event.element_coordinates();
                wheel(ViewInput::Wheel { dx: delta.x as f32, dy: delta.y as f32, x: at.x as f32, y: at.y as f32, mods: mods(&event.modifiers()) });
            },
            onkeydown: move |event: KeyboardEvent| {
                keys(ViewInput::Key { key: event.key().to_string(), down: true, modifiers: mods(&event.modifiers()) });
            },
            object { "data": widget.clone(), style: "position:absolute; inset:0; width:100%; height:100%; display:block;" }
            if !showing {
                div { style: "position:absolute; inset:0; display:flex; flex-direction:column;",
                    div { style: "padding:6px 10px; font-size:12px; display:flex; gap:10px; align-items:center;",
                        span { "data-stage-3d-status": "{said}", "{said}" }
                        if stopped {
                            button { onclick: move |_| restart.restart(), "Restart" }
                        }
                    }
                    div { style: "flex:1; min-height:0;", crate::screen::StagePanel {} }
                }
            }
        }
    }
}

fn name_of(venue: &std::path::Path) -> String {
    venue.file_name().map_or_else(|| venue.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn button(event: &MouseEvent) -> Button {
    use dioxus::html::input_data::MouseButton;
    match event.trigger_button() {
        Some(MouseButton::Secondary) => Button::Secondary,
        Some(MouseButton::Auxiliary) => Button::Middle,
        _ => Button::Primary,
    }
}

fn mods(modifiers: &Modifiers) -> Vec<&'static str> {
    let mut held = Vec::new();
    if modifiers.contains(Modifiers::SHIFT) {
        held.push("Shift");
    }
    if modifiers.contains(Modifiers::ALT) {
        held.push("Alt");
    }
    if modifiers.contains(Modifiers::CONTROL) {
        held.push("Ctrl");
    }
    if modifiers.contains(Modifiers::META) {
        held.push("Mod");
    }
    held
}

/// The pane's frames: each imported on the device of the window painting
/// it, registered with that window's renderer once per texture, drawn
/// filling the pane.
/// The viewer's frames on this (the UI) thread: one importer per viewer,
/// shared by every widget that shows it, in any window, for as long as the
/// viewer lives. A pane rebuilt (a song switch, a relayout, a move) gets a
/// new widget but paints through the same importer: no new hello, no
/// frames left with a widget that's gone, no slot it held never given
/// back. Its imports are per device (the importer's own), so two windows
/// each draw textures of their own device.
pub fn shared_importer(session: &Arc<Session>) -> std::rc::Rc<std::cell::RefCell<Importer>> {
    thread_local! {
        static SHARED: std::cell::RefCell<Option<(Arc<Session>, std::rc::Rc<std::cell::RefCell<Importer>>)>> = const { std::cell::RefCell::new(None) };
    }
    SHARED.with(|shared| {
        let mut shared = shared.borrow_mut();
        match &*shared {
            Some((was, importer)) if Arc::ptr_eq(was, session) => importer.clone(),
            _ => {
                let importer = std::rc::Rc::new(std::cell::RefCell::new(Importer::new(session.clone())));
                *shared = Some((session.clone(), importer.clone()));
                importer
            }
        }
    })
}

struct PaneWidget {
    importer: std::rc::Rc<std::cell::RefCell<Importer>>,
    /// The window's device, queue and adapter, from its renderer.
    gpu: Option<(wgpu::Device, wgpu::Queue, architect_process_view::wire::Adapter)>,
    /// Each texture the renderer holds for us, and its id.
    registered: Vec<(wgpu::Texture, anyrender::ResourceId)>,
}

impl PaneWidget {
    fn new(session: Arc<Session>) -> PaneWidget {
        PaneWidget { importer: shared_importer(&session), gpu: None, registered: Vec::new() }
    }
}

impl blitz_dom::Widget for PaneWidget {
    fn can_create_surfaces(&mut self, render_ctx: &mut dyn anyrender::RenderContext) {
        if let Some(ctx) = render_ctx.renderer_specific_context()
            && let Ok(handle) = ctx.downcast::<wgpu_context::DeviceHandle>()
        {
            let adapter = architect_process_view::gpu::adapter_info(&handle.adapter);
            self.gpu = Some((handle.device.clone(), handle.queue.clone(), adapter));
        }
    }

    // The device's imports stay with the shared importer: a widget made
    // again on the same window (a rebuilt pane) paints from them as they
    // are.
    fn destroy_surfaces(&mut self) {
        self.gpu = None;
        self.registered.clear();
    }

    fn requires_redraw(&self) -> bool {
        self.importer.try_borrow().is_ok_and(|importer| importer.wants_paint())
    }

    fn needs_redraw(&self) -> bool {
        self.requires_redraw()
    }

    fn paint(&mut self, ctx: &mut dyn anyrender::RenderContext, _styles: &blitz_dom::node::ComputedStyles, width: u32, height: u32, scale: f64) -> anyrender::Scene {
        use anyrender::PaintScene as _;
        let mut scene = anyrender::Scene::new();
        // A widget attached once the window's renderer is up may never be
        // told it can make surfaces: its device from the paint's context.
        if self.gpu.is_none() {
            self.can_create_surfaces(ctx);
        }
        let Some((device, queue, adapter)) = &self.gpu else { return scene };
        // At most the device's largest texture each way (a Retina pane can
        // be over the 2048 the window's device allows, and a frame that
        // size never imports): asked for smaller, drawn stretched below.
        let (asked_width, asked_height, asked_scale) = within(width, height, scale, device.limits().max_texture_dimension_2d, STAGE_PIXELS);
        let Some(frame) = self.importer.borrow_mut().paint(device, queue, adapter, (asked_width, asked_height, asked_scale)) else { return scene };
        let id = match self.registered.iter().find(|(texture, _)| *texture == frame.texture) {
            Some((_, id)) => *id,
            None => {
                // A new set of buffers: what the renderer held for the old
                // ones goes back.
                if self.registered.len() >= 8 {
                    for (_, id) in self.registered.drain(..) {
                        ctx.unregister_resource(id);
                    }
                }
                let Ok(id) = ctx.try_register_custom_resource(Box::new(frame.texture.clone())) else { return scene };
                self.registered.push((frame.texture.clone(), id));
                id
            }
        };
        // The frame stretched over the whole pane (the scene's CSS pixels),
        // whatever size it came at: a smaller one asked for above, or the
        // last one while a resize is under way.
        // The widget's scene is in device pixels (Blitz paints it unscaled:
        // drawn in CSS pixels it covered a quarter of a Retina pane).
        let (w, h) = (f64::from(width), f64::from(height));
        let brush = kurbo::Affine::scale_non_uniform(w / f64::from(frame.width.max(1)), h / f64::from(frame.height.max(1)));
        scene.fill(
            peniko::Fill::NonZero,
            kurbo::Affine::IDENTITY,
            anyrender::Paint::Resource(peniko::ImageBrush { image: id, sampler: peniko::ImageSampler::default() }),
            Some(brush),
            &kurbo::Rect::new(0.0, 0.0, w, h),
        );
        scene
    }
}

/// The most pixels the stage renders a frame at (a 1280 by 1250 pane):
/// a Retina pane has four times as many, and rendering them all took the
/// window to 17 frames a second. Bigger panes get a smaller frame, stretched.
const STAGE_PIXELS: u32 = 1_600_000;

/// `width` by `height` physical pixels at `scale`, shrunk (keeping its
/// shape, and the scale with it) to at most `largest` each way and
/// `pixels` in all.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixel counts and a display's scale")]
fn within(width: u32, height: u32, scale: f64, largest: u32, pixels: u32) -> (u32, u32, f32) {
    let each_way = f64::from(width.max(height)) / f64::from(largest.max(1));
    let in_all = (f64::from(width) * f64::from(height) / f64::from(pixels.max(1))).sqrt();
    let over = each_way.max(in_all);
    if over <= 1.0 {
        return (width, height, scale as f32);
    }
    let shrink = |pixels: u32| ((f64::from(pixels) / over).floor() as u32).clamp(1, largest);
    (shrink(width), shrink(height), (scale / over) as f32)
}

#[cfg(test)]
mod within_tests {
    use super::within;

    #[test]
    fn a_pane_over_the_largest_texture_is_asked_for_smaller_keeping_its_shape() {
        assert_eq!(within(1280, 1240, 1.0, 2048, 1_600_000), (1280, 1240, 1.0));
        let (w, h, scale) = within(2100, 2200, 2.0, 2048, u32::MAX);
        assert_eq!((w, h), (1954, 2048));
        assert!((scale - 1.861_818_2).abs() < 1e-4);
        // A Retina pane: about 1.6 million pixels, its shape kept.
        let (w, h, _) = within(2000, 2200, 2.0, 8192, 1_600_000);
        assert!(u64::from(w) * u64::from(h) <= 1_600_000 && w.abs_diff(1206) <= 1 && h.abs_diff(1326) <= 1, "{w} x {h}");
    }
}
