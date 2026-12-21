//! A REAPER extension serving `timeline-notes.draft` to the plug-ins REAPER
//! hosts (`docs/specs/reaper-timeline-notes.md`).
//!
//! REAPER's CLAP host answers none of our ids, so a plug-in finds this
//! interface through REAPER's API: `GetFunc("FTS_TimelineNotesForClap")`,
//! which this extension registers. Called with the plug-in's own
//! `clap_host`, it returns the same `fts_host_timeline_notes` table Session's
//! host returns from `get_extension`; the table's lookup finds the
//! plug-in's track through REAPER (`clap_get_reaper_context`) and reads the
//! track's MIDI items and the tempo map.
//!
//! - [`read`]: REAPER's items and tempo markers to a `NotesTimeline` (pure).
//! - [`reaper`]: the REAPER functions it calls, fetched with `GetFunc`.
//! - `entry`: `ReaperPluginEntry`, the registered function, the lookup.

mod entry;
pub mod read;
pub mod reaper;

pub use entry::{API_NAME, ReaperPluginEntry, timeline_notes_for_clap};

#[cfg(test)]
mod tests;
