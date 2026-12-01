//! `signal-view`'s integration tests, one binary (`cargo nextest run -p signal-view`).
//! Each module is the test file of its name: `cargo nextest run
//! -p signal-view -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod editor;
mod look;
mod readme;
