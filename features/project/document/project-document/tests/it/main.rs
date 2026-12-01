//! `project-document`'s integration tests, one binary (`cargo nextest run -p project-document`).
//! Each module is the test file of its name: `cargo nextest run
//! -p project-document -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod collaboration;
mod conformance;
mod old_live_doc;
mod old_session_sync;
mod sync;
