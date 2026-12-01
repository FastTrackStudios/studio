//! `logic`'s integration tests, one binary (`cargo nextest run -p logic`).
//! Each module is the test file of its name: `cargo nextest run
//! -p logic -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod logic_fixture_summary;
mod parse_fixture;
