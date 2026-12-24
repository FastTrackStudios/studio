//! The bench on screen: one OS window (dioxus-native on Blitz), no title
//! bar of the app's, no dock; frames counted as the window presents them.

use std::time::Duration;

use dioxus::prelude::*;

use crate::{Bench, Host, Shell};

/// Open `host`'s view in a window titled `title`, and run until it's closed:
/// the whole screen, borderless, unless the host says windowed (then 1440
/// by 900).
pub fn open(mut host: Host, title: &str) {
    host.presents = true;
    host.next_frame = next_frame;
    let attributes = dioxus_native::WindowAttributes::default()
        .with_title(title)
        .with_surface_size(dioxus_native::LogicalSize::new(1440.0, 900.0));
    let attributes = if host.windowed {
        attributes
    } else {
        attributes.with_fullscreen(Some(dioxus_native::winit::monitor::Fullscreen::Borderless(None)))
    };
    dioxus_native::launch_cfg_with_props(Window, WindowProps { host }, vec![], vec![Box::new(attributes)]);
}

#[derive(Props, Clone)]
struct WindowProps {
    host: Host,
}

impl PartialEq for WindowProps {
    fn eq(&self, _: &Self) -> bool {
        // One window, made once.
        true
    }
}

#[component]
fn Window(props: WindowProps) -> Element {
    use_context_provider(|| props.host.clone());
    let made = props.host.bench.clone();
    dioxus_native::use_window_event(move |event, _| {
        if matches!(event, dioxus_native::winit::event::WindowEvent::RedrawRequested)
            && let Some(bench) = made.borrow().as_ref()
        {
            Bench::presented(bench);
        }
    });
    rsx! { Shell {} }
}

/// Blitz doesn't say when it refreshes, so the window ticks at 60 Hz.
fn next_frame() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(futures_timer::Delay::new(Duration::from_micros(16_667)))
}
