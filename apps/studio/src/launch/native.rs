//! The window on screen: app-shell on dioxus-native (Blitz). The first
//! person's window is the main one; each further person's is an
//! app-shell pop-out, an OS window of its own, opened as the main one
//! mounts. Every window is `crate::screen::App` inside app-shell's
//! `AppShell` (its title bar and window buttons): the screen doesn't know
//! which shell hosts it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::hosted::Hosted;
use crate::own_windows::{Own, OwnPanels, WindowHost, placing::Desktop};
use crate::screen::{Platform, Screen};
use app_shell::{WindowId, ui::Windows};
use dioxus::prelude::*;
use dioxus_native::winit;
use dock_model::own_window::{Display, Opens, WindowPlace};

thread_local! {
    // layout:allow(static) the windows' platforms, handed from `main` to the roots app-shell builds (fn pointers take no arguments)
    static PLATFORMS: RefCell<Vec<Platform>> = const { RefCell::new(Vec::new()) };
    // layout:allow(static) each window's title, handed from `main` with the platforms
    static TITLES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    // layout:allow(static) whether the main window opens maximized, handed from `main`
    static MAXIMIZED: Cell<bool> = const { Cell::new(false) };
    // layout:allow(static) what happens at the main window's first frame (the splash closes), handed from `main`
    static FIRST_FRAME: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    // layout:allow(static) whether the system asks for less motion: asked once for all windows, which app-shell builds from fn pointers
    static LESS_MOTION: Rc<dyn Fn() -> bool> = Rc::new(studio_assembly::less_motion());
    // layout:allow(static) the panels' own windows, from the main window to the roots app-shell builds from fn pointers
    static PANELS: RefCell<Option<Rc<OwnPanels>>> = const { RefCell::new(None) };
    // layout:allow(static) the displays connected, as the event loop last said them (only it knows)
    static DISPLAYS: RefCell<Vec<Display>> = const { RefCell::new(Vec::new()) };
}

/// A pop-out's id for the `n`th person (from 0).
fn window_of(n: usize) -> WindowId {
    WindowId::new(format!("person-{n}"))
}

/// The windows of panels, as app-shell opens them.
struct Shell {
    windows: Windows,
    desktop: Desktop,
}

/// What places windows here.
fn desktop() -> Desktop {
    Desktop::of(&|name| std::env::var(name).ok())
}

/// A panel's window's id.
fn window_for(kind: &str) -> WindowId {
    WindowId::new(format!("{PANEL}{kind}"))
}

/// What the id of a panel's window begins with.
const PANEL: &str = "panel-";

impl WindowHost for Shell {
    fn open(&self, kind: &str, title: &str, opens: &Opens) {
        let (size, at) = match opens {
            Opens::At(place) => (place.size, global(place)),
            Opens::Sized(w, h) => ((*w, *h), None),
        };
        // With no place of its own it opens beside the main window's corner.
        let (x, y) = at.unwrap_or((96.0, 72.0));
        let bounds = app_shell::Rect {
            x,
            y,
            w: size.0,
            h: size.1,
        };
        self.windows.0.open(&window_for(kind), title, Some(bounds));
        if let Opens::At(place) = opens {
            self.desktop.place(title.to_owned(), place.clone());
        }
    }

    fn close(&self, kind: &str) {
        self.windows.0.close(&window_for(kind));
    }

    fn is_open(&self, kind: &str) -> bool {
        self.windows.0.is_open(&window_for(kind))
    }

    fn displays(&self) -> Vec<Display> {
        DISPLAYS.with(|displays| displays.borrow().clone())
    }
}

/// `place`'s corner among all the displays, for a system that lets a window
/// say it.
fn global(place: &WindowPlace) -> Option<(f32, f32)> {
    let (x, y) = place.at?;
    let (left, top) = DISPLAYS.with(|displays| {
        let displays = displays.borrow();
        displays
            .iter()
            .find(|display| display.name == place.display)
            .map(|display| display.corner)
    })?;
    Some((left + x, top + y))
}

