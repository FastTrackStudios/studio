//! The bench on screen: one OS window (dioxus-native on Blitz) holding the
//! chart view and a thin bar (undo, redo, the revision), at the window's size.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use chart::ChartAction;
use dioxus::prelude::*;
use notation_view::EngravedPage;

use super::Desk;

/// The bar over the editor, pixels.
const BAR_H: f32 = 30.0;

/// Open the chart view on `desk` in a window titled `title`, until it's closed.
/// With `first_frame`, print the time from it to the first frame shown and
/// quit (`just bench-time`).
pub fn open(desk: Rc<RefCell<Desk>>, title: &str, first_frame: Option<Instant>) {
    let attributes = dioxus_native::WindowAttributes::default()
        .with_title(title)
        .with_surface_size(dioxus_native::LogicalSize::new(1440.0, 900.0));
    let props = RootProps {
        desk: Held(desk),
        first_frame,
    };
    dioxus_native::launch_cfg_with_props(Root, props, vec![], vec![Box::new(attributes)]);
}

/// The desk, shared with the window (one, made once).
#[derive(Clone)]
struct Held(Rc<RefCell<Desk>>);

impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Props, Clone, PartialEq)]
struct RootProps {
    desk: Held,
    first_frame: Option<Instant>,
}

#[component]
fn Root(props: RootProps) -> Element {
    let desk = props.desk.0.clone();
    let mut revision = use_signal(|| desk.borrow().revision());
    let mut size = use_signal(|| (1440.0_f32, 900.0_f32));
    let mut scale = use_signal(|| 1.0_f64);
    let mut refused = use_signal(|| None::<String>);
    let first_frame = props.first_frame;
    dioxus_native::use_window_event(move |event, _| match event {
        // The surface in physical pixels; the layout is in logical ones.
        dioxus_native::winit::event::WindowEvent::SurfaceResized(to) => {
            let by = *scale.peek();
            size.set(((f64::from(to.width) / by) as f32, (f64::from(to.height) / by) as f32));
        }
        dioxus_native::winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => scale.set(*scale_factor),
        dioxus_native::winit::event::WindowEvent::RedrawRequested => {
            if let Some(started) = first_frame {
                println!("first frame {:.0} ms after start", started.elapsed().as_secs_f64() * 1_000.0);
                // Quit from another thread: exiting on the event loop's own
                // tears down thread-locals Blitz is still using.
                std::thread::spawn(|| std::process::exit(0));
            }
        }
        _ => {}
    });
    // Read again only when the song changes.
    let reading_desk = desk.clone();
    let reading = use_memo(move || {
        revision();
        reading_desk.borrow().reading()
    });
    let executing = desk.clone();
    let execute = use_callback(move |action: ChartAction| {
        let done = executing.borrow_mut().execute(action);
        refused.set(done.clone().err());
        revision.set(executing.borrow().revision());
        done
    });
    let stepping = desk.clone();
    let step = use_callback(move |back: bool| {
        let moved = if back {
            stepping.borrow_mut().undo()
        } else {
            stepping.borrow_mut().redo()
        };
        if moved {
            refused.set(None);
            revision.set(stepping.borrow().revision());
        }
    });
    let look = ::theme::current::use_look();
    let (width, height) = size();
    let says = refused().unwrap_or_else(|| format!("revision {}", revision()));
    let (ground, ink, faint, rule) = (
        look.chrome.surface_sunken.css(),
        look.chrome.text_bright.css(),
        look.chrome.text_faint.css(),
        look.chrome.border.css(),
    );
    let shown = reading();
    rsx! {
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:{ground}; color:{ink}; font-family:system-ui, sans-serif; font-size:13px; overflow:hidden;",
            onkeydown: move |event: KeyboardEvent| {
                let ctrl = event.modifiers().ctrl() || event.modifiers().meta();
                match event.key().to_string().as_str() {
                    "z" | "Z" if ctrl && event.modifiers().shift() => step.call(false),
                    "z" | "Z" if ctrl => step.call(true),
                    "y" | "Y" if ctrl => step.call(false),
                    _ => {}
                }
            },
            div { style: "flex:0 0 {BAR_H}px; display:flex; align-items:center; gap:8px; padding:0 10px; border-bottom:1px solid {rule};",
                button { "data-bench": "undo", onclick: move |_| step.call(true), "Undo" }
                button { "data-bench": "redo", onclick: move |_| step.call(false), "Redo" }
                span { "data-bench-says": "", style: "color:{faint};", "{says}" }
            }
            div { style: "flex:1 1 0; min-height:0; height:{height - BAR_H}px;",
                EngravedPage { text: shown.text, page: shown.page, execute, revision: revision(), width }
            }
        }
    }
}
