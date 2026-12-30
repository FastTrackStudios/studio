//! One person's window inside app-shell's `AppShell` (its title bar and
//! window buttons), as the desktop runs it (`native.rs`) and as the
//! harness mounts it with `Options::shell`: the screen, and the setlist
//! handed to the shell's title bar from inside the shell.

use app_shell::WindowId;
use dioxus::prelude::*;

use crate::screen::{App, Platform};

#[derive(Props, Clone)]
pub struct HostedProps {
    pub platform: Platform,
    pub title: String,
    #[props(default = WindowId::main())]
    pub window: WindowId,
}

impl PartialEq for HostedProps {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title && self.window == other.window
    }
}

/// One person's window inside the shell.
#[component]
pub fn Hosted(props: HostedProps) -> Element {
    use_context_provider(|| props.platform.clone());
    // The window's size as the platform measures it, resized or not: what
    // the screen lays an ultrawide out by (the mixer beside the arrangement).
    let viewport: Option<app_shell::ui::ViewportSize> = try_use_context();
    if let Some(app_shell::ui::ViewportSize(size)) = viewport {
        use_context_provider(|| crate::screen::Viewport(size));
    }
    // A phone-sized window draws no title bar: a phone has none, and every
    // pixel of height is the page's.
    // A narrow desktop Session still needs its transport. The bar
    // chooses which groups fit inside the window.
    let phone = (cfg!(feature = "phone") || crate::launch::product() != crate::launch::Product::Session)
        && viewport.is_some_and(|app_shell::ui::ViewportSize(size)| size().0 <= launcher_view::PHONE_WIDTH);
    // The shell's top bar is a Mac's own title strip, 28 pt (Logic's): the
    // traffic lights and the tabs. The controls are a bar of their own under
    // it, on one ground with it (app-frame's `Frame`, Session's grounds).
    // The setlist in the window's own title bar, to the right of the
    // window's buttons (the bar's centre, as old Studio's `SetBar` had it:
    // the whole middle beside the tab tools panicked dioxus' placement).
    let screen = use_hook(|| {
        let screen = crate::screen::Screen::of(&props.platform);
        screen.in_title_bar.set(true);
        screen
    });
    // What opens over the window, from its bars too, has the editing keys.
    use_context_provider(|| screen.over.clone());
    // The song tabs belong to the window that plays the arrangement; a
    // stage window beside it (the chart, the lights, the mixer alone) shows
    // the song it's on without them.
    let shows_songs = !crate::studio::BESIDE_THE_ARRANGEMENT.contains(&props.platform.screenset.as_str());
    // The menu bar's picks go to the main window.
    #[cfg(feature = "window")]
    if props.window == WindowId::main() {
        crate::menus::use_menu_target(&screen);
    }
    // Every dropdown in the window, the platform's own menu (a Mac's).
    #[cfg(feature = "window")]
    crate::menus::use_native_menus(props.window.clone());
    // Every track's input menu in the window (the track panel's, the
    // mixer's): what it offers and where its choices run.
    crate::screen::use_input_sources(&screen);
    // Keys pressed on the window's bars (its tabs, its controls), outside
    // the screen's body: the arrangement's, as if pressed in it (space
    // plays). The body takes its own keys and stops them there.
    let open_settings = crate::screen::use_open_settings_on(&screen);
    screen.open_settings.set(Some(open_settings));
    let (keyed, released) = (screen.clone(), screen.clone());
    rsx! {
        div {
            style: "position:absolute; inset:0; display:flex; outline:none;",
            // A press on a bar focuses the window, not nothing: its keys come here.
            tabindex: "-1",
            onkeydown: move |e: KeyboardEvent| {
                keyed.key_in(key_bindings::Context::Main);
                crate::screen::key_down(&keyed, &e);
            },
            onkeyup: move |e: KeyboardEvent| crate::screen::key_up(&released, &e),
            if crate::launch::product() == crate::launch::Product::Ignition {
                // Ignition's own frame: amber, its live strip, its pages at
                // a phone's foot and on a desktop's control bar.
                crate::ignition_window::IgnitionWindow { screen: crate::screen::ScreenHandle(screen.clone()), title: props.title.clone(), window: props.window.clone(),
                    tabs: rsx! {
                        WindowFit { screen: crate::screen::ScreenHandle(screen.clone()), title: props.title.clone(), starts: props.platform.screenset.clone() }
                        TabsInTitleBar { screen: crate::screen::ScreenHandle(screen.clone()), title: props.title.clone() }
                    },
                    over: rsx! { crate::tab_strip::TopMenus { screen: crate::screen::ScreenHandle(screen.clone()) } },
                }
            } else { app_frame::frame::Frame { title: props.title.clone(), window: props.window.clone(), phone,
                inside: rsx! {
                    WindowFit { screen: crate::screen::ScreenHandle(screen.clone()), title: props.title.clone(), starts: props.platform.screenset.clone() }
                    TabsInTitleBar { screen: crate::screen::ScreenHandle(screen.clone()), title: props.title.clone() }
                },
                // The window's controls under the strip (Logic's): its
                // commands, transport, clock, the set's progress, status.
                control_bar: rsx! {
                    crate::screen::SetlistTitleHere { screen: crate::screen::ScreenHandle(screen.clone()), songs: shows_songs }
                },
                // The menus dropped from the top row, over everything.
                over: rsx! {
                    crate::tab_strip::TopMenus { screen: crate::screen::ScreenHandle(screen.clone()) }
                },
                App {}
            } }
            // A phone has no pointer to rest.
            if !cfg!(feature = "phone") {
                crate::tips::Tips {}
            }
        }
    }
}

/// The OS window's title on Home: what the desktop's window rules tell
/// Home's window (a normal window, its own size) from a session's
/// (fullscreen on the main display) by.
pub const LAUNCHER_TITLE: &str = "Launcher — Studio";

/// The OS window follows what it shows: on Home it is titled
/// [`LAUNCHER_TITLE`] and left as the desktop placed it; the first time it
/// leaves Home for a session it takes its session title and fills the
/// screen (maximised, once: after that the person sizes it).
#[component]
fn WindowFit(screen: crate::screen::ScreenHandle, title: String, starts: String) -> Element {
    let front = screen.0.clone();
    let effect = use_memo(move || front.front_effect_title());
    // Before the dock has its screensets, the one the window starts on.
    let on_home = use_memo(move || screen.0.screenset_read().unwrap_or_else(|| starts.clone()) == crate::launcher::LAUNCHER);
    let controls: Option<app_shell::ui::WindowControls> = try_use_context();
    let mut filled = use_signal(|| false);
    use_effect(move || {
        if !on_home() && !*filled.peek() {
            filled.set(true);
            if let Some(maximize) = controls.and_then(|c| c.toggle_maximize) {
                maximize.call(());
            }
        }
    });
    // Started on a session (not Home): the desktop's rule already placed it.
    use_hook(move || {
        if !on_home.peek().to_owned() {
            filled.set(true);
        }
    });
    let shown = if on_home() {
        LAUNCHER_TITLE.to_string()
    } else {
        effect().unwrap_or(title)
    };
    rsx! { document::Title { "{shown}" } }
}

/// The tabs handed to the shell's title strip: inside `AppShell`, where
/// the shell's own context is (asked for above it, there is none).
#[component]
fn TabsInTitleBar(screen: crate::screen::ScreenHandle, title: String) -> Element {
    // The strip's whole middle, right of the traffic lights.
    app_frame::frame::use_strip("studio/tabs", move || {
        rsx! { crate::tab_strip::TabStrip { screen: screen.clone(), title: title.clone() } }
    });
    rsx! {}
}
