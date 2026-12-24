//! The 3D stage as a pane of Studio's window: `visualizer-3d` in a process of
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
//! The lights reach it as sACN on a loopback port picked free for each
//! viewer (the wide stage's, the close-up's), every patched universe of the venue routed there from the
//! engine's DMX output while a pane shows the stage (`Hub::route_stage`).
//!
//! Until its first frame, and once it has stopped, the pane draws the 2D
//! stage under a line saying why, with Restart.

use std::path::PathBuf;
#[cfg(not(target_os = "ios"))]
use std::sync::Arc;
use std::sync::OnceLock;
#[cfg(not(target_os = "ios"))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[cfg(not(target_os = "ios"))]
use architect_process_view::host::{self, Importer, Program, Session, Status};
#[cfg(not(target_os = "ios"))]
use architect_process_view::{Button, ViewInput};
use dioxus::prelude::*;
#[cfg(not(target_os = "ios"))]
use dioxus_native_dom::CustomWidgetAttr;

use crate::screen::Screen;

/// The environment variable naming the viewer's program, over the
/// `visualizer-3d` beside Studio's own.
pub const PROGRAM_ENV: &str = "STUDIO_VISUALIZER_3D";

/// The viewer's program: `$STUDIO_VISUALIZER_3D`, else `visualizer-3d` beside this
/// program (where `cargo build` and the packages put it).
#[must_use]
pub fn program_path() -> PathBuf {
    std::env::var_os(PROGRAM_ENV).map(PathBuf::from).unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("visualizer-3d")))
            .unwrap_or_else(|| PathBuf::from("visualizer-3d"))
    })
}

/// The loopback port viewer `key`'s program hears sACN on (and binds):
/// one of its own, so the wide stage and the fixture tester's close-up run
/// side by side. Picked free once per viewer (bound to port 0, the port
/// the system gave read and let go), never one another viewer has.
#[must_use]
pub fn sacn_port(key: &str) -> u16 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    // layout:allow(static) the port each of a Studio process's viewers hears its sACN on
    static PORTS: OnceLock<Mutex<HashMap<String, u16>>> = OnceLock::new();
    let mut ports = PORTS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(port) = ports.get(key) {
        return *port;
    }
    // Held while the next is picked, so the system can't give one twice.
    let mut held = Vec::new();
    let port = loop {
        let Ok(socket) = std::net::UdpSocket::bind(("127.0.0.1", 0)) else {
            break FALLBACK_PORT + ports.len() as u16;
        };
        let Ok(port) = socket.local_addr().map(|addr| addr.port()) else {
            break FALLBACK_PORT + ports.len() as u16;
        };
        if !ports.values().any(|taken| *taken == port) {
            break port;
        }
        held.push(socket);
    };
    drop(held);
    ports.insert(key.to_owned(), port);
    port
}

/// The first port viewers hear on when the system gives none.
const FALLBACK_PORT: u16 = 15_568;

/// What a session's stage shows: [`launcher_home::venue_of`].
#[must_use]
pub fn wanted(project: &project::ProjectState) -> Option<(PathBuf, Vec<u16>)> {
    launcher_home::venue_of(project)
}

/// A venue by name: [`launcher_home::venue_named`].
#[must_use]
pub fn venue_named(name: &str) -> Option<(PathBuf, Vec<u16>)> {
    launcher_home::venue_named(name)
}

/// The venue Realtime lights: the rehearsal room's.
pub const REALTIME_VENUE: &str = "room138-cbu";

#[cfg(not(target_os = "ios"))]
/// The viewer's program for `venue`, lit on `port`.
#[must_use]
pub fn program(venue: &std::path::Path, universes: &[u16], port: u16) -> Program {
    close_program(venue, universes, port, None)
}

