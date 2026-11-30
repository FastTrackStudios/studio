# The desktop programs as Nix packages:
#
#   nix run github:FastTrackStudios/studio/<tag>          # Studio (the default)
#   nix run github:FastTrackStudios/studio/<tag>#studio -- mcp   # its MCP, on stdio
#   nix run .#engine-host                                 # Session's host
#
# `studio` is what the release's AppImage carries, built from source on
# this flake's pins: the app (apps/studio, `studio-app --features native`,
# drawn by Blitz), its engine (`daw-extension`), Signal's rig engine and
# headphone mixer (`rig-extension`, `signal-phones`) and the agent's MCP
# (`studio-mcp`), side by side in libexec/studio, where each finds the
# others (beside its own program). bin/studio does what the AppImage's
# AppRun does: the libraries Studio opens at run time (Vulkan, Wayland,
# X11, PipeWire), and `studio mcp …` for the MCP.
#
# The release builds it from the tag, unstamped, and pushes it to
# fasttrackstudio.cachix.org (.github/workflows/release-nix.yml), so a
# machine that installs the tag downloads it. Unstamped, it says the
# committed workspace version and is not a release build (fts-version):
# it checks for updates and never installs one (a Nix store is read-only;
# the fleet moves it by its flake input).
#
# Not the notarized/bundled release artifacts (scripts/desktop/*). The
# workspace is too large and build.rs-heavy for crane's dummy-src deps
# split (cargoArtifacts = null).
{ ... }:
{
  perSystem = { pkgs, lib, config, ... }:
    let
      # One version for the whole studio: the workspace's. The crates take it
      # with `version.workspace = true`, so the packages cannot drift from it.
      workspaceVersion = (builtins.fromTOML (builtins.readFile ../../../Cargo.toml)).workspace.package.version;

      # Reuse the toolchain's own GUI dep list (toolchain.nix already
      # assembled webkitgtk/gtk3/x11/vulkan for Linux, libiconv for
      # Darwin) instead of duplicating it — commonArgs.buildInputs alone
      # only carries openssl, which is enough for headless crates
      # (task-server) but not a wry/tao desktop window.
      guiArgs = {
        buildInputs = config.fts.buildInputs;
        # python3 explicitly: stylo's build.rs (nice-plug-dioxus/Blitz, a
        # transitive dep of the desktop GUI) shells out to `python3` and
        # needs it on PATH, not just linkable (same fix as fts-plugins in
        # reaper.nix).
        nativeBuildInputs = config.fts.nativeBuildInputs ++ [ pkgs.python3 ];
      };

      engine-host = config.fts.craneLib.buildPackage (config.fts.commonArgs // guiArgs // {
        pname = "engine-host";
        version = workspaceVersion;
        cargoArtifacts = null;
        cargoExtraArgs = "--package engine-host";
        doCheck = false;
        meta.mainProgram = "engine-host";
      });

      # What Studio opens at run time (dlopen) rather than links: the
      # renderer's (wgpu: Vulkan or GL, on Wayland or X11) and the audio's.
      runtimeLibs = with pkgs; [
        alsa-lib
        libGL
        libjack2
        libxkbcommon
        pipewire
        vulkan-loader
        wayland
        libx11
        libxcursor
        libxi
        libxrandr
        libxcb
      ];

      # The release's programs, as scripts/desktop/linux.sh builds them:
      # four builds, since the app's features are not the engine's and the
      # rig's own invocation keeps cargo from unifying its features into
      # the engine's (the Justfile's _rig-build).
      profile = "release-fast";
      programs = [ "daw-extension" "rig-extension" "signal-phones" "studio-mcp" ];
      studio = config.fts.craneLib.mkCargoDerivation (config.fts.commonArgs // guiArgs // {
        pname = "studio";
        version = workspaceVersion;
        cargoArtifacts = null;
        doCheck = false;
        # The package is the programs, not the build's target/.
        doInstallCargoArtifacts = false;
        nativeBuildInputs = guiArgs.nativeBuildInputs ++ [
          pkgs.makeWrapper
          pkgs.removeReferencesTo
          # What buildPackage does after its install: no store paths of the
          # vendored sources or the toolchain in the programs (panic
          # messages name both; they would be its runtime closure, about
          # 5 GB).
          config.fts.craneLib.removeReferencesToVendoredSourcesHook
          config.fts.craneLib.removeReferencesToRustToolchainHook
        ];
        # bindgen (libspa-sys, pipewire-sys) and openssl-sys, as the dev
        # shell finds them.
        LIBCLANG_PATH = config.fts.shellEnv.LIBCLANG_PATH;
        buildPhaseCargoCommand = ''
          cargo build --locked --offline --profile ${profile} -p daw-extension
          cargo build --locked --offline --profile ${profile} -p rig-extension -p guitar \
            --bin rig-extension --bin signal-phones
          cargo build --locked --offline --profile ${profile} -p studio-mcp
          cargo build --locked --offline --profile ${profile} -p studio-app \
            --no-default-features --features native
        '';
        installPhaseCommand = ''
          app=$out/libexec/studio
          mkdir -p $app $out/bin
          # Linux names a window's app after its program: `studio`, as
          # the AppImage has it.
          install -Dm755 target/${profile}/Studio $app/studio
          for p in ${lib.concatStringsSep " " programs}; do
            install -Dm755 target/${profile}/$p $app/$p
          done
          for p in $app/*; do
            # Only the libraries a program loads: the linker names every
            # GUI library of the toolchain (WebKitGTK too, which none uses).
            patchelf --shrink-rpath "$p"
            # bindgen's include path (libspa-sys), a string in the binary.
            remove-references-to -t ${pkgs.pipewire.dev} "$p"
          done
          cat >$out/bin/studio <<EOF
          #!${pkgs.runtimeShell}
          # The release's AppRun, for Nix: the Vulkan loader's drivers through
          # XDG_DATA_DIRS, the libraries Studio opens at run time, and
          # \`studio mcp …\` for the agent's MCP.
          export XDG_DATA_DIRS="\''${XDG_DATA_DIRS:+\$XDG_DATA_DIRS:}/run/opengl-driver/share:/usr/local/share:/usr/share"
          export LD_LIBRARY_PATH="/run/opengl-driver/lib:${lib.makeLibraryPath runtimeLibs}\''${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
          if [ "\''${1:-}" = mcp ]; then
              shift
              exec $app/studio-mcp "\$@"
          fi
          exec $app/studio "\$@"
          EOF
          chmod +x $out/bin/studio
          ln -s $app/studio-mcp $out/bin/studio-mcp

          icon=${../../../crates/studio-engine/engine/engine-host/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png}
          install -Dm444 $icon $out/share/icons/hicolor/1024x1024/apps/app.fasttrackstudio.studio.png
          mkdir -p $out/share/applications
          cat >$out/share/applications/app.fasttrackstudio.studio.desktop <<EOF
          [Desktop Entry]
          Type=Application
          Name=Studio
          Comment=Sets, charts, lighting and the DAW, in one app
          Exec=$out/bin/studio
          Icon=app.fasttrackstudio.studio
          Categories=AudioVideo;Audio;Music;
          Terminal=false
          EOF
        '';
        meta = {
          description = "Studio: sets, charts, lighting and the DAW, in one app";
          homepage = "https://github.com/FastTrackStudios/studio";
          platforms = [ "x86_64-linux" ];
          mainProgram = "studio";
        };
      });
    in
    {
      packages = {
        inherit engine-host;
      } // lib.optionalAttrs (pkgs.stdenv.hostPlatform.system == "x86_64-linux") {
        inherit studio;
        default = studio;
      };
    };
}
