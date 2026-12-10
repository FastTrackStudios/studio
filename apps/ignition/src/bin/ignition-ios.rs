//! `ignition-ios`: Ignition on a phone. The same program as `ignition`
//! built with the `phone` feature: its own engine, busk and stage playing
//! the library's shows, and linked to a desktop Ignition when asked.

fn main() -> std::process::ExitCode {
    studio::launch::main_as(studio::launch::Product::Ignition)
}
