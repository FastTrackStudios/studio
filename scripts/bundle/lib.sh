# What every scripts/bundle/*.sh shares (sourced, not run).
#
# The app builds are `dx bundle`, configured in each app's Dioxus.toml; these
# scripts only add what dx doesn't do. dx is dioxus-cli 0.8.0-alpha.3, the
# version of the dioxus the workspace locks. The rewrite's dev shell carries
# none (a `dx` on PATH may be another program: airlock's is deno's), so:
# $DX if set; else the patched one the host keeps a gcroot to
# (~/.local/state/gcroots/dx-<version>-patched: the one kache's wrapper
# works with; an unpatched dx compiles everything from scratch); else `dx`
# on PATH when it is that dioxus-cli; else one in the nix store (old
# Studio's and keyflow's dev shells hold one there; maybe unpatched).

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DX_VERSION="0.8.0-alpha.3"

# The commit a bundle is built from, for crash reports (telemetry embeds it
# when it compiles). Release bundles only: a dev build says "dev".
FTS_COMMIT="${FTS_COMMIT:-$(git -C "$ROOT" rev-parse --short=12 HEAD 2>/dev/null || echo dev)}"
export FTS_COMMIT

# Every iPhone app's answer to App Store Connect's encryption question
# (Info.plist's ITSAppUsesNonExemptEncryption), here and nowhere else. The apps
# encrypt their own connections (iroh's TLS), so before anything wider than
# internal testing the owner decides whether "false" (exempt) stands.
NON_EXEMPT_ENCRYPTION="${NON_EXEMPT_ENCRYPTION:-false}"

# Re-run the calling script inside the checkout's dev shell (Rust 1.99.1,
# kache), unless it already is.
enter_dev_shell() {
    if [ "${DEVENV_ROOT:-}" != "$ROOT" ]; then
        command -v devenv >/dev/null || { echo "no devenv on this host" >&2; exit 1; }
        exec devenv --quiet shell -- bash "$0" "$@"
    fi
}

# The OTLP ingest key every shipped build carries, exported as
# FTS_OTLP_INGEST_KEY: `telemetry` embeds it when it compiles
# (telemetry::setup::BAKED_INGEST_KEY), so every install sends its spans and
# crash reports to otel.fasttrackstudio.app out of the box. It can only write
# telemetry. Never committed, never printed. In order: FTS_OTLP_INGEST_KEY if
# already set; else the file $FTS_OTLP_INGEST_KEY_FILE (default
# ~/.config/fts/otlp-ingest-key; mode 0600 or 0400, or it is not read); else
# the macOS keychain item "fts-otlp-ingest-key". With none, the bundle is
# built without it and exports nothing (said once): the build does not fail.
# Rotating it: docs/telemetry.md.
load_ingest_key() {
    if [ -n "${FTS_OTLP_INGEST_KEY:-}" ]; then
        export FTS_OTLP_INGEST_KEY
        return 0
    fi
    local file="${FTS_OTLP_INGEST_KEY_FILE:-$HOME/.config/fts/otlp-ingest-key}" mode key=""
    if [ -f "$file" ]; then
        mode="$(stat -c %a "$file" 2>/dev/null || stat -f %Lp "$file")"
        case "$mode" in
            400 | 600) key="$(tr -d ' \r\n' < "$file")" ;;
            *) echo "warning: $file is mode $mode, not 0600: not read" >&2 ;;
        esac
    fi
    if [ -z "$key" ] && command -v security >/dev/null 2>&1; then
        key="$(security find-generic-password -s fts-otlp-ingest-key -w 2>/dev/null || true)"
    fi
    if [ -n "$key" ]; then
        export FTS_OTLP_INGEST_KEY="$key"
    else
        unset FTS_OTLP_INGEST_KEY
        echo "warning: no OTLP ingest key (FTS_OTLP_INGEST_KEY, $file, or keychain item fts-otlp-ingest-key): this bundle will export no telemetry" >&2
    fi
}

