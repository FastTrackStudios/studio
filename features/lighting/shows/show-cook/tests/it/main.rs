//! `show-cook`'s integration tests, one binary (`cargo nextest run -p show-cook`).
//! Each module is the test file of its name: `cargo nextest run
//! -p show-cook -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod cook;
mod live;
mod live_items;
mod project;
