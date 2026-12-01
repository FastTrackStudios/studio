//! `studio`'s integration tests, one binary (`cargo nextest run -p studio`).
//! Each module is the test file of its name: `cargo nextest run
//! -p studio -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod app;
mod common;
mod gestures;
mod keys;
mod layout;
mod library;
mod lights;
mod midi_editor;
mod old_live_doc;
mod old_session_sync;
mod progress;
mod recording_together;
mod rerenders;
mod seeing;
mod signal;
mod socket_session;
mod threads;
mod together;
mod two_processes;
mod two_studios;
