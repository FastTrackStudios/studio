//! `pro-tools`'s integration tests, one binary (`cargo nextest run -p pro-tools`).
//! Each module is the test file of its name: `cargo nextest run
//! -p pro-tools -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod fixture_summary;
mod folder_hierarchy;
mod parse_fixtures;
mod round_trip;
mod round_trip_full;
