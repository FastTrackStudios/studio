//! A Blitz widget in a browser page: dioxus-web has no custom widgets
//! (that is dioxus-native's `CustomWidgetAttr`), so this is one. Each
//! widget gets a `<canvas>`, painted every animation frame with vello's CPU
//! renderer, and only when its scene changed.
//!
//! Old Studio's `daw-view-kit::web_canvas` (main, #701) drew with
//! vello_gpu's WebGL2 renderer and fed the widget DOM events. The rewrite's
//! widgets (the arrangement's layers, the mixer) take no events: the views'
//! gestures are DOM handlers around them, which dioxus-web runs as they
//! are. So this only paints.
//!
//! A widget paints at the canvas's size in device pixels with
//! `devicePixelRatio` as its scale, as Blitz asks it to, so it is sharp on a
//! high-density display.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;

/// A widget shared between the component that made it and its canvas.
#[derive(Clone)]
pub struct Hosted(pub Rc<RefCell<dyn blitz_dom::Widget>>);

impl Hosted {
    pub fn new(widget: impl blitz_dom::Widget + 'static) -> Hosted {
        Hosted(Rc::new(RefCell::new(widget)))
    }
}

impl PartialEq for Hosted {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// `widget`'s canvas, laid out by `style` as the widget's `object` was.
#[component]
pub fn WidgetCanvas(widget: Hosted, #[props(default)] style: String) -> Element {
    #[cfg(target_arch = "wasm32")]
    let alive = use_hook(|| Rc::new(std::cell::Cell::new(true)));
    #[cfg(target_arch = "wasm32")]
    {
        let alive = alive.clone();
        use_drop(move || alive.set(false));
    }
    rsx! {
        canvas {
            // A canvas is 300×150 unless told; Blitz's `object` filled its
            // box. The widget's own style, after, still says otherwise.
            style: "width:100%; height:100%; {style}",
            onmounted: move |event| {
                #[cfg(target_arch = "wasm32")]
                if let Some(canvas) = paint::canvas_of(&event.data()) {
                    paint::start(canvas, widget.clone(), alive.clone());
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = (&event, &widget);
            },
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod paint {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use anyrender::{ImageRenderer as _, PaintScene as _};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{Clamped, JsCast as _};

    use super::Hosted;

    /// The `<canvas>` a mounted node is.
    pub fn canvas_of(data: &dioxus::prelude::MountedData) -> Option<web_sys::HtmlCanvasElement> {
        data.downcast::<web_sys::Element>()?.clone().dyn_into().ok()
    }

    /// A widget asks nothing of the renderer here: no textures, no device.
    struct NoSurfaces;
    impl anyrender::RenderContext for NoSurfaces {}

    /// What the canvas shows: the scene and the size it was drawn at.
    struct Shown {
        scene: anyrender::Scene,
        size: (u32, u32),
    }

    /// The animation-frame loop for one canvas, until `alive` goes false:
    /// the backing store sized to the canvas's CSS size times
    /// `devicePixelRatio`, the widget painted, and the picture put into the
    /// canvas when it changed.
    pub fn start(canvas: web_sys::HtmlCanvasElement, widget: Hosted, alive: Rc<Cell<bool>>) {
        let styles =
            style::properties::ComputedValues::initial_values_with_font_override(style::properties::style_structs::Font::initial_values());
        let mut shown: Option<Shown> = None;
        let mut renderer: Option<(anyrender_vello_cpu::VelloCpuImageRenderer, (u32, u32))> = None;
        let mut pixels: Vec<u8> = Vec::new();
        let tick: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
        let again = tick.clone();
        *tick.borrow_mut() = Some(Closure::new(move || {
            if !alive.get() {
                again.borrow_mut().take();
                return;
            }
            let Some(window) = web_sys::window() else { return };
            let next = || {
                if let Some(next) = again.borrow().as_ref() {
                    let _ = window.request_animation_frame(next.as_ref().unchecked_ref());
                }
            };
            let dpr = window.device_pixel_ratio().max(1.0);
            let rect = canvas.get_bounding_client_rect();
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a canvas's size in pixels")]
            let size = (
                (rect.width() * dpr).round().max(1.0) as u32,
                (rect.height() * dpr).round().max(1.0) as u32,
            );
            if (canvas.width(), canvas.height()) != size {
                canvas.set_width(size.0);
                canvas.set_height(size.1);
                shown = None;
            }
            let scene = widget.0.borrow_mut().paint(&mut NoSurfaces, &styles, size.0, size.1, dpr);
            // The same picture as last frame (most frames of a page at
            // rest, the widget handing back what it kept): not drawn again.
            if shown.as_ref().is_some_and(|was| was.size == size && was.scene == scene) {
                return next();
            }
            if renderer.as_ref().is_none_or(|(_, at)| *at != size) {
                renderer = Some((anyrender_vello_cpu::VelloCpuImageRenderer::new(size.0, size.1), size));
            }
            let Some((cpu, _)) = renderer.as_mut() else { return };
            pixels.resize(size.0 as usize * size.1 as usize * 4, 0);
            // The renderer keeps what it was given until reset: without, each
            // frame draws over the last.
            cpu.reset();
            cpu.render(|painter| painter.append_scene(scene.clone(), kurbo::Affine::IDENTITY), &mut pixels);
            if let Some(context) = canvas
                .get_context("2d")
                .ok()
                .flatten()
                .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
                && let Ok(image) = web_sys::ImageData::new_with_u8_clamped_array_and_sh(Clamped(&pixels), size.0, size.1)
            {
                let _ = context.put_image_data(&image, 0.0, 0.0);
            }
            shown = Some(Shown { scene, size });
            next();
        }));
        if let (Some(window), Some(first)) = (web_sys::window(), tick.borrow().as_ref()) {
            let _ = window.request_animation_frame(first.as_ref().unchecked_ref());
        }
    }
}
