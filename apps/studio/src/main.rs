//! `studio`: the program, all of it in the library ([`studio::launch`]),
//! so the phone's binary (`apps/studio-ios`) is the same program.

fn main() -> std::process::ExitCode {
    studio::launch::main()
}
