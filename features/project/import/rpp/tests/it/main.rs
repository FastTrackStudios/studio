//! `rpp`'s integration tests, one binary (`cargo nextest run -p rpp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p rpp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod chunk_tree_fidelity;
mod combine_rpl;
mod combine_trimmed;
mod corpus;
mod diff_setlist_sync;
mod fixed_lanes;
mod fixture_roundtrip;
mod full_project_audit;
mod item_take_roundtrip;
mod organize_project;
mod perf_guardrails;
mod roundtrip;
mod setlist_concatenation;
mod setlist_real_rpl;
mod tempo_map_advanced;
mod tmp_fidelity;
mod vst3_header_roundtrip;
