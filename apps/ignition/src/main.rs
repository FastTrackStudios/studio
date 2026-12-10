//! `ignition`: the lights alone (`docs/apps.md`). Each song's session and
//! light show loaded, no track audio, the timeline locked to Ableton's,
//! the busk, sACN out, the 3D stage and the lights link: Studio's library
//! launched as Ignition ([`studio::launch::Product::Ignition`]) until
//! Ignition has crates of its own.

fn main() -> std::process::ExitCode {
    studio::launch::main_as(studio::launch::Product::Ignition)
}
