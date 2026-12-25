// The one global allocator of the test program (a program has one): the
// allocation tests of `no_alloc`, `parallel`, `slot` count through it.
architect::rt::count_allocations!();

// The made-up blocks the patches' tests run.
#[path = "tests/patches/blocks.rs"]
mod blocks;
mod beside;
mod conformance;
mod no_alloc;
mod parallel;
mod play;
mod rack;
mod slot;
