//! `dynamics-dsp`'s integration tests, one binary (`cargo nextest run -p dynamics-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p dynamics-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

// The counting allocator the tests' `assert_no_alloc` reads: once per
// binary, counting only on the thread that asks.
dsp_core::install_counting_allocator!();

mod capture_release;
mod gain_law;
mod gate_engine;
mod golden;
mod model;
