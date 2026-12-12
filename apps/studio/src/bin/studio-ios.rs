//! `studio-ios`: Studio on a phone. The same program as `studio`
//! ([`studio::launch`]) built with the `phone` feature, under the executable
//! name the iPhone app has always had, so its dx output
//! (`target/dx/studio-ios/<profile>/ios/Studio.app`) and TestFlight's
//! signing stay as they were.

fn main() -> std::process::ExitCode {
    studio::launch::main()
}
