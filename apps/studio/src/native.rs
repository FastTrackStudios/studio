//! The window on screen: app-shell on dioxus-native (Blitz). The first
//! person's window is the main one; each further person's is an
//! app-shell pop-out, an OS window of its own, opened as the main one
//! mounts. Every window is `studio::screen::App` inside app-shell's
//! `AppShell` (its title bar and window buttons): the screen doesn't know
//! which shell hosts it.

use std::cell::{Cell, RefCell};

use app_shell::{
    WindowId,
    ui::Windows,
};
use dioxus::prelude::*;
use studio::hosted::Hosted;
use studio::screen::Platform;

thread_local! {
    // layout:allow(static) the windows' platforms, handed from `main` to the roots app-shell builds (fn pointers take no arguments)
    static PLATFORMS: RefCell<Vec<Platform>> = const { RefCell::new(Vec::new()) };
    // layout:allow(static) each window's title, handed from `main` with the platforms
    static TITLES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    // layout:allow(static) whether the main window opens maximized, handed from `main`
    static MAXIMIZED: Cell<bool> = const { Cell::new(false) };
}

/// A pop-out's id for the `n`th person (from 0).
fn window_of(n: usize) -> WindowId {
    WindowId::new(format!("person-{n}"))
}

/// Open a window for each platform, titled as `titles` says (the OS
/// window's title: what the desktop places it by), and run until they're
/// closed. `maximized`: the main window fills the screen as it opens.
pub fn run(platforms: Vec<Platform>, titles: Vec<String>, maximized: bool) {
    MAXIMIZED.with(|cell| cell.set(maximized));
    PLATFORMS.with(|all| *all.borrow_mut() = platforms);
    let first = titles.first().cloned().unwrap_or_else(|| "Studio".into());
    TITLES.with(|all| *all.borrow_mut() = titles);
    let config = app_shell_native::Config {
        title: first,
        size: (1440.0, 900.0),
        app_id: Some("studio".into()),
        // The main window paints itself to a file when asked (`shot
        // <path.png>`, app-shell's socket, this user's alone): what an
        // agent's look takes (`control.rs`). Named STUDIO_CONTROL, or for
        // this process.
        control: Some(shot_name()),
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(main_window, popout, config);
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
    dioxus_native::use_window_event(move |event, _| {
        if matches!(event, dioxus_native::winit::event::WindowEvent::RedrawRequested)
            && let Some(screen) = screen.borrow().as_ref()
        {
            // What the last frame cost, as the window's shell timed it.
            let micros = |counter: &std::sync::atomic::AtomicU64| counter.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_000.0;
            let (frame, encode, present) = (micros(&blitz_traits::LAST_FRAME_MICROS), micros(&blitz_traits::LAST_ENCODE_MICROS), micros(&blitz_traits::LAST_PRESENT_MICROS));
            screen.presented((frame > 0.0).then(|| studio::meter::Cost { frame, resolve: (frame - encode - present).max(0.0), encode, present }));
        }
    });
    let title = title_of(0);
    let windows: Option<Windows> = try_use_context();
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
            for n in 1..others {
                windows.0.open(&window_of(n), &title_of(n), None);
            }
        }
    });
    rsx! { Hosted { platform, title } }
}

/// The `n`th window's title.
fn title_of(n: usize) -> String {
    TITLES.with(|all| all.borrow().get(n).cloned()).unwrap_or_else(|| "Studio".into())
}

fn popout(id: WindowId) -> Element {
    let n = PLATFORMS.with(|all| (0..all.borrow().len()).find(|n| window_of(*n) == id));
    let Some(platform) = n.and_then(platform) else {
        return rsx! { "This window has no one in it." };
    };
    let title = n.map_or_else(|| "Studio".into(), title_of);
    rsx! { Hosted { platform, title, window: id } }
}
