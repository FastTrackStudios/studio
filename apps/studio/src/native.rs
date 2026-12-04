//! The window on screen: app-shell on dioxus-native (Blitz). The first
//! person's window is the main one; each further person's is an
//! app-shell pop-out, an OS window of its own, opened as the main one
//! mounts. Every window is `studio::screen::App` inside app-shell's
//! `AppShell` (its title bar and window buttons): the screen doesn't know
//! which shell hosts it.

use std::cell::RefCell;

use app_shell::{
    WindowId,
    ui::{AppShell, Windows},
};
use dioxus::prelude::*;
use studio::screen::{App, Platform};

thread_local! {
    // layout:allow(static) the windows' platforms, handed from `main` to the roots app-shell builds (fn pointers take no arguments)
    static PLATFORMS: RefCell<Vec<Platform>> = const { RefCell::new(Vec::new()) };
}

/// A pop-out's id for the `n`th person (from 0).
fn window_of(n: usize) -> WindowId {
    WindowId::new(format!("person-{n}"))
}

/// Open a window for each platform, and run until they're closed.
pub fn run(platforms: Vec<Platform>) {
    PLATFORMS.with(|all| *all.borrow_mut() = platforms);
    let config = app_shell_native::Config {
        title: "Studio".into(),
        size: (1440.0, 900.0),
        app_id: Some("studio".into()),
        // STUDIO_CONTROL=<name>: answer `shot <path.png>` on a local socket
        // (app-shell's; the window paints itself to a file, for tools).
        control: std::env::var("STUDIO_CONTROL").ok(),
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(main_window, popout, config);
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
    let title = format!("Studio — {}", platform.studio.borrow().who().name);
    let windows: Option<Windows> = try_use_context();
    use_hook(move || {
        let others = PLATFORMS.with(|all| all.borrow().len());
        if let Some(windows) = &windows {
            for n in 1..others {
                let name = platform_name(n);
                windows.0.open(&window_of(n), &format!("Studio — {name}"), None);
            }
        }
    });
    rsx! { Hosted { platform, title } }
}

fn platform_name(n: usize) -> String {
    platform(n).map_or_else(String::new, |platform| platform.studio.borrow().who().name.clone())
}

fn popout(id: WindowId) -> Element {
    let n = PLATFORMS.with(|all| (0..all.borrow().len()).find(|n| window_of(*n) == id));
    let Some(platform) = n.and_then(platform) else {
        return rsx! { "This window has no one in it." };
    };
    let title = format!("Studio — {}", platform.studio.borrow().who().name);
    rsx! { Hosted { platform, title, window: id } }
}

#[derive(Props, Clone)]
struct HostedProps {
    platform: Platform,
    title: String,
    #[props(default = WindowId::main())]
    window: WindowId,
}

impl PartialEq for HostedProps {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title && self.window == other.window
    }
}

/// One person's window inside the shell.
#[component]
fn Hosted(props: HostedProps) -> Element {
    use_context_provider(|| props.platform.clone());
    // The window's size as the platform measures it, resized or not: what
    // the screen lays an ultrawide out by (the mixer beside the arrangement).
    if let Some(app_shell::ui::ViewportSize(size)) = try_use_context() {
        use_context_provider(|| studio::screen::Viewport(size));
    }
    // The setlist in the window's own title bar, to the right of the
    // window's buttons (the bar's centre, as old Studio's `SetBar` had it:
    // the whole middle beside the tab tools panicked dioxus' placement).
    let screen = use_hook(|| {
        let screen = studio::screen::Screen::of(&props.platform);
        screen.in_title_bar.set(true);
        screen
    });
    rsx! {
        div { style: "position:absolute; inset:0; display:flex;",
            AppShell { title: props.title.clone(), window: props.window.clone(),
                SetlistInTitleBar { screen: studio::screen::ScreenHandle(screen) }
                div { style: "position:relative; flex:1; width:100%; height:100%;", App {} }
            }
        }
    }
}

/// The setlist handed to the shell's title bar: inside `AppShell`, where
/// the shell's own context is (asked for above it, there is none).
#[component]
fn SetlistInTitleBar(screen: studio::screen::ScreenHandle) -> Element {
    app_shell::ui::use_top_bar_span("studio/setlist", app_shell::ui::BarSpan::Center, move || {
        rsx! { studio::screen::SetlistTitleHere { screen: screen.clone() } }
    });
    rsx! {}
}
