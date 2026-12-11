#!/usr/bin/env bash
# What a macOS build of Studio links from outside macOS: nothing.
#
#   scripts/desktop/macos-libs.sh config        # -> the cargo config to build with
#   scripts/desktop/macos-libs.sh guard <bin>   # repoint, then refuse /nix/store
#
# `config` writes target/macos-libs/config.toml and prints its path: pass it
# to cargo (`cargo build --config "$(…/macos-libs.sh config)"`). Its linker
# (target/macos-libs/repoint-clang: rustc takes a `-clang` name for a C
# compiler driver, not ld) repoints the dev shell's libiconv and libz at
# /usr/lib as it links, so a program is right before anything signs it. It overrides
# libz-sys's build script (its `links = "z"`) for aarch64-apple-darwin: link
# `z` from a folder holding only Xcode's macOS SDK `libz.tbd`, whose install
# name is /usr/lib/libz.1.dylib. Without it, `-lz` is resolved through the dev
# shell's NIX_LDFLAGS, where freetype and fontconfig put nixpkgs' zlib
# (`/nix/store/…-zlib-1.3.2/lib/libz.dylib`), which exists on no other Mac:
# the v26.11.2 .dmg was refused for it (studio#444). nixpkgs' apple-sdk has
# no libz.tbd, so the stub is Xcode's, found with the system xcrun outside the
# shell's DEVELOPER_DIR/SDKROOT, its targets rewritten for the dev shell's
# older ld64, which calls Xcode 27's `arm64e.x1-macos` a "malformed file"
# and falls back to the store's zlib: the arm64, arm64e and x86_64 macOS
# targets older SDKs list. Only libz is in that folder: nothing else the
# link searches for is found there.
#
# `guard` is a copy's check (just studio-connect-ableton-mac), also run by CI's
# Apple builds on the binary it links: libiconv (the dev shell links its own)
# and libz are part of macOS, so a store copy of either is repointed at
# /usr/lib; anything else from /nix/store fails here, not at launch on
# another Mac. It edits <bin> in place: give it the copy that ships.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

case "${1:-}" in
config)
    sdk="$(env -u DEVELOPER_DIR -u SDKROOT /usr/bin/xcrun --sdk macosx --show-sdk-path)"
    [ -f "$sdk/usr/lib/libz.tbd" ] || { echo "ERROR: no libz.tbd in $sdk (is Xcode installed?)" >&2; exit 1; }
    dir="$ROOT/target/macos-libs"
    mkdir -p "$dir/lib"
    rm -f "$dir/lib/libz.tbd"
    perl -0pe 's/targets:(\s*)\[[^\]]*\]/targets:$1\[ arm64-macos, arm64e-macos, x86_64-macos \]/g' \
        "$sdk/usr/lib/libz.tbd" > "$dir/lib/libz.tbd"
    grep -q "install-name: *'/usr/lib/libz.1.dylib'" "$dir/lib/libz.tbd" \
        || { echo "ERROR: $sdk/usr/lib/libz.tbd is not /usr/lib/libz.1.dylib's stub" >&2; exit 1; }
    # The linker: cc, then the guard's repointing on what it wrote, signed
    # again ad hoc (arm64 runs nothing unsigned, build scripts included).
    # `dx bundle` signs the program right after linking it, so a store
    # libiconv can't be repointed later, as `guard` does for a copy.
    cat > "$dir/repoint-clang" <<'LINK'
#!/usr/bin/env bash
set -euo pipefail
cc "$@"
out=a.out
while [ $# -gt 0 ]; do [ "$1" = -o ] && out="$2"; shift; done
changed=0
for lib in $(otool -L "$out" 2>/dev/null | awk 'NR>1 && $1 ~ /^\/nix\/store\/.*\/(libiconv\.2|libz\.1)\.dylib$/ {print $1}'); do
    install_name_tool -change "$lib" "/usr/lib/$(basename "$lib")" "$out" 2>/dev/null
    changed=1
done
[ "$changed" = 0 ] || codesign --force --sign - "$out" 2>/dev/null
LINK
    chmod +x "$dir/repoint-clang"
    cat > "$dir/config.toml" <<EOF
# Written by scripts/desktop/macos-libs.sh: zlib from the macOS SDK, and a
# linker that repoints the dev shell's libiconv at macOS's.
[target.aarch64-apple-darwin]
linker = "$dir/repoint-clang"
[target.aarch64-apple-darwin.z]
rustc-link-lib = ["z"]
rustc-link-search = ["native=$dir/lib"]
EOF
    echo "$dir/config.toml"
    ;;
guard)
    bin="${2:?usage: macos-libs.sh guard <binary>}"
    name="$(basename "$bin")"
    for lib in $(otool -L "$bin" | awk 'NR>1 && $1 ~ /^\/nix\/store\// {print $1}'); do
        case "$lib" in
            */libiconv.2.dylib) install_name_tool -change "$lib" /usr/lib/libiconv.2.dylib "$bin" ;;
            */libz.1.dylib) install_name_tool -change "$lib" /usr/lib/libz.1.dylib "$bin" ;;
            *) ;;
        esac
    done
    if otool -L "$bin" | awk 'NR>1' | grep -q '/nix/store/'; then
        echo "ERROR: $name links libraries from /nix/store:" >&2
        otool -L "$bin" | grep '/nix/store/' >&2
        exit 1
    fi
    echo "$name links nothing from /nix/store:"
    otool -L "$bin" | awk 'NR>1 {print "  " $1}'
    ;;
*)
    echo "usage: $0 config | guard <binary>" >&2
    exit 2
    ;;
esac
