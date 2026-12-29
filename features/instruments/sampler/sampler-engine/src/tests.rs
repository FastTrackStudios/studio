// The one global allocator of the test program (a program has one): the
// allocation tests of `no_alloc`, `parameters`, `real_time` count through it.
architect::rt::count_allocations!();

mod conformance;
mod no_alloc;
mod parameters;
mod passage;
mod play;
mod real_time;
mod support;
