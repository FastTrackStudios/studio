//! `setlist-files`'s integration tests, one binary (`cargo nextest run -p setlist-files`).
//! Each module is the test file of its name: `cargo nextest run
//! -p setlist-files -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod conformance;
mod folders;
mod text;
