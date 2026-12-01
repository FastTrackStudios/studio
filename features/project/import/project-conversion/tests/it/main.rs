//! `project-conversion`'s integration tests, one binary (`cargo nextest run -p project-conversion`).
//! Each module is the test file of its name: `cargo nextest run
//! -p project-conversion -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod als_rpp_roundtrip;
mod convert;
mod interchange_to_rpp;
mod pt_playlists_to_lanes;
mod pt_rpp_roundtrip;
mod reaper_colour;
