#!/usr/bin/env bash
# Build Studio for Linux as an AppImage: the installer attached to the
# release's GitHub Release, and what scripts/install.sh installs.
#
# Studio is apps/studio (the cargo package `studio-app`, its program
# `Studio`, run as `studio`), drawn by Blitz (`--features native`), with
# its engine beside it: `daw-extension`, which the app finds next to its
# own program (apps/studio/docs/development.md, "The engine"). Beside them,
# Signal's rig engine (`rig-extension`, the Rig window's) and its headphone
# mixer (`signal-phones`, which the rig starts from beside its own program).
# And `studio-mcp`, Studio's MCP for an agent (crates/studio-connect/mcp),
# which finds the running app by its control socket: `<AppImage> mcp` runs
# it (AppRun hands it the rest of the arguments).
#
#   scripts/desktop/linux.sh     # -> target/desktop/Studio-<version>-linux-x86_64.AppImage
#
# Runs on THEBATTLESHIP (x86_64 NixOS runner), inside the repo's dev shell.
# Called by the `linux` job of .github/workflows/desktop.yml; a human can run
# it by hand.
#
# WHY AN APPIMAGE (the one format we ship): one file, no install step, runs
# on any recent distro without root or a package manager, and its --version
# can be smoke-tested without a display. A .deb would need dpkg and fits one
# family; a tarball has no desktop entry or icon. A binary built in a Nix
# shell is the catch: its interpreter and library paths point into
# /nix/store, which exists on no other machine. So this script
#   - copies every shared library the binary needs into the AppDir, except
#     the graphics stack (GL / EGL / Vulkan loader / DRM / GBM) which has to
#     come from the user's driver, and glibc itself, which comes from the
#     user's system;
#   - rewrites the interpreter to the standard /lib64/ld-linux-x86-64.so.2
#     and the RUNPATH to $ORIGIN, so nothing points at /nix/store;
#   - computes the newest glibc symbol version any bundled file asks for
#     (the AppImage's floor), prints it and refuses to build over
#     MAX_GLIBC, so a toolchain bump that raises the floor is noticed here.
#
# Env (all optional):
#   VERSION     X.Y.Z (default: `release.sh version`: the stamped release
#               version, else [workspace.package]). Exported to the build as
#               FTS_RELEASE_VERSION, which only fts-version reads: the
#               binary's --version and Settings say it, the desktop entry's
#               X-AppImage-Version and the file name are written from it
#               here, and no workspace crate recompiles for it.
#   OUT_DIR     default target/desktop
#   PROFILE     cargo profile (default release-fast)
#   MAX_GLIBC   highest glibc symbol version accepted (default 2.42: what the Nix toolchain
#               builds against today; a ratchet, so a toolchain bump that raises
#               the floor fails here instead of on a user's machine)
#   SKIP_BUILD  1 reuses $CARGO_TARGET_DIR (or target)/$PROFILE/<bin>
set -euo pipefail

app=studio
# The cargo target, and the name it runs under: Linux names a window's app
# after its program.
crate=studio-app; built=Studio; bin=studio; title=Studio; features="--no-default-features --features native"
# The engine: its crate and program, beside the app's in the bundle.
engine_crate=daw-extension; engine_bin=daw-extension
# The rig engine and its mixer: their crates and programs, beside the engine.
rig_crates=(-p rig-extension -p guitar); rig_bins=(rig-extension signal-phones)
# The agent's MCP: its crate and program.
mcp_crate=studio-mcp; mcp_bin=studio-mcp
# TODO(monorepo): Studio's own icon, in apps/studio, once it has one.
icon=crates/studio-engine/engine/engine-host/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png
comment="Sets, charts, lighting and the DAW, in one app"
categories="AudioVideo;Audio;Music;"

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
VERSION="${VERSION:-$(bash scripts/release.sh version)}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version '$VERSION' is not X.Y.Z" >&2; exit 2; }
export FTS_RELEASE_VERSION="$VERSION"
OUT_DIR="${OUT_DIR:-$ROOT/target/desktop}"
PROFILE="${PROFILE:-release-fast}"
MAX_GLIBC="${MAX_GLIBC:-2.42}"
ARCH=x86_64
mkdir -p "$OUT_DIR"
OUT="$OUT_DIR/$title-$VERSION-linux-$ARCH.AppImage"

