//! The look a window shows, switched while it runs.
//!
//! The window keeps its look in a signal and provides it as
//! [`CurrentLook`]; every view reads it with [`use_look`], so a switch
//! re-renders each view that reads it, once. A view with no provider above
//! it draws the default look ([`Look::fts`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;

use crate::look::Look;

/// The window's look: what [`use_look`] reads.
#[derive(Clone, Copy)]
pub struct CurrentLook(pub Signal<Arc<Look>>);

/// Which components read the look, in order: one entry per reading
/// component per render. A host that wants to count renders provides an
/// `Rc<LookReads>`.
#[derive(Debug, Default)]
pub struct LookReads(RefCell<Vec<(ScopeId, &'static std::panic::Location<'static>)>>);

impl LookReads {
    /// How many reads so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// Whether nothing has read the look.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    /// How often each component (by its scope, and where it reads the
    /// look) has read it since the `from`th read.
    #[must_use]
    pub fn since(&self, from: usize) -> BTreeMap<(ScopeId, String), u32> {
        let mut out = BTreeMap::new();
        for (scope, at) in self.0.borrow().iter().skip(from) {
            *out.entry((*scope, at.to_string())).or_insert(0) += 1;
        }
        out
    }
}

/// The look this component draws with. Reading it subscribes the
/// component, so it renders again when the window's look changes.
#[must_use]
#[track_caller]
pub fn use_look() -> Arc<Look> {
    let at = std::panic::Location::caller();
    let reads = try_use_context::<Rc<LookReads>>();
    let current = try_use_context::<CurrentLook>();
    if let Some(reads) = reads {
        reads.0.borrow_mut().push((dioxus::dioxus_vdom::current_scope_id(), at));
    }
    current.map_or_else(Look::fts, |current| current.0.read().clone())
}
