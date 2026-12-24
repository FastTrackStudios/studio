//! A host's hold on the editor shown: its keys, and what it has drawn
//! where, for a script or a test.

use std::cell::RefCell;
use std::rc::Rc;

use audio_editor::AudioKey;
use tool::Geometry;
use tool_host::host::Raw;

pub(crate) struct Served {
    pub key: Box<dyn Fn(AudioKey)>,
    pub geometry: Box<dyn Fn() -> Geometry>,
    pub feed: Box<dyn Fn(&Raw)>,
    pub sized: Box<dyn Fn((f64, f64))>,
}

/// The editor shown, if there is one.
#[derive(Clone, Default)]
pub struct AudioRemote(Rc<RefCell<Option<Rc<Served>>>>);

impl PartialEq for AudioRemote {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl AudioRemote {
    /// Out of the cell first: what's called may draw the editor, which
    /// serves again.
    fn served(&self) -> Option<Rc<Served>> {
        self.0.borrow().clone()
    }

    /// Whether an editor is shown.
    #[must_use]
    pub fn shown(&self) -> bool {
        self.0.borrow().is_some()
    }

    /// A key of the editor's, as the keymap runs it; false, none is shown.
    pub fn key(&self, key: AudioKey) -> bool {
        self.served().map(|served| (served.key)(key)).is_some()
    }

    /// What it draws, in its lanes' box: the items, the tracks.
    #[must_use]
    pub fn geometry(&self) -> Option<Geometry> {
        self.served().map(|served| (served.geometry)())
    }

    /// The pointer or the wheel, in its lanes' box.
    pub fn feed(&self, raw: &Raw) -> bool {
        self.served().map(|served| (served.feed)(raw)).is_some()
    }

    /// How big its lanes' box is, from a host that paints nothing and so
    /// never finds out.
    pub fn sized(&self, size: (f64, f64)) -> bool {
        self.served().map(|served| (served.sized)(size)).is_some()
    }

    pub(crate) fn serve(&self, served: Rc<Served>) {
        *self.0.borrow_mut() = Some(served);
    }

    /// The editor that served `mine` gone, unless another has served since.
    pub(crate) fn leave(&self, mine: &Rc<Served>) {
        let mut served = self.0.borrow_mut();
        if served.as_ref().is_some_and(|served| Rc::ptr_eq(served, mine)) {
            *served = None;
        }
    }
}
