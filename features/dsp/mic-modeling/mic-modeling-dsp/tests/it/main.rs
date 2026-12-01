//! `mic-modeling-dsp`'s integration tests, one binary (`cargo nextest run -p mic-modeling-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p mic-modeling-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod divide;
mod engine;
mod mic;
