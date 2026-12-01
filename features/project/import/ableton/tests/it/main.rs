//! `ableton`'s integration tests, one binary (`cargo nextest run -p ableton`).
//! Each module is the test file of its name: `cargo nextest run
//! -p ableton -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod ableton_fixture_summary;
mod ableton_parse_fixtures;
