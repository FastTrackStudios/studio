// The one global allocator of the test program (a program has one): the
// allocation tests of `no_alloc`, `parallel`, `slot` count through it.
architect::rt::count_allocations!();

mod conformance;
mod no_alloc;
mod parallel;
mod play;
mod rack;
mod slot;
