//! `strip-fader`'s integration tests, one binary (`cargo nextest run -p strip-fader`).
//! Each module is the test file of its name: `cargo nextest run
//! -p strip-fader -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

// The counting allocator the tests' `assert_no_alloc` reads: once per
// binary, counting only on the thread that asks.
architect::rt::count_allocations!();

mod automation;
mod conformance;