# The dx to bundle with, on stdout.
find_dx() {
    local candidate
    local patched="$HOME/.local/state/gcroots/dx-$DX_VERSION-patched/bin/dx"
    for candidate in "${DX:-}" "$patched" "$(command -v dx || true)" /nix/store/*-dioxus-cli-"$DX_VERSION"/bin/dx; do
        [ -n "$candidate" ] && [ -x "$candidate" ] || continue
        if "$candidate" --version 2>/dev/null | grep -q "^dioxus $DX_VERSION"; then
            case "$candidate" in "${DX:-}" | "$patched") ;; *) echo "warning: $candidate may be an unpatched dx (no gcroot at $patched): kache won't be used" >&2 ;; esac
            echo "$candidate"
            return 0
        fi
    done
    echo "no dioxus-cli $DX_VERSION: set DX to one (old Studio's dev shell has it: devenv shell -- which dx)" >&2
    return 1
}

# [workspace.package] version, X.Y.Z: what dx writes as the app's version.
workspace_version() {
    awk '/^\[workspace.package\]/{p=1;next} /^\[/{p=0} p && /^version *=/{gsub(/[" ]/,"",$0); sub(/version=/,"",$0); print; exit}' "$ROOT/Cargo.toml"
}

# The version every app of the family shows (CalVer YY.M.MICRO, docs/apps.md
# "Versions"), on iOS, Mac, Linux and web alike. One source, no app has its
# own: VERSION if set, else the tag's version that `release.sh stamp` left in
# .release-version, else the committed [workspace.package] version.
app_version() {
    if [ -n "${VERSION:-}" ]; then echo "$VERSION"
    elif [ -s "$ROOT/.release-version" ]; then tr -d ' \n' < "$ROOT/.release-version"
    else workspace_version
    fi
}

# Build visualizer-3d (the 3D stage's own program) and put it where Dioxus.toml's
# `external_bin` names it: target/bundle/visualizer-3d-<target triple>. dx builds
# only the app's own package; it copies this beside the app's program.
#   build_visualizer_3d <profile> <triple> [cargo args…]
build_visualizer_3d() {
    local profile="$1" triple="$2"
    shift 2
    cargo build --profile "$profile" -p visualizer-3d "$@"
    mkdir -p "$ROOT/target/bundle"
    cp "$ROOT/target/$profile/visualizer-3d" "$ROOT/target/bundle/visualizer-3d-$triple"
}

# Build the plug-in hosting's helpers and put them where Dioxus.toml's
# `external_bin` names them, as visualizer-3d: target/bundle/<name>-<triple>.
# The engine runs them from beside its own program
# (`studio_assembly::effects::helper`): `sandboxed-plugin`, a plug-in in a
# sandbox of its own (and the VST3 scan), and `clap-scan`, the CLAP scan.
#   build_plugin_helpers <profile> <triple> [cargo args…]
build_plugin_helpers() {
    local profile="$1" triple="$2"
    shift 2
    cargo build --profile "$profile" -p sandboxed-plugin -p clap-host --bin sandboxed-plugin --bin clap-scan "$@"
    mkdir -p "$ROOT/target/bundle"
    for helper in sandboxed-plugin clap-scan; do
        cp "$ROOT/target/$profile/$helper" "$ROOT/target/bundle/$helper-$triple"
    done
}

# The rig's frame faces (what Signal draws each block with: the routing
# grid's previews and the FX row's editors), generated by `plugin-faces` and
# staged where apps/signal/Dioxus.toml's `resources` names them:
# target/bundle/signal-frame/rig-faces (faces.json, the .frame files and
# catalogs). dx puts it under the app's own resources (macOS's
# Contents/Resources/signal-frame), where `signal-live-view` looks.
# plugin-faces runs on the host (the generator is not the app).
#   build_signal_faces
build_signal_faces() {
    local gen="$ROOT/target/bundle/signal-frame-gen" out="$ROOT/target/bundle/signal-frame"
    rm -rf "$gen" "$out"
    mkdir -p "$gen" "$out"
    cargo run -q --release -p plugin-faces -- "$gen"
    [ -s "$gen/rig-faces/faces.json" ] || { echo "ERROR: plugin-faces wrote no rig-faces/faces.json" >&2; return 1; }
    cp -R "$gen/rig-faces" "$out/rig-faces"
    rm -rf "$gen"
    echo "signal faces: $(find "$out/rig-faces" -type f | wc -l | tr -d ' ') files, $(du -sh "$out" | cut -f1)"
}
