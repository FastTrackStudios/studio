//! An AAF or DAWproject file converted to a REAPER project: the tracks (with
//! DAWproject's folders, colours and mixer state) and the clips each carries.
//! Moved unchanged from `project-conversion`; today's AAF conversion yields
//! the tracks and no items, as its test records.

#[cfg(feature = "aaf")]
mod aaf;
#[cfg(feature = "dawproject")]
mod dawproject;

#[cfg(feature = "aaf")]
pub use aaf::aaf_to_rpp;
#[cfg(feature = "dawproject")]
pub use dawproject::dawproject_to_rpp;

#[cfg(test)]
mod tests;
