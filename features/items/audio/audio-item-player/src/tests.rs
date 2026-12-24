// The one global allocator of the test program (a program has one): the
// allocation tests of `no_alloc`, `streaming` count through it.
architect::rt::count_allocations!();

mod conformance;
mod keep_pitch;
mod no_alloc;
mod play;
mod streaming;
mod tuned;