/// A monitor as a display; none for one the system names nothing.
fn display_of(monitor: &winit::monitor::MonitorHandle) -> Option<Display> {
    let scale = monitor.scale_factor();
    let points = |pixels: f64| (pixels / scale) as f32;
    let size = monitor.current_video_mode()?.size();
    let corner = monitor.position().unwrap_or_default();
    Some(Display {
        name: monitor.name()?.into_owned(),
        size: (points(size.width.into()), points(size.height.into())),
        corner: (points(corner.x.into()), points(corner.y.into())),
    })
}

/// Where `window` stands, as far as it's told: Wayland tells it its display
/// and never its corner.
fn stands(window: &dyn winit::window::Window) -> Option<WindowPlace> {
    let display = display_of(&window.current_monitor()?)?;
    let scale = window.scale_factor();
    let points = |pixels: f64| (pixels / scale) as f32;
    let size = window.surface_size();
    let at = window.outer_position().ok().map(|corner| {
        (
            points(corner.x.into()) - display.corner.0,
            points(corner.y.into()) - display.corner.1,
        )
    });
    Some(WindowPlace {
        display: display.name,
        desktop: None,
        tiled: false,
        at,
        size: (points(size.width.into()), points(size.height.into())),
    })
}

/// A panel's own window: a window of the main one's person holding that
/// panel alone.
#[component]
fn PanelWindow(kind: String) -> Element {
    let window: Option<std::sync::Arc<dyn winit::window::Window>> = try_use_context();
    let made = use_hook(|| {
        let made = PANELS
            .with(|panels| panels.borrow().clone())
            .zip(platform(0))
            .ok_or_else(|| "The main window is gone.".to_owned());
        made.and_then(|(panels, main)| {
            let platform = panels.platform(&main, &kind)?;
            let watched = desktop().watch(crate::own_windows::title(&kind));
            let place = Box::new(move || match &watched {
                Some(watched) => watched.place(),
                None => window.as_deref().and_then(stands),
            });
            *Screen::of(&platform).own_windows.borrow_mut() = Some(Own::panel(panels, &kind, place));
            Ok(platform)
        })
    });
    match made {
        Ok(platform) => rsx! { Hosted { platform, title: crate::own_windows::title(&kind), window: window_for(&kind) } },
        Err(why) => rsx! { "{why}" },
    }
}

