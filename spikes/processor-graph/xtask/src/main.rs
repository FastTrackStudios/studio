//! `cargo xtask layout [--record | --rebuilds]`: the crate-layout check from
//! the style guide, shared by every workspace that follows it.

use std::{path::Path, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the workspace");
    match args.first().map(String::as_str) {
        Some("layout") => layout::main(root, &args[1..]),
        _ => {
            eprintln!("usage: cargo xtask layout [--record | --rebuilds]");
            ExitCode::from(2)
        }
    }
}
