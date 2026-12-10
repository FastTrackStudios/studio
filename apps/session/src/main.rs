//! `session`: the coordinator (`docs/apps.md`). Setlists, songs, charts,
//! the timeline and its playback, and the show link hosted: where its set
//! plays, for Ignition (`--follow-session`) and Signal to follow. Studio's
//! library launched as Session ([`studio::launch::Product::Session`])
//! until Session has crates of its own.

fn main() -> std::process::ExitCode {
    studio::launch::main_as(studio::launch::Product::Session)
}
