//! What is worked out from an edit group's detected events, apart from
//! the engine: pure functions of events, names and numbers.
//!
//! - [`flags`]: false doubles (a key track firing twice; another class's
//!   bleed on a class sharing its lane).
//! - [`key_from_events`]: where a class's key track heard nothing, its
//!   events as MIDI notes made from the signal tracks' sure events.
//! - [`notes`]: events as MIDI notes on their class's note, and which
//!   tracks are MIDI views of the events.
//! - [`note_map`]: the hand's class↔note map over the learned one.
//! - [`ids`]: a take's tag, the take ids an event gets, and the audit.
//! - [`reads`]: the compact reads (event lists, bars, slice speeds, a
//!   quantize's detail, the zones apart).
//! - [`level`]: each class's events toward their median, as gain changes.
//!
//! Ported from old Studio's `engine-edit` (`hit_flags.rs`,
//! `trigger_from_mics.rs`, `edit_reads.rs`, `drum_map_set.rs`, `hits.rs`,
//! `hits_midi.rs`, `drum_level.rs` at `6985ad98f`) with their tests. The
//! drum words those had as code are preset data here.

pub mod flags;
pub mod ids;
pub mod key_from_events;
pub mod level;
pub mod note_map;
pub mod notes;
pub mod reads;
