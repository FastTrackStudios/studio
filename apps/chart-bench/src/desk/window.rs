//! The bench on screen: one OS window (dioxus-native on Blitz) holding the
//! chart editor and a thin bar (the mode, undo, redo), at the window's size.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use chart::ChartAction;
use chart_editor_view::{ChartEditor, Mode};
use dioxus::prelude::*;

use super::Desk;

/// The bar over the editor, pixels.
const BAR_H: f32 = 30.0;

/// Open the editor on `desk` in a window titled `title`, until it's closed.
/// With `first_frame`, print the time from it to the first frame shown and
/// quit (`just bench-time`).
pub fn open(desk: Rc<RefCell<Desk>>, mode: Mode, title: &str, first_frame: Option<Instant>) {
    let attributes = dioxus_native::WindowAttributes::default().with_title(title).with_surface_size(dioxus_native::LogicalSize::new(1440.0, 900.0));
    let props = RootProps { desk: Held(desk), mode, first_frame };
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
    mode: Mode,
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
                std::process::exit(0);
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
        let moved = if back { stepping.borrow_mut().undo() } else { stepping.borrow_mut().redo() };
        if moved {
            refused.set(None);
            revision.set(stepping.borrow().revision());
        }
    });
    let look = chart_look(&::theme::current::use_look());
    let (width, height) = size();
    let mode = props.mode;
    let says = refused().unwrap_or_else(|| format!("{} · revision {}", mode.name(), revision()));
    rsx! {
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:{look.ground}; color:{look.ink}; font-family:system-ui, sans-serif; font-size:13px; overflow:hidden;",
            onkeydown: move |event: KeyboardEvent| {
                let ctrl = event.modifiers().ctrl() || event.modifiers().meta();
                match event.key().to_string().as_str() {
                    "z" | "Z" if ctrl && event.modifiers().shift() => step.call(false),
                    "z" | "Z" if ctrl => step.call(true),
                    "y" | "Y" if ctrl => step.call(false),
                    _ => {}
                }
            },
            div { style: "flex:0 0 {BAR_H}px; display:flex; align-items:center; gap:8px; padding:0 10px; border-bottom:1px solid {look.rule};",
                button { "data-bench": "undo", onclick: move |_| step.call(true), "Undo" }
                button { "data-bench": "redo", onclick: move |_| step.call(false), "Redo" }
                span { "data-bench-says": "", style: "color:{look.faint};", "{says}" }
            }
            ChartEditor {
                mode,
                reading: reading(),
                revision: revision(),
                playhead: -1.0,
                width,
                height: height - BAR_H,
                look: look.clone(),
                execute,
                onseek: move |_| {},
            }
        }
    }
}

/// The chart's colours from the window's look (as the view bench maps them).
fn chart_look(look: &::theme::look::Look) -> chart_view::ChartLook {
    chart_view::ChartLook {
        ground: look.chrome.surface_sunken.css(),
        ink: look.chrome.text_bright.css(),
        faint: look.chrome.text_faint.css(),
        rule: look.chrome.border.css(),
        accent: look.chrome.accent.css(),
        playing: look.arrange.selection.css(),
        change: look.states.rec.css(),
    }
}
