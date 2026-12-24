//! On wasm32 only: builds the C++ exception runtime (cxx/: libc++abi's
//! part of it, LLVM 18, and the wasm unwinder) and links libc++ and
//! wasi-libc from the dev shell (devenv.nix: `LUAU_WEB_LIBCXX`,
//! `LUAU_WEB_LIBC`). Luau itself is built by luau0-src with the shell's
//! `CXXFLAGS_wasm32_unknown_unknown`.

use std::env;

const ABI: &[&str] = &[
    "abort_message",
    "cxa_aux_runtime",
    "cxa_default_handlers",
    "cxa_exception",
    "cxa_exception_storage",
    "cxa_guard",
    "cxa_handlers",
    "cxa_personality",
    "cxa_vector",
    "cxa_virtual",
    "fallback_malloc",
    "private_typeinfo",
    "stdlib_exception",
    "stdlib_typeinfo",
];

fn main() {
    println!("cargo:rerun-if-changed=cxx");
    println!("cargo:rerun-if-env-changed=LUAU_WEB_LIBCXX");
    println!("cargo:rerun-if-env-changed=LUAU_WEB_LIBC");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        return;
    }
    let (Ok(libcxx), Ok(libc)) = (env::var("LUAU_WEB_LIBCXX"), env::var("LUAU_WEB_LIBC")) else {
        panic!("luau-web: LUAU_WEB_LIBCXX and LUAU_WEB_LIBC are unset; build for wasm in the dev shell (devenv.nix)");
    };

    let mut abi = cc::Build::new();
    abi.cpp(true)
        .std("c++20")
        .include("cxx/libcxxabi/include")
        .include("cxx/libcxx/src")
        .flag("-fwasm-exceptions")
        .warnings(false);
    for define in [
        "__USING_WASM_EXCEPTIONS__",
        "_LIBCXXABI_HAS_NO_THREADS",
        "_LIBCPP_HAS_NO_THREADS",
        "_LIBCXXABI_BUILDING_LIBRARY",
        "LIBCXXABI_NON_DEMANGLING_TERMINATE",
        "_LIBCPP_BUILDING_LIBRARY",
        "_LIBCPP_ENABLE_CXX17_REMOVED_UNEXPECTED_FUNCTIONS",
    ] {
        abi.define(define, None);
    }
    for file in ABI {
        abi.file(format!("cxx/libcxxabi/src/{file}.cpp"));
    }
    abi.compile("luau_web_cxxabi");

    cc::Build::new()
        .file("cxx/unwind_wasm.c")
        .flag("-fwasm-exceptions")
        .compile("luau_web_unwind");

    println!("cargo:rustc-link-search=native={libcxx}");
    println!("cargo:rustc-link-search=native={libc}");
    println!("cargo:rustc-link-lib=static=c");
}
