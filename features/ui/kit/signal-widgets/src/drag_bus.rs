//! Drags that keep going after the pointer leaves the control.
//!
//! Blitz has no pointer capture, and no `position: fixed` (it lays out as
//! `absolute`): a control's "drag shield" — a full-screen layer that owns the
//! pointer while a drag is live — only covers the nearest positioned
//! ancestor, typically the panel the knob sits in. Leave that box and the
//! knob stops following; release outside it and the drag is stuck on.
//!
//! The bus moves the shield's job to the app root, which every pointer event
//! bubbles to: a control [`begin`](DragBus::begin)s a drag with a handler, and
//! the root forwards each move and the release to it
//! ([`DragBus::root_move`] / [`DragBus::root_up`]) wherever in the window the
//! pointer is. Only a release ends a drag: the button state a move carries
//! is not reliable here (a check on it ended every drag on its first move).

use std::rc::Rc;

use dioxus::prelude::*;

/// What the root forwards to the control holding the drag.
#[derive(Clone, Copy, Debug)]
pub enum DragEvent {
    /// The pointer moved; client (window) coordinates.
    Move { x: f64, y: f64 },
    /// The drag is over.
    End,
}

type Handler = Rc<dyn Fn(DragEvent)>;

/// The app root's drag forwarder. `Copy`: a signal handle.
#[derive(Clone, Copy)]
pub struct DragBus {
    active: Signal<Option<Drag>>,
}

/// A drag that is on.
#[derive(Clone)]
struct Drag {
    /// Whose moves it hears. `None`: anyone's.
    pointer: Option<i32>,
    handler: Handler,
    /// Kept in the control's scope (an event handler runs in its own
    /// component's), so it goes with the control. The bus outlives both: a
    /// foot changes the patch, and the macro held isn't there any more. Its
    /// handler writes signals that went with it, which panics the app.
    control: CopyValue<()>,
}

impl Drag {
    fn tell(&self, event: DragEvent) {
        if self.control.try_peek().is_ok() {
            (self.handler)(event);
        }
    }

    fn is_of(&self, event: &PointerEvent) -> bool {
        self.pointer.is_none_or(|pointer| pointer == event.pointer_id())
    }
}

impl DragBus {
    /// Provide a bus for everything below the calling component — call it in
    /// the root component, and wire [`root_move`](Self::root_move) /
    /// [`root_up`](Self::root_up) onto the root element.
    pub fn provide() -> Self {
        use_context_provider(|| Self { active: Signal::new(None) })
    }

    /// The bus above, if the host provides one.
    #[must_use]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }

    /// Start a drag: `handler` receives every move until the release.
    pub fn begin(self, handler: impl Fn(DragEvent) + 'static) {
        self.start(None, Rc::new(handler));
    }

    /// Start a drag of `pointer`: another finger on the screen neither moves
    /// nor ends it.
    pub fn begin_of(self, pointer: i32, handler: impl Fn(DragEvent) + 'static) {
        self.start(Some(pointer), Rc::new(handler));
    }

    fn start(mut self, pointer: Option<i32>, handler: Handler) {
        self.end();
        self.active.set(Some(Drag {
            pointer,
            handler,
            control: CopyValue::new(()),
        }));
    }

    /// A drag is live.
    #[must_use]
    pub fn dragging(&self) -> bool {
        self.active.read().is_some()
    }

    /// End the live drag, if any.
    pub fn end(mut self) {
        let drag = self.active.write().take();
        if let Some(drag) = drag {
            drag.tell(DragEvent::End);
            drag.control.manually_drop();
        }
    }

    /// The root element's `onpointermove`. A live drag owns the pointer:
    /// the move's default is prevented, or a finger dragging a knob in a
    /// scrolling panel would scroll the panel too (Blitz pans on a finger's
    /// move unless a handler prevents it).
    pub fn root_move(self, e: &PointerEvent) {
        let drag = self.active.read().clone();
        let Some(drag) = drag.filter(|drag| drag.is_of(e)) else { return };
        e.prevent_default();
        let p = e.client_coordinates();
        drag.tell(DragEvent::Move { x: p.x, y: p.y });
    }

    /// The root element's `onpointerup` — and its `onpointercancel`: a
    /// touch the system took back (a notification, a gesture) ends the drag
    /// just as a release does.
    pub fn root_up(self, e: &PointerEvent) {
        if self.active.read().as_ref().is_some_and(|drag| drag.is_of(e)) {
            self.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use dioxus::dioxus_vdom::{NoOpMutations, ScopeId};

    use super::*;

    thread_local! {
        static BUS: Cell<Option<DragBus>> = const { Cell::new(None) };
        static ENDS: Cell<u32> = const { Cell::new(0) };
        static SHOWN: Cell<bool> = const { Cell::new(true) };
    }

    #[component]
    fn Root() -> Element {
        BUS.set(Some(DragBus::provide()));
        rsx! {
            if SHOWN.get() {
                Held {}
            }
        }
    }

    /// A control a finger is on, as a macro's cell is.
    #[component]
    fn Held() -> Element {
        let active = use_signal(|| false);
        let bus = DragBus::try_use().expect("a bus");
        use_hook(|| {
            bus.begin(move |event| {
                let mut active = active;
                active.set(matches!(event, DragEvent::Move { .. }));
                if matches!(event, DragEvent::End) {
                    ENDS.set(ENDS.get() + 1);
                }
            });
        });
        rsx! {}
    }

    /// A control held, `while_held`, then moved and let go.
    fn held(while_held: impl FnOnce(&mut VirtualDom)) {
        ENDS.set(0);
        SHOWN.set(true);
        let mut dom = VirtualDom::new(Root);
        dom.rebuild_in_place();
        while_held(&mut dom);
        let bus = BUS.take().expect("the screen's bus");
        dom.in_scope(ScopeId::ROOT, || {
            let drag = bus.active.peek().clone().expect("a drag");
            drag.tell(DragEvent::Move { x: 1.0, y: 1.0 });
            bus.end();
            assert!(!bus.dragging());
        });
    }

    #[test]
    fn a_control_is_told_its_drag_is_over() {
        held(|_| {});
        assert_eq!(ENDS.get(), 1);
    }

    #[test]
    fn a_control_gone_while_its_held_is_told_nothing() {
        held(|dom| {
            SHOWN.set(false);
            dom.mark_dirty(ScopeId::APP);
            dom.render_immediate(&mut NoOpMutations);
        });
        assert_eq!(ENDS.get(), 0);
    }
}