#[cfg(not(target_os = "ios"))]
/// The viewer's program for `venue`, lit on `port`, its camera at
/// `close_up` (eye and the point looked at, metres) when given: the
/// fixture tester's view of one fixture.
#[must_use]
pub fn close_program(venue: &std::path::Path, universes: &[u16], port: u16, close_up: Option<([f32; 3], [f32; 3])>) -> Program {
    let most = universes.iter().max().copied().unwrap_or(1).max(1);
    let mut args = vec![
        "--process-view".to_owned(),
        "--venue".to_owned(),
        venue.display().to_string(),
        "--sacn-port".to_owned(),
        port.to_string(),
        "--max-universe".to_owned(),
        most.to_string(),
    ];
    let point = |p: [f32; 3]| format!("{},{},{}", p[0], p[1], p[2]);
    if let Some((eye, look)) = close_up {
        args.extend([
            "--eye".to_owned(),
            point(eye),
            "--look".to_owned(),
            point(look),
            "--fov".to_owned(),
            CLOSE_FOV.to_string(),
        ]);
    }
    // Another venue (or another close-up) is another program: the session
    // starts it again.
    let stamp = match close_up {
        Some((eye, look)) => format!("{} {} {}", venue.display(), point(eye), point(look)),
        None => venue.display().to_string(),
    };
    Program::new(program_path()).args(args).stamp(stamp)
}

/// On a phone there's no viewer to restart: its stage runs in the app.
///
/// # Errors
///
/// Always.
#[cfg(target_os = "ios")]
pub fn restart() -> Result<(), String> {
    Err("the phone's 3D stage runs in the app: there's no viewer to restart".to_owned())
}

/// The keymap's context of a 3D stage pane (`stage.styx`): its camera's keys.
pub const STAGE: &str = "stage";

/// A camera action run by the 3D stage the keys were last pressed in.
///
/// # Errors
///
/// Always: the phone's stage has no camera keys.
#[cfg(target_os = "ios")]
pub fn camera(_viewer: &str, _action: lights::StageCameraAction) -> Result<(), String> {
    Err("the phone's 3D stage has no camera keys".to_owned())
}

#[cfg(not(target_os = "ios"))]
/// A camera action run by viewer `viewer` (the wide stage's, [`KEY`], or
/// the close-up's): sent to its program as a key named by the action's
/// JSON (`stage_3d::controls::action_of_key` reads it), as its key bound
/// in the `stage` context sends it.
///
/// # Errors
///
/// That viewer isn't running, or the slot is no number key's.
pub fn camera(viewer: &str, action: lights::StageCameraAction) -> Result<(), String> {
    if !action.is_valid() {
        return Err(format!("slots are the number keys, 0 to {}", lights::camera::LAST_SLOT));
    }
    let session = host::find(viewer).ok_or_else(|| "no 3D stage is showing in this Studio: show the 3D stage first".to_owned())?;
    let key = serde_json::to_string(&action).map_err(|why| why.to_string())?;
    session.input(ViewInput::Key {
        key,
        down: true,
        modifiers: Vec::new(),
    });
    Ok(())
}

/// The fixture tester's viewer: one of its own, so the stage's wide pane
/// and a close-up never restart each other.
pub const CLOSE_KEY: &str = "stage 3d close-up";

/// The close-up's field of view, degrees: one fixture and its beam.
pub const CLOSE_FOV: f32 = 40.0;

/// The viewer's session: one per Studio, whichever panes show it. A pane
/// remounted (the window resized or made fullscreen, the layout rebuilt,
/// the pane moved) finds the same program running; another venue, or
/// Restart, starts that one again (the old process is killed first).
pub const KEY: &str = "stage 3d";

#[cfg(not(target_os = "ios"))]
/// Start the 3D stage's viewer again, as the pane's Restart button does
/// (`workspace.restart_stage3d`).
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

#[cfg(not(target_os = "ios"))]
/// Panes showing the stage now, in this process.
// layout:allow(static) how many of this process's panes show its one viewer
static SHOWN: AtomicUsize = AtomicUsize::new(0);

#[cfg(not(target_os = "ios"))]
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

/// The pane on `venue`: the visualizer-3d program's (a desktop), or the stage
/// in this process (a phone, `phone::stage`); lit by the engine either way.
#[component]
pub fn StageLive(
    instance: String,
    venue: PathBuf,
    universes: Vec<u16>,
    #[props(default)] close_up: Option<([f32; 3], [f32; 3])>,
    /// BLIND: off the room's route, so the view keeps what it last drew.
    #[props(default)]
    blind: bool,
) -> Element {
    #[cfg(feature = "phone")]
    return rsx! { PhoneStage { instance, venue, universes, blind } };
    #[cfg(not(feature = "phone"))]
    rsx! { ViewerStage { instance, venue, universes, close_up, blind } }
}

