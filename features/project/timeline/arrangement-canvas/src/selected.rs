//! Which items this person has selected, for what reads the lanes from
//! outside (the accessibility tree). The selection is drawn over the items
//! (presence's pages, [`crate::Overlay`]), not in them, so the lanes are
//! never built again for a click; this says it apart.

use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// The guids ([`crate::Shown::id`]) of the items selected, shared between
/// whoever follows the selection and the canvas.
#[derive(Clone, Default)]
pub struct Selected(Rc<RefCell<HashSet<Arc<str>>>>);

impl PartialEq for Selected {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Selected {
    #[must_use]
    pub fn new() -> Selected {
        Selected::default()
    }

    /// These and nothing else.
    pub fn set(&self, ids: HashSet<Arc<str>>) {
        *self.0.borrow_mut() = ids;
    }

    /// The guids selected now.
    #[must_use]
    pub fn now(&self) -> Ref<'_, HashSet<Arc<str>>> {
        self.0.borrow()
    }
}