# Re-run inside the devenv shell (the one checks.yml builds the workspace in),
# then with the packaging tools added from the same nixpkgs the flake is
# locked to (not whatever `nixpkgs` is today).
if [ -z "${DESKTOP_IN_SHELL:-}" ]; then
    exec devenv shell -- env DESKTOP_IN_SHELL=1 bash "$0" "$@"
fi
if [ -z "${DESKTOP_IN_TOOLS:-}" ]; then
    rev="$(python3 -c "import json;print(json.load(open('flake.lock'))['nodes']['nixpkgs']['locked']['rev'])" 2>/dev/null || true)"
    pk="nixpkgs"; [ -n "$rev" ] && pk="github:NixOS/nixpkgs/$rev"
    exec nix shell "$pk#patchelf" "$pk#squashfsTools" "$pk#binutils" "$pk#curl" "$pk#coreutils" \
        --command env DESKTOP_IN_TOOLS=1 bash "$0" "$@"
fi

# ── Build ───────────────────────────────────────────────────────────────────
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/$PROFILE/$built"
ENGINE="${CARGO_TARGET_DIR:-$ROOT/target}/$PROFILE/$engine_bin"
RIG_BINS=()
for b in "${rig_bins[@]}"; do RIG_BINS+=("${CARGO_TARGET_DIR:-$ROOT/target}/$PROFILE/$b"); done
MCP="${CARGO_TARGET_DIR:-$ROOT/target}/$PROFILE/$mcp_bin"
if [ "${SKIP_BUILD:-}" = 1 ]; then
    echo "=== SKIP_BUILD=1: reusing $BIN, $ENGINE, ${RIG_BINS[*]} and $MCP ==="
else
    # Four builds: the app's --no-default-features is not the engine's, and
    # the rig's own invocation keeps cargo from unifying its features into
    # the engine's (the Justfile's _rig-build, the same set); the MCP
    # shares nothing with them.
    echo "=== cargo build --profile $PROFILE -p $engine_crate; ${rig_crates[*]}; -p $mcp_crate; -p $crate $features ==="
    cargo build --profile "$PROFILE" -p "$engine_crate"
    cargo build --profile "$PROFILE" "${rig_crates[@]}" "${rig_bins[@]/#/--bin=}"
    cargo build --profile "$PROFILE" -p "$mcp_crate"
    # shellcheck disable=SC2086
    cargo build --profile "$PROFILE" -p "$crate" $features
fi
[ -x "$BIN" ] || { echo "ERROR: the build produced no $BIN" >&2; exit 1; }
[ -x "$ENGINE" ] || { echo "ERROR: the build produced no $ENGINE" >&2; exit 1; }
[ -x "$MCP" ] || { echo "ERROR: the build produced no $MCP" >&2; exit 1; }
for b in "${RIG_BINS[@]}"; do
    [ -x "$b" ] || { echo "ERROR: the build produced no $b" >&2; exit 1; }
done

# ── The AppDir ──────────────────────────────────────────────────────────────
WORK="$(mktemp -d -p "$OUT_DIR" .appdir.XXXXXX)"   # on the build disk, not /tmp
trap 'rm -rf "$WORK"' EXIT
AD="$WORK/$title.AppDir"
mkdir -p "$AD/usr/bin" "$AD/usr/lib" "$AD/usr/share/applications" "$AD/usr/share/icons/hicolor/256x256/apps"
cp "$BIN" "$AD/usr/bin/$bin"
chmod u+w "$AD/usr/bin/$bin"
# The engine beside the app.
cp "$ENGINE" "$AD/usr/bin/$engine_bin"
chmod u+w "$AD/usr/bin/$engine_bin"
# The rig engine and its mixer, beside it.
for b in "${RIG_BINS[@]}"; do
    cp "$b" "$AD/usr/bin/"
    chmod u+w "$AD/usr/bin/$(basename "$b")"
