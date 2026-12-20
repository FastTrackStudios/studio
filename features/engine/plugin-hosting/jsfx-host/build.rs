//! Builds the vendored ysfx (`ysfx/`, its FTS-PATCH.md says from where) and
//! the part of WDL it runs on: EEL2, JSFX's language, compiled to native code
//! as REAPER compiles it (WDL's own code generator: aarch64's in C, x86-64's
//! in the GAS port ysfx ships), without graphics.

use std::path::Path;

const YSFX: &[&str] = &[
    "ysfx",
    "ysfx_config",
    "ysfx_midi",
    "ysfx_reader",
    "ysfx_parse",
    "ysfx_parse_menu",
    "ysfx_preset",
    "ysfx_audio_wav",
    "ysfx_audio_flac",
    "ysfx_utils",
    "ysfx_utils_fts",
    "ysfx_api_eel",
    "ysfx_gmem",
    "ysfx_api_reaper",
    "ysfx_api_file",
    "ysfx_api_gfx",
    "ysfx_eel_utils",
    "ysfx_preprocess",
];

const EEL2: &[&str] = &[
    "nseel-caltab",
    "nseel-cfunc",
    "nseel-compiler",
    "nseel-eval",
    "nseel-lextab",
    "nseel-ram",
    "nseel-yylex",
];

/// What every part is compiled with (ysfx's CMake: `cmake.ysfx.txt`, `cmake.wdl.txt`).
fn defines(build: &mut cc::Build) -> &mut cc::Build {
    build
        .define("YSFX_NO_GFX", None)
        .define("YSFX_NO_FTS", None)
        .define("WDL_FFT_REALSIZE", "8")
        .define("WDL_LINEPARSE_ATOF", "ysfx_wdl_atof")
        .define("NSEEL_ATOF", "ysfx_wdl_atof")
        .define("_FILE_OFFSET_BITS", "64")
        .include("ysfx/include")
        .include("ysfx/sources")
        .include("ysfx/thirdparty/WDL/source")
        .include("ysfx/thirdparty/dr_libs")
        // WDL's types want a signed char; ARM's is unsigned.
        .flag_if_supported("-fsigned-char")
        // Third-party code: its warnings are upstream's.
        .warnings(false)
}

fn main() {
    let root = Path::new("ysfx");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=ysfx");

    let mut c = cc::Build::new();
    defines(&mut c);
    for name in EEL2 {
        c.file(root.join("thirdparty/WDL/source/WDL/eel2").join(format!("{name}.c")));
    }
    c.file(root.join("thirdparty/WDL/source/WDL/fft.c"));
    // x86-64 runs EEL2's code generator in assembly; aarch64's is C inside
    // nseel-compiler.c.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        c.file(root.join("sources/eel2-gas/sources/asm-nseel-x64-sse.S"));
    }
    c.compile("eel2");

    let mut cpp = cc::Build::new();
    defines(&mut cpp).cpp(true).std("c++17");
    for name in YSFX {
        cpp.file(root.join("sources").join(format!("{name}.cpp")));
    }
    cpp.compile("ysfx");
}
