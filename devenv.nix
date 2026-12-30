# Studio's dev environment. devenv-fleet's `rust` module (devenv.yaml) gives
# the toolchain, mold, just and the kache wrapper; nothing here may set
# RUSTFLAGS, CARGO_TARGET_DIR or CARGO_HOME. CI enters this same shell:
# `devenv shell -- <cmd>`.
#
# kache: every crate's key holds the build-script output and the variables
# a build script says it reads. So the window's needs are given as the few
# variables only their readers read (openssl-sys reads OPENSSL_*; nothing
# reads STUDIO_WINDOW_LIBRARY_PATH but `just studio`), never as `packages`:
# a package's dev output would join PKG_CONFIG_PATH, which alsa-sys's
# build script watches, and every crate above it would miss.
{ pkgs, lib, inputs, ... }:
let
  linux = pkgs.stdenv.isLinux;
  # What the window loads at run time (dlopen), not at build time: winit's
  # Wayland and X11, wgpu's Vulkan and GL, fontconfig for Blitz's fonts
  # (fontique's `fontconfig-dlopen`), and D-Bus for the system's file dialogs
  # (rfd asks the desktop portal; without it none opens).
  windowLibraries = lib.optionals linux (with pkgs; [
    wayland
    libxkbcommon
    vulkan-loader
    libGL
    mesa
    fontconfig
    freetype
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
    dbus
  ]);
  pkgsDx = import inputs.nixpkgs-dx { inherit (pkgs.stdenv) system; };
  # C++ in the browser's wasm (Luau, for the lighting effects on the web):
  # libc++ 18 (the wasm clang's version) and wasi-libc, built for wasm.
  # luau-web (features/lighting/effects) links them with its own C++
  # exception runtime; every variable below is the wasm target's only.
  wasm = pkgs.pkgsCross.wasi32;
  wasmClang = pkgs.llvmPackages_18.clang-unwrapped;
in
{
  # The web app is built with `dx bundle --platform web`: dx must be the
  # version of the dioxus crate in Cargo.lock (nix/dx.nix).
  fleet.dioxus.package = pkgsDx.callPackage ./nix/dx.nix { };

  # The sound card (features/engine/devices/sound-card) is cpal, which links
  # ALSA on Linux and finds it with pkg-config. Today's Studio adds the same.
  # On Linux it also links PipeWire (cpal's `pipewire` host), whose bindings
  # are generated at build time: libclang for bindgen.
  # cargo-nextest runs `just test`: each test in its own process, killed
  # past .config/nextest.toml's timeout, so a hang is red, not a stuck run.
  packages = with pkgs; [ pkg-config cargo-nextest ] ++ lib.optionals linux [ alsa-lib alsa-lib.dev pipewire pipewire.dev ];

  env = {
    # No incremental builds: each worktree's target/ holds about 19 GB of
    # incremental state, and kache can't cache it. This is the same as CI's.
    # Where it pays (the owner's main checkout, building interactively), a
    # `devenv.local.nix` with `env.CARGO_INCREMENTAL = lib.mkForce "1";`, or
    # `CARGO_INCREMENTAL=1 cargo …` for one command, turns it on.
    CARGO_INCREMENTAL = lib.mkDefault "0";
    # The window's loader (blitz-net) builds reqwest with native-tls:
    # openssl-sys finds OpenSSL here.
    OPENSSL_LIB_DIR = "${lib.getLib pkgs.openssl}/lib";
    OPENSSL_INCLUDE_DIR = "${lib.getDev pkgs.openssl}/include";
    SESSION_LAME_LIB = "${lib.getLib pkgs.lame}/lib";
    OPENSSL_NO_VENDOR = "1";
  } // lib.optionalAttrs pkgs.stdenv.isDarwin {
    # On a Mac, kache stores a linked program with a .dSYM it makes with
    # `dsymutil`, because our debug info is "unpacked": signal's test programs
    # took 7 to 11 minutes each, about 20 seconds of it compiling and linking,
    # and up to 1.2 GB stored. Not stored, a program is linked again where
    # kache would have restored it; every library is cached as before, and a
    # backtrace keeps its lines (read from the object files in target/).
    KACHE_CACHE_EXECUTABLES = lib.mkDefault "0";
  } // lib.optionalAttrs linux {
    # bindgen (pipewire-sys, libspa-sys) loads libclang from here.
    LIBCLANG_PATH = "${lib.getLib pkgs.llvmPackages.libclang}/lib";
    # libclang alone has no C library headers (inttypes.h): glibc's.
    BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${lib.getDev pkgs.glibc}/include";
    # The web build runs on Linux hosts only; keeping its wasm C++ toolchain
    # here spares macOS shells (airlock's iOS/macOS bundles) from building a
    # wasi cross toolchain they never use.
    # Read only by the `cc` crate compiling C++ for wasm32 (luau0-src) and by
    # luau-web's build script, so no other crate's kache key moves.
    CXX_wasm32_unknown_unknown = "${wasmClang}/bin/clang++";
    CXXFLAGS_wasm32_unknown_unknown = lib.concatStringsSep " " [
      "-nostdinc++"
      "-isystem ${lib.getDev wasm.llvmPackages_18.libcxx}/include/c++/v1"
      "-isystem ${lib.getDev wasm.wasilibc}/include/wasm32-wasip1"
      "-isystem ${wasmClang.lib}/lib/clang/${lib.versions.major wasmClang.version}/include"
      "-fexceptions"
      "-fwasm-exceptions"
    ];
    CXXSTDLIB_wasm32_unknown_unknown = "c++";
    LUAU_WEB_LIBCXX = "${wasm.llvmPackages_18.libcxx}/lib";
    LUAU_WEB_LIBC = "${wasm.wasilibc}/lib/wasm32-wasip1";
    # Put on the library path by `just studio` only (never the whole
    # shell's: rustc and the linker would see it too).
    STUDIO_WINDOW_LIBRARY_PATH = lib.makeLibraryPath windowLibraries;
    # Mesa's own Vulkan drivers (lavapipe, radeon, intel), from these
    # nixpkgs, so the window doesn't load the host's, built for a newer glibc.
    STUDIO_VK_ICD_DIR = "${pkgs.mesa}/share/vulkan/icd.d";
  };
}