/// Open a window for each platform, titled as `titles` says (the OS
/// window's title: what the desktop places it by), and run until they're
/// closed. `maximized`: the main window fills the screen as it opens.
/// `first_frame` runs as the main window draws its first frame.
pub fn run(platforms: Vec<Platform>, titles: Vec<String>, maximized: bool, first_frame: Box<dyn FnOnce()>) {
    MAXIMIZED.with(|cell| cell.set(maximized));
    // A window that opens on Home opens titled as Home: the desktop's rules
    // place it as a normal window, not a session's full screen.
    let on_home = platforms
        .first()
        .is_some_and(|platform| platform.screenset == crate::launcher::LAUNCHER);
    // The menu bar's shortcuts are the main window's keymap's.
    let keys = crate::keys::bindings(platforms.first().and_then(|platform| platform.keymaps.as_deref()), None);
    PLATFORMS.with(|all| *all.borrow_mut() = platforms);
    FIRST_FRAME.with(|first| *first.borrow_mut() = Some(first_frame));
    let first = if on_home {
        crate::hosted::LAUNCHER_TITLE.to_owned()
    } else {
        titles.first().cloned().unwrap_or_else(|| "Studio".into())
    };
    TITLES.with(|all| *all.borrow_mut() = titles);
    let config = app_shell_native::Config {
        title: first,
        size: window_size(),
        app_id: Some(super::product().app_id().into()),
        // The main window paints itself to a file when asked (`shot
        // <path.png>`, app-shell's socket, this user's alone): what an
        // agent's look takes (`control.rs`). Named STUDIO_CONTROL, or for
        // this process.
        control: Some(shot_name()),
        // A Mac's own title bar, 28 pt, the lights where macOS puts them:
        // Logic's strip of tabs (`tab_strip`), the controls in a bar under it.
        top_bar: crate::tab_strip::STRIP_H,
        lights_left: crate::tab_strip::LIGHTS_LEFT,
        // The Mac's menu bar, its picks run by the main window (`menus`).
        menu: Some(crate::menus::bar(&keys)),
        on_close: Some(app_shell_native::CloseGuard(std::rc::Rc::new(may_close))),
        on_menu: Some(app_shell_native::MenuHandler(std::rc::Rc::new(crate::menus::picked))),
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(main_window, popout, config);
    // A compositor disconnect can skip every close event. Release the live
    // documents and their GPU buffers before wgpu loses its thread locals.
    crate::menus::clear_target();
    drop(PANELS.take());
    drop(PLATFORMS.take());
    drop(FIRST_FRAME.take());
}

/// Whether the main window may close; if so the engine is finished here,
/// with every window still there. A graphics driver can end the process as
/// it takes a window down (NVIDIA's does, for one closed earlier), and a
/// recording, a song with no folder yet or a plug-in's last change went with
/// it.
fn may_close() -> bool {
    finish_if(crate::menus::can_close(), super::finishing::finish)
}

fn finish_if(closing: bool, finish: impl FnOnce()) -> bool {
    if closing {
        finish();
    }
    closing
}

/// The window's size: `STUDIO_WINDOW_SIZE` (`402x874`, a phone's, for
/// `studio gallery --windowed`), else 1440 by 900.
pub(super) fn window_size() -> (f64, f64) {
    std::env::var("STUDIO_WINDOW_SIZE")
        .ok()
        .and_then(|size| {
            let (width, height) = size.split_once('x')?;
            Some((width.trim().parse().ok()?, height.trim().parse().ok()?))
        })
        .unwrap_or((1440.0, 900.0))
}

/// The main window's shot socket's name (app-shell's control).
fn shot_name() -> String {
    std::env::var("STUDIO_CONTROL").unwrap_or_else(|_| format!("studio-{}", std::process::id()))
}

/// Where the main window answers `shot <path.png>`.
pub fn shot_socket() -> std::path::PathBuf {
    app_shell_native::shot::socket_path(&shot_name())
}

fn platform(n: usize) -> Option<Platform> {
    PLATFORMS.with(|all| all.borrow().get(n).cloned())
}

fn main_window() -> Element {
    let Some(mut platform) = platform(0) else {
        return rsx! { "No one to open a window for." };
    };
    // The main window counts the frames it presents: each redraw winit
    // asks of it. (A pop-out's document has no winit handlers to ask with,
    // so a pop-out counts its ticks.)
    platform.presents = true;
    let screen = platform.screen.clone();
    crate::dialogs::use_dialogs();
    crate::insert_media::use_drops(screen.clone());
    let (studio, now_ms) = (platform.studio.clone(), platform.now_ms);
    let mut first = FirstFrames::default();
    // An effect panel's key held as the window loses the keyboard is let
    // go: it comes up in another window. (A pop-out isn't told, as above.)
    let mut focus = effect_panel::window::use_window_focus();
    use_less_motion();
    dioxus_native::use_window_event(move |event, event_loop| {
        see_displays(event, event_loop);
        if crate::closing::approved() {
            super::finishing::finish();
            event_loop.exit();
            return;
        }
        if let dioxus_native::winit::event::WindowEvent::Focused(has) = event {
            focus.set(effect_panel::window::WindowFocus(*has));
        }
        if matches!(event, dioxus_native::winit::event::WindowEvent::RedrawRequested) {
            first.drawn(now_ms(), || studio.borrow().project().tracks.len());
        }
        if matches!(event, dioxus_native::winit::event::WindowEvent::RedrawRequested)
            && let Some(screen) = screen.borrow().as_ref()
        {
            // What the last frame cost, as the window's shell timed it.
            let micros = |counter: &std::sync::atomic::AtomicU64| counter.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_000.0;
            let (frame, encode, present) = (
                micros(&blitz_traits::LAST_FRAME_MICROS),
                micros(&blitz_traits::LAST_ENCODE_MICROS),
                micros(&blitz_traits::LAST_PRESENT_MICROS),
            );
            screen.presented((frame > 0.0).then(|| crate::meter::Cost {
                frame,
                resolve: (frame - encode - present).max(0.0),
                encode,
                present,
            }));
        }
    });
    // The desktop going away closes no window: the main window's page is the
    // first thing dropped then.
    use_drop(super::finishing::finish);
    let title = title_of(0);
    let windows: Option<Windows> = try_use_context();
    let own = Screen::of(&platform).own_windows.clone();
    // Maximized as it opens, through the shell's own window button.
    let controls: Option<app_shell::ui::WindowControls> = try_use_context();
    use_hook(move || {
        if MAXIMIZED.with(Cell::get)
            && let Some(toggle) = controls.and_then(|controls| controls.toggle_maximize)
        {
            toggle.call(());
        }
    });
    use_hook(move || {
        let others = PLATFORMS.with(|all| all.borrow().len());
        if let Some(windows) = &windows {
            // Panels in windows of their own: Session's, on a computer, with
            // the window to itself (the stage desk has its own windows).
            if others == 1 && cfg!(not(feature = "phone")) && super::product() == super::Product::Session {
                let host = Box::new(Shell {
                    windows: windows.clone(),
                    desktop: desktop(),
                });
                let panels = OwnPanels::new(host, crate::own_windows::file());
                PANELS.with(|all| *all.borrow_mut() = Some(panels.clone()));
                *own.borrow_mut() = Some(Own::main(panels));
            }
            for n in 1..others {
                windows.0.open(&window_of(n), &title_of(n), None);
            }
        }
    });
    // The first-run telemetry notice, over the main window alone: a window
    // drawn headless isn't asked.
    let telemetry = telemetry_view::use_telemetry();
    // A phone: the window's facts kept, iOS's window given its scene, the
    // foot placed over the home indicator's band.
    #[cfg(feature = "phone")]
    {
        let foot = crate::phone::use_window_facts();
        return rsx! {
            div { style: "position:absolute; inset:0; background:#000; {foot}",
                Hosted { platform, title }
                // Clear of the pages' pill at the foot.
                telemetry_view::TelemetryNotice { telemetry, foot: 110.0 }
            }
        };
    }
    #[cfg(not(feature = "phone"))]
    rsx! {
        Hosted { platform, title }
        telemetry_view::TelemetryNotice { telemetry }
    }
}

/// The displays connected, looked at again when the window comes to the
/// front, moves or is sized: a display plugged in or out does one of them.
fn see_displays(event: &winit::event::WindowEvent, event_loop: &dyn winit::event_loop::ActiveEventLoop) {
    use winit::event::WindowEvent::{Focused, Moved, ScaleFactorChanged, SurfaceResized};
    let is_first = DISPLAYS.with(|displays| displays.borrow().is_empty());
    if is_first || matches!(event, Focused(true) | Moved(_) | ScaleFactorChanged { .. } | SurfaceResized(_)) {
        let displays = event_loop.available_monitors().filter_map(|monitor| display_of(&monitor)).collect();
        DISPLAYS.with(|all| *all.borrow_mut() = displays);
    }
}

/// When the main window first drew, and first drew the project: said
/// once each (`studio: first frame …`, and the span event), what the
/// loading's before and after are measured by.
#[derive(Default)]
struct FirstFrames {
    drawn: bool,
    with_project: bool,
}

impl FirstFrames {
    fn drawn(&mut self, at_ms: f64, tracks: impl FnOnce() -> usize) {
        if !self.drawn {
            self.drawn = true;
            tracing::info!(ui.first_frame_ms = at_ms, "ui.first_frame");
            eprintln!("studio: first frame at {at_ms:.0} ms");
            if let Some(first_frame) = FIRST_FRAME.with(|first| first.borrow_mut().take()) {
                first_frame();
            }
        }
        if !self.with_project {
            let tracks = tracks();
            if tracks > 0 {
                self.with_project = true;
                #[cfg(target_os = "linux")]
                if super::product() == super::Product::Session {
                    prefer_window();
                }
                tracing::info!(ui.first_content_ms = at_ms, tracks, "ui.first_content");
                eprintln!("studio: first frame with the project ({tracks} tracks) at {at_ms:.0} ms");
            }
        }
    }
}

/// The `n`th window's title.
fn title_of(n: usize) -> String {
    TITLES.with(|all| all.borrow().get(n).cloned()).unwrap_or_else(|| "Studio".into())
}

/// The effects' panels in this window move less while the system asks for it.
fn use_less_motion() {
    let less = use_hook(|| LESS_MOTION.with(Rc::clone));
    effect_panel::window::use_less_motion(move || less());
}

fn popout(id: WindowId) -> Element {
    use_less_motion();
    // Settings: its own window, reading the engine the main window handed it.
    if id == WindowId::new(crate::settings::WINDOW) {
        return rsx! { crate::settings::SettingsWindow {} };
    }
    if let Some(kind) = id.0.strip_prefix(PANEL) {
        return rsx! { PanelWindow { kind: kind.to_owned() } };
    }
    let n = PLATFORMS.with(|all| (0..all.borrow().len()).find(|n| window_of(*n) == id));
    let Some(platform) = n.and_then(platform) else {
        return rsx! { "This window has no one in it." };
    };
    let title = n.map_or_else(|| "Studio".into(), title_of);
    rsx! { Hosted { platform, title, window: id } }
}

/// The event loop submits the GPU work too. Give it a larger share under
/// contention once the project and engine workers are running. Keep normal
/// scheduling so a slow redraw can never preempt a real-time audio callback.
#[cfg(target_os = "linux")]
fn prefer_window() {
    const NICE: i32 = -12;
    // SAFETY: on Linux PRIO_PROCESS with id zero names the calling thread.
    // Both functions take only scalar arguments. A restricted account may
    // lack permission to raise priority, in which case nothing changes.
    unsafe {
        let current = libc::getpriority(libc::PRIO_PROCESS, 0);
        if current > NICE && libc::setpriority(libc::PRIO_PROCESS, 0, NICE) != 0 {
            tracing::debug!(reason = %std::io::Error::last_os_error(), "window kept its normal priority");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A desktop that opens nothing.
    struct Nowhere;

    impl WindowHost for Nowhere {
        fn open(&self, _kind: &str, _title: &str, _opens: &Opens) {}

        fn close(&self, _kind: &str) {}

        fn is_open(&self, _kind: &str) -> bool {
            false
        }

        fn displays(&self) -> Vec<Display> {
            Vec::new()
        }
    }

    /// Each panel's own window is drawn as the shell opens it, and again.
    #[test]
    fn a_panels_own_window_draws_its_panel() {
        use crate::tests::common;
        let mut room = common::Room::new(common::engine(), 0);
        let studio = room.join(1, "Me");
        room.follows(&studio);
        let main = common::platform(studio, Some(room.hub.clone()), "Session");
        PLATFORMS.with(|all| *all.borrow_mut() = vec![main]);
        PANELS.with(|panels| *panels.borrow_mut() = Some(OwnPanels::new(Box::new(Nowhere), None)));
        for kind in ["mixer", crate::screen::EDITOR, "fx-row", crate::own_windows::PERFORMANCE] {
            let mut window = VirtualDom::new_with_props(PanelWindow, PanelWindowProps { kind: kind.to_owned() });
            window.rebuild_in_place();
            window.mark_dirty(ScopeId::APP);
            window.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
            let html = dioxus_ssr::render(&window);
            // A panic in a component is caught: its words are drawn instead.
            let title = crate::own_windows::title(kind);
            assert!(html.contains(&title), "{kind}'s window isn't {title}: {html:.2000}");
        }
    }

    #[test]
    fn the_engine_is_finished_as_the_window_is_let_go_and_not_before() {
        let finished = Cell::new(0);
        assert!(!finish_if(false, || finished.set(finished.get() + 1)), "kept open");
        assert_eq!(finished.get(), 0, "and still running");
        assert!(finish_if(true, || finished.set(finished.get() + 1)));
        assert_eq!(finished.get(), 1);
    }
}