done
# The agent's MCP.
cp "$MCP" "$AD/usr/bin/$mcp_bin"
chmod u+w "$AD/usr/bin/$mcp_bin"
# Every program of the bundle.
PROGRAMS=("$AD/usr/bin/$bin" "$AD/usr/bin/$engine_bin" "$AD/usr/bin/$mcp_bin")
for b in "${rig_bins[@]}"; do PROGRAMS+=("$AD/usr/bin/$b"); done

# Not bundled: the user's graphics stack (driver-matched), and glibc itself.
excluded() {
    case "$1" in
        libGL.so*|libGLX*|libGLdispatch*|libOpenGL*|libEGL*|libGLESv*|libvulkan*|libdrm*|libgbm*) return 0 ;;
        libc.so*|libm.so*|libdl.so*|libpthread.so*|librt.so*|libresolv.so*|libutil.so*|libmvec.so*|libanl.so*|libBrokenLocale.so*|libthread_db.so*|libnsl.so*|libnss_*|ld-linux*) return 0 ;;
        *) return 1 ;;
    esac
}

# Every library the binary needs, transitively (ldd already walks it).
declare -A seen=()
: > "$WORK/needed-excluded.txt"
while read -r name arrow path _; do
    if [ "$arrow" != "=>" ]; then
        # A NEEDED entry spelled as an absolute path is listed without an arrow.
        case "$name" in /*) path="$name" ;; *) continue ;; esac
    fi
    name="$(basename "$name")"   # the loader is listed by its full path
    [ -f "${path:-}" ] || continue
    if excluded "$name"; then echo "$name" >> "$WORK/needed-excluded.txt"; continue; fi
    [ -z "${seen[$name]:-}" ] || continue
    seen[$name]=1
    cp -L "$path" "$AD/usr/lib/$name"
    chmod u+w "$AD/usr/lib/$name"
done < <(for p in "$BIN" "$ENGINE" "${RIG_BINS[@]}" "$MCP"; do ldd "$p"; done)
echo "=== bundled ${#seen[@]} libraries; taken from the host at run time: $(sort -u "$WORK/needed-excluded.txt" | tr '\n' ' ')==="

# Nothing may point into /nix/store.
for p in "${PROGRAMS[@]}"; do
    # shellcheck disable=SC2016 # $ORIGIN is for the dynamic loader, not the shell
    patchelf --set-interpreter /lib64/ld-linux-x86-64.so.2 --set-rpath '$ORIGIN/../lib' "$p"
done
for f in "$AD"/usr/lib/*; do
    # shellcheck disable=SC2016
    patchelf --set-rpath '$ORIGIN' "$f" 2>/dev/null || true
done
# A few libraries (libsoup's libsqlite3) list a NEEDED entry by absolute
# /nix/store path; the bundle holds that file under its base name.
for f in "${PROGRAMS[@]}" "$AD"/usr/lib/*; do
    readelf -d "$f" 2>/dev/null | sed -n 's/.*Shared library: \[\(\/[^]]*\)\].*/\1/p' | while read -r abs; do
        [ -e "$AD/usr/lib/$(basename "$abs")" ] || { echo "ERROR: $f needs $abs, which is not in the bundle" >&2; exit 1; }
        patchelf --replace-needed "$abs" "$(basename "$abs")" "$f"
    done
