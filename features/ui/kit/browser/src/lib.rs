//! The browser Studio and Signal share (Logic 13's, the owner, 2026-12-16):
//! the sources down its left, a search with tag chips across its top, and
//! what's in the place it's at, a path bar over it to walk back up. A
//! Signal rig is walked rig, module, slot, block, preset; files folder by
//! folder. It follows the selection: what an inspector picks (a rig's
//! slot) takes it there ([`Focus`]), unless it's unlinked.
//!
//! What it shows comes from a [`Library`] each app provides; the browser
//! only draws it and says what was picked. [`model`] is plain data and
//! plain functions (tested); [`view`] draws it.

pub mod model;
pub mod view;

pub use model::{Act, Focus, Item, Kind, Libraries, Library, Order, Place, Query, Source, found, tags_of};
pub use view::{BrowseFocus, BrowseSet, BrowseStep, Browser, Setting};

#[cfg(test)]
mod tests;
