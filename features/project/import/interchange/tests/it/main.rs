//! `interchange`'s integration tests, one binary (`cargo nextest run -p interchange`).
//! Each module is the test file of its name: `cargo nextest run
//! -p interchange -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod aaf_fixture_summary;
mod dawproject_parse_fixtures;
mod dawproject_round_trip;
mod integration;