done
if grep -rl '/nix/store' "$AD/usr/bin" "$AD/usr/lib" >/dev/null 2>&1; then
    # Strings baked into a binary (build paths in panic messages) are fine;
    # ELF dynamic metadata is not.
    for f in "${PROGRAMS[@]}" "$AD"/usr/lib/*; do
        if readelf -d "$f" 2>/dev/null | grep -E 'RPATH|RUNPATH|NEEDED' | grep -q '/nix/store'; then
            echo "ERROR: $f still names /nix/store in its dynamic section" >&2
            exit 1
        fi
        if readelf -l "$f" 2>/dev/null | grep -q 'interpreter: /nix/store'; then
            echo "ERROR: $f still has a /nix/store interpreter" >&2
            exit 1
        fi
    done
fi

# The glibc symbol versions a file REQUIRES (its "Version References"); the ones
# it defines (a glibc component bundled by mistake) do not count.
glibc_refs() { objdump -p "$1" 2>/dev/null | sed -n '/Version References/,$p' | grep -o 'GLIBC_[0-9][0-9.]*' || true; }

# The floor: the newest GLIBC_x.y symbol version any bundled ELF requires.
floor="$(for f in "${PROGRAMS[@]}" "$AD"/usr/lib/*; do
        glibc_refs "$f"
    done | sed 's/GLIBC_//' | sort -uV | tail -1)"
echo "=== glibc floor of this AppImage: ${floor:-none} (limit $MAX_GLIBC) ==="
if [ -n "$floor" ] && [ "$(printf '%s\n%s\n' "$floor" "$MAX_GLIBC" | sort -V | tail -1)" != "$MAX_GLIBC" ]; then
    echo "ERROR: needs glibc $floor, over the limit $MAX_GLIBC: it would not start on the distros we claim." >&2
    echo "       Files that require GLIBC_$floor:" >&2
    for f in "${PROGRAMS[@]}" "$AD"/usr/lib/*; do
        if glibc_refs "$f" | grep -qx "GLIBC_$floor"; then echo "         $(basename "$f")"; fi
    done | head -20 >&2
    exit 1
fi
echo "$floor" > "$OUT_DIR/$title-glibc-floor.txt"

# ── Desktop entry, icon, AppRun ─────────────────────────────────────────────
slug="app.fasttrackstudio.$app"
cat > "$AD/$slug.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=$title
Comment=$comment
Exec=$bin
Icon=$slug
Categories=$categories
Terminal=false
X-AppImage-Version=$VERSION
DESKTOP
cp "$AD/$slug.desktop" "$AD/usr/share/applications/$slug.desktop"
if command -v convert >/dev/null 2>&1; then
    convert "$icon" -resize 256x256 "$AD/$slug.png"
else
    cp "$icon" "$AD/$slug.png"
fi
cp "$AD/$slug.png" "$AD/usr/share/icons/hicolor/256x256/apps/$slug.png"
cp "$AD/$slug.png" "$AD/.DirIcon"

cat > "$AD/AppRun" <<APPRUN
#!/bin/sh
# The Vulkan loader finds a driver through XDG_DATA_DIRS' vulkan/icd.d; make
# sure the usual system directories are in it.
HERE="\$(dirname "\$(readlink -f "\$0")")"
export XDG_DATA_DIRS="\${XDG_DATA_DIRS:+\$XDG_DATA_DIRS:}/usr/local/share:/usr/share"
# \`<AppImage> mcp …\`: Studio's MCP for an agent, on stdio.
if [ "\${1:-}" = mcp ]; then
    shift
    exec "\$HERE/usr/bin/$mcp_bin" "\$@"
fi
exec "\$HERE/usr/bin/$bin" "\$@"
APPRUN
chmod +x "$AD/AppRun"

# ── Pack ────────────────────────────────────────────────────────────────────
# An AppImage is the type2 runtime (a small static ELF that mounts or extracts
# the squashfs behind it) with the AppDir's squashfs appended: what
# `appimagetool` does, without needing it (nixpkgs dropped it). The runtime is
# a pinned upstream release, checked against its sha256.
RUNTIME_URL="https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
RUNTIME_SHA256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
RT_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/fts-appimage"
RT="$RT_DIR/runtime-x86_64-20251108"
mkdir -p "$RT_DIR"
if ! { [ -f "$RT" ] && echo "$RUNTIME_SHA256  $RT" | sha256sum -c --status; }; then
    curl -fsSL --retry 3 -o "$RT.part" "$RUNTIME_URL"
    echo "$RUNTIME_SHA256  $RT.part" | sha256sum -c --status \
        || { echo "ERROR: the AppImage runtime does not match its pinned sha256" >&2; rm -f "$RT.part"; exit 1; }
    mv "$RT.part" "$RT"
fi
mksquashfs "$AD" "$WORK/app.squashfs" -root-owned -noappend -comp zstd -Xcompression-level 15 -no-xattrs -quiet
rm -f "$OUT"
cat "$RT" "$WORK/app.squashfs" > "$OUT"
chmod +x "$OUT"
echo "=== done: $OUT ($(du -h "$OUT" | cut -f1)) ==="
echo "appimage=$OUT"