/// A phone's pane: the stage in this process, routed to as the viewer is.
#[cfg(feature = "phone")]
#[component]
fn PhoneStage(instance: String, venue: PathBuf, universes: Vec<u16>, blind: bool) -> Element {
    let screen: Screen = use_context();
    let port = stage_feed_inprocess::port_or(sacn_port(KEY));
    // The feed's box: the window's width at 16:9, in the device's pixels.
    let shown = use_hook(|| {
        let (width, scale) = crate::phone::window_width();
        ((width * scale) as u32, (launcher_view::feed_height(width) * scale) as u32)
    });
    // Linked to a lights machine (`phone::link`): the stage plays the sACN
    // that machine sends, not this engine's.
    let linked = try_use_context::<crate::phone::link::LightsLink>().is_some_and(|link| (link.linked)());
    if let Some(hub) = &screen.platform.hub {
        hub.borrow_mut()
            .route_stage(&instance, (!blind && !linked).then(|| (port, universes.clone())));
    }
    let dropped = (screen.platform.hub.clone(), instance.clone());
    use_drop(move || {
        if let Some(hub) = &dropped.0 {
            hub.borrow_mut().route_stage(&dropped.1, None);
        }
    });
    rsx! { stage_feed_inprocess::StageFeed { venue, port, shown, blind } }
}

