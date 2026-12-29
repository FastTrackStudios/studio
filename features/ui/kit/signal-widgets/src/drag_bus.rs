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
}

impl Drag {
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
        self.active.set(Some(Drag { pointer, handler }));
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
            (drag.handler)(DragEvent::End);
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
        (drag.handler)(DragEvent::Move { x: p.x, y: p.y });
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
