//! The player on sound packs made here: what every setting does to the
//! sound, to the frame.

// The one global allocator of the test program (a program has one): the
// allocation test counts through it.
architect::rt::count_allocations!();

mod by_hand;
mod conformance;
mod cost;
mod edits;
mod file;
mod follower;
mod keyboard;
mod no_alloc;
mod real_packs;
mod settings;
mod strikes;
mod support;
mod turns;
