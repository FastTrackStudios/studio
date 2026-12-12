//! `session-ios`: Session on a phone. The same program as `session` built
//! with the `phone` feature: its own engine playing the setlists, and the
//! show link hosted for the apps that follow it.

fn main() -> std::process::ExitCode {
    studio::launch::main_as(studio::launch::Product::Session)
}
