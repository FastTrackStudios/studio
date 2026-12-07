//! One person's window inside app-shell's `AppShell` (its title bar and
//! window buttons), as the desktop runs it (`native.rs`) and as the
//! harness mounts it with `Options::shell`: the screen, and the setlist
//! handed to the shell's title bar from inside the shell.

use app_shell::{WindowId, ui::AppShell};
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
    if let Some(app_shell::ui::ViewportSize(size)) = try_use_context() {
        use_context_provider(|| crate::screen::Viewport(size));
    }
    // The setlist in the window's own title bar, to the right of the
    // window's buttons (the bar's centre, as old Studio's `SetBar` had it:
    // the whole middle beside the tab tools panicked dioxus' placement).
    let screen = use_hook(|| {
        let screen = crate::screen::Screen::of(&props.platform);
        screen.in_title_bar.set(true);
        screen
    });
    // The song tabs belong to the window that plays the arrangement; a
    // stage window beside it (the chart, the lights, the mixer alone) shows
    // the song it's on without them.
    let shows_songs = !crate::studio::BESIDE_THE_ARRANGEMENT.contains(&props.platform.screenset.as_str());
    rsx! {
        div { style: "position:absolute; inset:0; display:flex;",
            AppShell { title: props.title.clone(), window: props.window.clone(),
                if shows_songs { SetlistInTitleBar { screen: crate::screen::ScreenHandle(screen) } }
                div { style: "position:relative; flex:1; width:100%; height:100%;", App {} }
            }
        }
    }
}

/// The setlist handed to the shell's title bar: inside `AppShell`, where
/// the shell's own context is (asked for above it, there is none).
#[component]
fn SetlistInTitleBar(screen: crate::screen::ScreenHandle) -> Element {
    // The bar's whole middle (right of the window's own controls), as
    // old Studio's top bar had it: a centre filler is sized to its content,
    // and the setlist's row, which shares out the width it's given, came to
    // none. (Old Studio's note that Middle panicked was beside the shell's
    // tab tools, which this window doesn't show.)
    app_shell::ui::use_top_bar_span("studio/setlist", app_shell::ui::BarSpan::Middle, move || {
        rsx! { crate::screen::SetlistTitleHere { screen: screen.clone() } }
    });
    rsx! {}
}