#[cfg(not(target_os = "ios"))]
/// The visualizer-3d program's pane on `venue`: every hook called on every
/// render, and the widget's element always in the same place (its
/// attribute hands the widget over once: an element made again would be
/// blank).
#[cfg_attr(feature = "phone", allow(dead_code, reason = "a phone draws the stage in this process"))]
#[component]
fn ViewerStage(instance: String, venue: PathBuf, universes: Vec<u16>, close_up: Option<([f32; 3], [f32; 3])>, blind: bool) -> Element {
    let screen: Screen = use_context();
    let close = close_up.is_some();
    let key = if close { CLOSE_KEY } else { KEY };
    let port = sacn_port(key);
    let session = host::session(key, &close_program(&venue, &universes, port, close_up));
    if let Some(hub) = &screen.platform.hub {
        hub.borrow_mut().route_stage(&instance, (!blind).then(|| (port, universes.clone())));
    }
    use_hook(move || {
        reaper();
        if !close {
            SHOWN.fetch_add(1, Ordering::SeqCst);
        }
        host::unpark(key);
    });
    let dropped = (screen.platform.hub.clone(), instance.clone());
    use_drop(move || {
        if let Some(hub) = &dropped.0 {
            hub.borrow_mut().route_stage(&dropped.1, None);
        }
        if close {
            host::park(CLOSE_KEY);
        } else if SHOWN.fetch_sub(1, Ordering::SeqCst) == 1 {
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
        Status::Running if snapshot.frames > 0 => "",
        Status::Starting | Status::Running => "Starting the 3D stage…",
        Status::Stopped(_) => "The 3D stage stopped",
    };
    // Why it stopped: a path and an error, too long for the picture.
    let why = match &snapshot.status {
        Status::Stopped(why) => why.clone(),
        _ => String::new(),
    };
    let stopped = matches!(snapshot.status, Status::Stopped(_));
    let input = session.clone();
    let send = move |what: ViewInput| input.input(what);
    let (down, moved, up, wheel) = (send.clone(), send.clone(), send.clone(), send);
    let keyed = screen.clone();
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
            // A key on its way to the window: the stage's bindings first,
            // run on this pane's viewer (`stage_camera.*`).
            onkeydown: move |_| {
                keyed.stage_keyed.set(key);
                keyed.key_in(key_bindings::Context::Custom(STAGE.to_owned()));
            },
            object { "data": widget.clone(), style: "position:absolute; inset:0; width:100%; height:100%; display:block;" }
            if !showing {
                div { style: "position:absolute; inset:0; display:flex; flex-direction:column;",
                    div { style: "flex:1; min-height:0;", crate::screen::StagePanel {} }
                }
                // In the middle: the pane's edges are where a page puts its
                // own keys (Ignition's LIVE).
                div { style: "position:absolute; inset:0; display:flex; align-items:center; justify-content:center; pointer-events:none;",
                    div { style: "display:flex; gap:12px; align-items:center; padding:4px 4px 4px 14px; min-height:44px; border-radius:8px; background:rgba(16,17,19,0.86); font-size:13px;",
                        span { "data-stage-3d-status": "{said}", "data-stage-3d-why": "{why}", style: "white-space:nowrap; padding-right:8px;", "{said}" }
                        if stopped {
                            button {
                                "data-stage-3d-restart": "",
                                style: "pointer-events:auto; min-height:44px; padding:0 14px; border:0; border-radius:6px; background:#2b2d31; color:inherit; font:inherit;",
                                onclick: move |_| restart.restart(),
                                "Restart"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(not(target_os = "ios"))]
fn button(event: &MouseEvent) -> Button {
    use dioxus::html::input_data::MouseButton;
    match event.trigger_button() {
        Some(MouseButton::Secondary) => Button::Secondary,
        Some(MouseButton::Auxiliary) => Button::Middle,
        _ => Button::Primary,
    }
}

#[cfg(not(target_os = "ios"))]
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

#[cfg(not(target_os = "ios"))]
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
    type Shared = (Arc<Session>, std::rc::Rc<std::cell::RefCell<Importer>>);
    thread_local! {
        static SHARED: std::cell::RefCell<Option<Shared>> = const { std::cell::RefCell::new(None) };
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

#[cfg(not(target_os = "ios"))]
struct PaneWidget {
    importer: std::rc::Rc<std::cell::RefCell<Importer>>,
    /// The window's device, queue and adapter, from its renderer.
    gpu: Option<(wgpu::Device, wgpu::Queue, architect_process_view::wire::Adapter)>,
    /// Each texture the renderer holds for us, and its id.
    registered: Vec<(wgpu::Texture, anyrender::ResourceId)>,
}

#[cfg(not(target_os = "ios"))]
impl PaneWidget {
    fn new(session: Arc<Session>) -> PaneWidget {
        PaneWidget {
            importer: shared_importer(&session),
            gpu: None,
            registered: Vec::new(),
        }
    }
}

#[cfg(not(target_os = "ios"))]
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

    fn paint(
        &mut self,
        ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        use anyrender::PaintScene as _;
        let mut scene = anyrender::Scene::new();
        // A widget attached once the window's renderer is up may never be
        // told it can make surfaces: its device from the paint's context.
        if self.gpu.is_none() {
            self.can_create_surfaces(ctx);
        }
        let Some((device, queue, adapter)) = &self.gpu else {
            return offscreen(&self.importer, width, height, scale);
        };
        // At most the device's largest texture each way (a Retina pane can
        // be over the 2048 the window's device allows, and a frame that
        // size never imports): asked for smaller, drawn stretched below.
        let (asked_width, asked_height, asked_scale) = within(width, height, scale, device.limits().max_texture_dimension_2d, STAGE_PIXELS);
        let Some(frame) = self
            .importer
            .borrow_mut()
            .paint(device, queue, adapter, (asked_width, asked_height, asked_scale))
        else {
            return scene;
        };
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
                let Ok(id) = ctx.try_register_custom_resource(Box::new(frame.texture.clone())) else {
                    return scene;
                };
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
            anyrender::Paint::Resource(peniko::ImageBrush {
                image: id,
                sampler: peniko::ImageSampler::default(),
            }),
            Some(brush),
            &kurbo::Rect::new(0.0, 0.0, w, h),
        );
        scene
    }
}

#[cfg(not(target_os = "ios"))]
/// The most pixels the stage renders a frame at (a 1280 by 1250 pane):
/// a Retina pane has four times as many, and rendering them all took the
/// window to 17 frames a second. Bigger panes get a smaller frame, stretched.
const STAGE_PIXELS: u32 = 1_600_000;

#[cfg(not(target_os = "ios"))]
/// `width` by `height` physical pixels at `scale`, shrunk (keeping its
/// shape, and the scale with it) to at most `largest` each way and
/// `pixels` in all.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixel counts and a display's scale"
)]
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

#[cfg(all(test, not(target_os = "ios")))]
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
        assert!(
            u64::from(w) * u64::from(h) <= 1_600_000 && w.abs_diff(1206) <= 1 && h.abs_diff(1326) <= 1,
            "{w} x {h}"
        );
    }
}

#[cfg(not(target_os = "ios"))]
/// A pane painted with no GPU (a window drawn from its state on the CPU,
/// `studio look` headless): the viewer's frames imported on a device of
/// this thread's own and read back, drawn as an image. Empty with no GPU
/// at all, or before the first frame.
fn offscreen(importer: &std::rc::Rc<std::cell::RefCell<Importer>>, width: u32, height: u32, scale: f64) -> anyrender::Scene {
    use anyrender::PaintScene as _;
    type Gpu = Option<(wgpu::Device, wgpu::Queue, architect_process_view::wire::Adapter)>;
    thread_local! {
        static GPU: std::cell::OnceCell<Gpu> = const { std::cell::OnceCell::new() };
    }
    let mut scene = anyrender::Scene::new();
    let pixels = GPU.with(|gpu| {
        let (device, queue, adapter) = gpu
            .get_or_init(|| {
                let instance = wgpu::Instance::default();
                let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
                let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
                Some((device, queue, architect_process_view::gpu::adapter_info(&adapter)))
            })
            .as_ref()?;
        #[expect(clippy::cast_possible_truncation, reason = "a display's scale")]
        let size = (width, height, scale as f32);
        // The first look at a viewer only says hello: wait for its first
        // frame (a shot is taken once, not watched as a window is).
        let until = std::time::Instant::now() + FIRST_FRAME;
        let frame = loop {
            let frame = importer.borrow_mut().paint(device, queue, adapter, size);
            let session = importer.borrow().session().snapshot();
            if frame.is_some() || session.frames > 0 || matches!(session.status, Status::Stopped(_)) || std::time::Instant::now() >= until {
                break frame;
            }
            std::thread::sleep(Duration::from_millis(30));
        }?;
        read_back(device, queue, &frame.texture, frame.width, frame.height).map(|rgba| (rgba, frame.width, frame.height))
    });
    let Some((rgba, w, h)) = pixels else { return scene };
    let image = peniko::ImageData {
        data: peniko::Blob::new(Arc::new(rgba)),
        format: peniko::ImageFormat::Rgba8,
        alpha_type: peniko::ImageAlphaType::Alpha,
        width: w,
        height: h,
    };
    let brush = peniko::ImageBrush::new(image);
    scene.fill(
        peniko::Fill::NonZero,
        kurbo::Affine::IDENTITY,
        anyrender::Paint::Image(brush.as_ref()),
        Some(kurbo::Affine::scale(1.0 / scale)),
        &kurbo::Rect::new(0.0, 0.0, f64::from(w) / scale, f64::from(h) / scale),
    );
    scene
}

#[cfg(not(target_os = "ios"))]
/// How long a pane drawn headless waits for its viewer's first frame.
const FIRST_FRAME: Duration = Duration::from_secs(8);

#[cfg(not(target_os = "ios"))]
/// `texture`'s RGBA8 pixels, rows packed.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, width: u32, height: u32) -> Option<Vec<u8>> {
    let row = width * 4;
    let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stage read back"),
        size: u64::from(padded * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    let mapped = slice.get_mapped_range().ok()?;
    let mut rgba = Vec::with_capacity((row * height) as usize);
    for line in mapped.chunks(padded as usize) {
        rgba.extend_from_slice(&line[..row as usize]);
    }
    Some(rgba)
}

#[cfg(all(test, not(target_os = "ios")))]
mod tests {
    use super::*;

    /// The wide stage and the fixture tester's close-up, both open: each
    /// viewer's program is told a port of its own, and both bind theirs at
    /// once, as `visualizer-3d --process-view` does (127.0.0.1, that port).
    #[test]
    fn the_wide_stage_and_the_close_up_each_hear_on_a_port_of_their_own_and_both_bind_it() {
        let (wide, close) = (sacn_port(KEY), sacn_port(CLOSE_KEY));
        assert_ne!(
            wide, close,
            "two viewers on one port: the second stops with 'Address already in use'"
        );
        assert_eq!(sacn_port(KEY), wide, "a viewer keeps its port");
        let port_of = |program: Program| {
            let args = program.args;
            args.iter()
                .position(|arg| arg == "--sacn-port")
                .and_then(|at| args.get(at + 1))
                .and_then(|port| port.parse::<u16>().ok())
        };
        let venue = std::path::Path::new("venue");
        assert_eq!(port_of(program(venue, &[1], wide)), Some(wide));
        assert_eq!(
            port_of(close_program(venue, &[1], close, Some(([0.0, 1.0, 2.0], [0.0, 0.0, 0.0])))),
            Some(close)
        );
        let both = (
            std::net::UdpSocket::bind(("127.0.0.1", wide)),
            std::net::UdpSocket::bind(("127.0.0.1", close)),
        );
        assert!(both.0.is_ok() && both.1.is_ok(), "both viewers bind at once: {both:?}");
    }
}
