//! `light-show-authoring`'s integration tests, one binary (`cargo nextest run -p light-show-authoring`).
//! Each module is the test file of its name: `cargo nextest run
//! -p light-show-authoring -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod portability;
mod profile_binding;
mod show_cue_list;
mod show_is_portable;
mod show_triggers;
