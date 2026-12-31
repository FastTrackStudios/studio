//! A page of the look's pack painted by Frame straight into the window's
//! scene: a Blitz custom widget, so it's drawn on the GPU with everything
//! else, at the size layout gives its element.
//!
//! [`Page`] mounts one on an `<object>` element (dioxus-native's custom
//! widgets). Each render hands the widget what it draws through a shared
//! [`PageState`] (the pages, the page's name, its fields, what fills its
//! slots) and moves the element's `data-drawn` attribute, which tells Blitz
//! to paint it again. The widget paints the page at the element's laid-out
//! size, so a view that doesn't know its own size (a docked mixer) still
//! gets its page laid out to fit: [`Page`]'s `onsize` says what that size
//! came to, for what is placed over the page (its hit areas).
//!
//! A drawing is kept while nothing it depends on changes: a render that
//! hands the same fields at the same size paints nothing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native_dom::CustomWidgetAttr;
use kurbo::Affine;
use theme::pages::{Canvas, Pages, SlotAt, Values};

/// Paints one slot of a page onto a canvas.
pub type Paint = Rc<dyn Fn(&mut dyn Canvas, &SlotAt<'_>)>;

/// What fills a page's slots, with a name for what it paints (a waveform's
/// hash): two painters with one name paint the same thing.
#[derive(Clone)]
pub struct Slots {
    pub name: String,
    pub paint: Paint,
}

impl PartialEq for Slots {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Slots {
    /// Slots left empty.
    #[must_use]
    pub fn none() -> Slots {
        Slots {
            name: String::new(),
            paint: Rc::new(|_, _| {}),
        }
    }
}

/// One page among those a [`Stack`] draws, and where.
#[derive(Clone, PartialEq)]
pub struct Placed {
    pub role: String,
    /// Its top left in the widget, logical px.
    pub at: (f64, f64),
    pub size: (f64, f64),
    pub values: Values,
    pub slots: Slots,
}

/// What a widget draws, set by its component each render.
#[derive(Clone, PartialEq)]
struct Drawing {
    pages: Pages,
    /// A slot's ink when it names none.
    ink: peniko::Color,
    what: What,
}

#[derive(Clone, PartialEq)]
enum What {
    /// One page, as large as the widget.
    Whole { role: String, values: Values, slots: Slots },
    /// Pages in their places, the first under the rest.
    Stack(Vec<Placed>),
}

impl Drawing {
    fn paint(&self, scene: &mut anyrender::Scene, room: (f64, f64), scale: f64) {
        let mut one = |role: &str, size: (f64, f64), at: Affine, values: &Values, slots: &Slots| {
            self.pages.paint(
                role,
                size,
                values,
                &mut frame::theme::runtime::AnyRender(&mut *scene),
                at,
                self.ink,
                &mut |canvas, slot| (slots.paint)(canvas, slot),
            );
        };
        match &self.what {
            What::Whole { role, values, slots } => one(role, room, Affine::scale(scale), values, slots),
            What::Stack(placed) => {
                for page in placed {
                    let at = Affine::scale(scale) * Affine::translate(page.at);
                    one(&page.role, page.size, at, &page.values, &page.slots);
                }
            }
        }
    }
}

/// Told when the page's size changes, once something asks to be.
type Resized = Rc<RefCell<Option<Rc<dyn Fn((f64, f64))>>>>;

/// The widget: Frame paints its pages into the scene Blitz asks for.
struct PageWidget {
    state: Rc<RefCell<Option<Drawing>>>,
    /// The size it last painted at, logical px.
    size: Rc<Cell<(f64, f64)>>,
    /// Told when that size changes.
    resized: Resized,
    /// The last drawing: what it was drawn from, at what size.
    kept: Option<(Drawing, (u32, u32), anyrender::Scene)>,
}

impl blitz_dom::Widget for PageWidget {
    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        let Some(state) = self.state.borrow().clone() else {
            return anyrender::Scene::new();
        };
        if let Some((drawn, size, scene)) = &self.kept
            && *drawn == state
            && *size == (width, height)
        {
            return scene.clone();
        }
        let logical = (f64::from(width) / scale, f64::from(height) / scale);
        let mut scene = anyrender::Scene::new();
        state.paint(&mut scene, logical, scale);
        if self.size.replace(logical) != logical
            && let Some(told) = self.resized.borrow().clone()
        {
            told(logical);
        }
        self.kept = Some((state, (width, height), scene.clone()));
        scene
    }
}

/// A page of the pack, painted by Frame into the window's scene, filling
/// the box `style` gives it.
///
/// Its children are placed over the page (its hit areas, as boxes with the
/// names scripts find them by). `onsize` is told the size layout gave it,
/// when that differs from what it was told last.
#[component]
pub fn Page(
    pages: Pages,
    role: String,
    values: Values,
    #[props(default = peniko::Color::WHITE)] ink: peniko::Color,
    #[props(default = Slots::none())] slots: Slots,
    #[props(default)] style: String,
    #[props(default)] onsize: Option<EventHandler<(f64, f64)>>,
    #[props(default)] children: Element,
) -> Element {
    let what = What::Whole { role, values, slots };
    use_drawn(Drawing { pages, ink, what }, &style, onsize, children)
}

/// Several pages of the pack in one widget, each where `placed` puts it: a
/// list whose rows are pages, which would otherwise be a widget a row.
#[component]
pub fn Stack(
    pages: Pages,
    placed: Vec<Placed>,
    #[props(default = peniko::Color::WHITE)] ink: peniko::Color,
    #[props(default)] style: String,
    #[props(default)] children: Element,
) -> Element {
    let what = What::Stack(placed);
    use_drawn(Drawing { pages, ink, what }, &style, None, children)
}

/// The element that draws `state`, `children` over it.
fn use_drawn(state: Drawing, style: &str, onsize: Option<EventHandler<(f64, f64)>>, children: Element) -> Element {
    let shared = use_hook(|| Rc::new(RefCell::new(None::<Drawing>)));
    let size = use_hook(|| Rc::new(Cell::new((0.0, 0.0))));
    let resized: Resized = use_hook(|| Rc::new(RefCell::new(None::<Rc<dyn Fn((f64, f64))>>)));
    // How many times what it draws has changed: the attribute that tells
    // Blitz to paint it again.
    let drawn = use_hook(|| Rc::new(Cell::new(0u64)));
    if shared.borrow().as_ref() != Some(&state) {
        *shared.borrow_mut() = Some(state);
        drawn.set(drawn.get() + 1);
    }
    // The size, told from paint (outside a render): back through the
    // runtime, so the handler runs as an event would.
    let mut told = use_signal(|| (0.0f64, 0.0f64));
    {
        let schedule = dioxus::dioxus_vdom::schedule_update_any();
        let scope = dioxus::dioxus_vdom::current_scope_id();
        let size = size.clone();
        *resized.borrow_mut() = Some(Rc::new(move |_| schedule(scope)));
        let now = size.get();
        if now != *told.peek() {
            told.set(now);
            if let Some(onsize) = onsize {
                onsize.call(now);
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let widget = use_hook({
        let (shared, size, resized) = (shared.clone(), size.clone(), resized.clone());
        move || {
            CustomWidgetAttr::new(PageWidget {
                state: shared,
                size,
                resized,
                kept: None,
            })
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    return rsx! {
        div {
            style: "position:relative; {style}",
            object {
                "data-drawn": "{drawn.get()}",
                data: widget,
                style: "position:absolute; left:0; top:0; width:100%; height:100%; display:block; pointer-events:none;",
            }
            {children}
        }
    };
    // In a browser (no custom widgets in dioxus-web): the page in a canvas
    // of its own, painted on the CPU when what it draws changes (web-canvas).
    #[cfg(target_arch = "wasm32")]
    {
        let widget = use_hook({
            let (shared, size, resized) = (shared.clone(), size.clone(), resized.clone());
            move || {
                web_canvas::Hosted::new(PageWidget {
                    state: shared,
                    size,
                    resized,
                    kept: None,
                })
            }
        });
        let _ = &drawn;
        rsx! {
            div {
                style: "position:relative; {style}",
                web_canvas::WidgetCanvas { widget, style: "position:absolute; left:0; top:0; display:block; pointer-events:none;" }
                {children}
            }
        }
    }
}

/// Someone else who has a thing open: who, as a row tags them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    pub name: String,
    pub initials: String,
    /// 0 to 359.
    pub hue: u16,
}

/// How wide one [`HereTag`] is, with the gap before it.
pub const HERE_W: f64 = 23.0;

/// `who`'s tag on the row of what they have open: the theme's
/// `presence.tag` page, their name when pointed at.
#[component]
pub fn HereTag(who: Here) -> Element {
    let look = theme::current::use_look();
    let values = Values::new()
        .text("person.name", &who.name)
        .text("person.initials", &who.initials)
        .color("person.color", theme::pages::person_color(who.hue))
        .flag("person.is_me", false)
        .flag("person.active", true);
    rsx! {
        div { "data-here": "{who.name}", title: "{who.name}", style: "flex:0 0 auto; margin-left:3px; pointer-events:none;",
            Page { pages: look.pages.clone(), role: "presence.tag", values, style: "width:20px; height:12px;" }
        }
    }
}
