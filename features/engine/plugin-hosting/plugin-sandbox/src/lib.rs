//! Running a plug-in, of any format, in a process of its own, so one that
//! crashes or hangs can't stop the show.
//!
//! - [`region`]: the memory a block crosses in, mapped by the engine and
//!   the child, read and written only as atomic words.
//! - [`SandboxedProcessor`]: the sound the engine's graph holds. Each block
//!   is handed to the child and waited for, spinning, up to a fixed
//!   deadline. A block the child is late with passes the sound dry, and the
//!   child gets no new block until it has caught up; a child that has died
//!   ([`Watch::die`]) leaves its slot passing dry.
//! - [`serve`]: the child's block loop: each block posted, run through
//!   its plug-in's processor (whatever its format), its sound written back.
//! - [`wire`]: what the engine and a child say over the child's pipes
//!   (parameters, state, editor, lifecycle, latency), one small message
//!   each; [`child::run`]: the child answering them, every instance of one
//!   plug-in of any format, until its pipe closes.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod child;
mod host;
pub mod launch;
mod leftovers;
pub mod region;
mod sandboxed;
pub mod serve;
pub mod urgency;
pub mod wake;
pub mod wire;

pub use crate::{
    host::{MOST_PROCESSES, PROCESSES_SETTING, Wait, most_processes_from},
    host::{SandboxHost, Setup},
    leftovers::remove_leftovers,
    sandboxed::{Latencies, SandboxedProcessor, Watch},
};

#[cfg(test)]
mod tests;
