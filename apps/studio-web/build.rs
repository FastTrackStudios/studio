//! The split build's one link flag (docs/web.md, "The page in chunks").
//!
//! wasm-split zeroes, in the first download, every piece of data only a
//! chunk uses. wasm-ld merges string sections (Rust's `format!` templates
//! among them) and shares their tails: a template the first download uses
//! can be the end of one only a chunk uses, and zeroing that one makes the
//! first download's `format!` write nothing. At `-O0` wasm-ld merges no
//! strings (code is still optimised: that's LTO's `--lto-O`, apart). It is
//! passed to this binary's link only, so no dependency's flags (or cache
//! keys) change.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
    let split = std::env::var_os("CARGO_FEATURE_SPLIT").is_some();
    if wasm && split {
        println!("cargo::rustc-link-arg-bins=-O0");
    }
}
