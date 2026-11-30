# Studio for a Home Manager user: `homeManagerModules.studio` (also the
# default), for any flake that uses Home Manager (a den aspect imports it in
# its `homeManager`).
#
#   imports = [ inputs.studio.homeManagerModules.default ];
#   programs.studio = {
#     enable = true;
#     service.enable = true;      # keep Studio running in the desktop session
#     autoUpdate.enable = true;   # follow the newest release between rebuilds
#   };
#
# - `package` (this flake's `studio` at the pinned revision) is the floor: a
#   fresh machine, or one whose update never ran, runs it.
# - `autoUpdate`: a timer asks GitHub for the newest `studio-v*` release and,
#   when it is not the one installed, fetches that tag's `#studio`. The
#   release pushed it to fasttrackstudio.cachix.org (the desktop workflow's
#   nix job), so this downloads it rather than building it. It is checked
#   (`studio --version` must run) before it becomes `current`, a GC root at
#   $XDG_STATE_HOME/studio/current; the one before stays as `previous`
#   (`studio-update --rollback` goes back to it). No flake.lock moves and
#   no rebuild runs for a release.
# - The `studio` command, the desktop entry and the service run `current`
#   when there is one, else `package`.
# - A running Studio is not stopped for an update: the new one starts at its
#   next launch, unless `autoUpdate.restart` (the service, when it is idle).
{ self, ... }:
{
  flake.homeManagerModules =
    let
      module =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.studio;
          state = "${config.xdg.stateHome}/studio";
          # The newest installed: `current` when an update has run, else the
          # pinned package.
          launcher = pkgs.writeShellScriptBin "studio" ''
            if [ -x "${state}/current/bin/studio" ]; then
              exec "${state}/current/bin/studio" "$@"
            fi
            exec ${lib.getExe cfg.package} "$@"
          '';
          update = pkgs.writeShellApplication {
            name = "studio-update";
            runtimeInputs = with pkgs; [
              coreutils
              curl
              jq
              systemd
            ];
            text = ''
              # studio-update             fetch and switch to the newest release
              # studio-update --check     say whether there is a newer one
              # studio-update --rollback  go back to the one before
              # The system's nix (a NixOS profile, a nix-darwin or a
              # single-user install), as `nix` on the command line is.
              export PATH="$PATH:/run/current-system/sw/bin:/nix/var/nix/profiles/default/bin:$HOME/.nix-profile/bin"
              state="${state}"
              mkdir -p "$state"
              # Point link $1 at store path $2, in one step.
              point() { ln -sfn "$2" "$state/$1.new" && mv -T "$state/$1.new" "$state/$1"; }
              if [ "''${1:-}" = --rollback ]; then
                [ -e "$state/previous" ] || { echo "studio-update: nothing to go back to" >&2; exit 1; }
                prev="$(readlink -f "$state/previous")" cur="$(readlink -f "$state/current")"
                prev_tag="$(cat "$state/previous-tag" 2>/dev/null || true)" cur_tag="$(cat "$state/tag" 2>/dev/null || true)"
                point current "$prev"
                point previous "$cur"
                echo "$prev_tag" >"$state/tag"
                echo "$cur_tag" >"$state/previous-tag"
                echo "studio-update: back to ''${prev_tag:-$prev}"
                exit 0
              fi
              # The newest release (pre-releases included, as Studio's own
              # updater counts them), by the GitHub API's newest first.
              tag="$(curl -fsSL --retry 3 ''${GITHUB_TOKEN:+-H "Authorization: Bearer $GITHUB_TOKEN"} \
                "https://api.github.com/repos/${cfg.autoUpdate.repository}/releases?per_page=20" \
                | jq -r '[.[] | select(.draft | not) | .tag_name | select(test("^studio-v[0-9]+\\.[0-9]+\\.[0-9]+$"))][0] // empty')"
              [ -n "$tag" ] || { echo "studio-update: no release found" >&2; exit 1; }
              have="$(cat "$state/tag" 2>/dev/null || true)"
              if [ "$tag" = "$have" ]; then
                echo "studio-update: $tag is installed"
                exit 0
              fi
              if [ "''${1:-}" = --check ]; then
                echo "studio-update: $tag is out (installed: ''${have:-the pinned package})"
                exit 0
              fi
              echo "studio-update: fetching $tag"
              nix build --no-write-lock-file \
                --extra-substituters https://fasttrackstudio.cachix.org \
                --extra-trusted-public-keys fasttrackstudio.cachix.org-1:r7v7WXBeSZ7m5meL6w0wttnvsOltRvTpXeVNItcy9f4= \
                --out-link "$state/candidate" "github:${cfg.autoUpdate.repository}/$tag#studio"
              new="$(readlink -f "$state/candidate")"
              # It runs, or it does not become current.
              "$new/bin/studio" --version >/dev/null \
                || { echo "studio-update: $tag does not start; keeping what is installed" >&2; rm -f "$state/candidate"; exit 1; }
              if [ -e "$state/current" ]; then
                point previous "$(readlink -f "$state/current")"
                cp "$state/tag" "$state/previous-tag" 2>/dev/null || true
              fi
              point current "$new"
              rm -f "$state/candidate"
              echo "$tag" >"$state/tag"
              echo "studio-update: $tag installed ($new)"
              ${lib.optionalString (cfg.autoUpdate.restart && cfg.service.enable) ''
                if systemctl --user -q is-active studio.service; then
                  systemctl --user restart studio.service
                  echo "studio-update: studio.service started again on $tag"
                fi
              ''}
            '';
          };
          session = pkgs.writeShellScript "studio-session" ''
            ${lib.getExe launcher} "$@"
            # Studio starts itself again (after a sign-in, in another org) by
            # starting a new copy and exiting: the service lasts as long as a
            # Studio of this account runs.
            while ${pkgs.procps}/bin/pgrep -u "$(id -u)" -x studio >/dev/null; do
              sleep 2
            done
          '';
        in
        {
          options.programs.studio = {
            enable = lib.mkEnableOption "Studio, FastTrackStudio's app for sets, charts, lighting and the DAW";
            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.studio;
              defaultText = lib.literalExpression "inputs.studio.packages.\${system}.studio";
              description = "The Studio run until an update has installed a newer one.";
            };
            service.enable = lib.mkEnableOption "Studio as a user service in the graphical session (always there for an agent's MCP)";
            autoUpdate = {
              enable = lib.mkEnableOption "following Studio's newest release between rebuilds";
              interval = lib.mkOption {
                type = lib.types.str;
                default = "15min";
                description = "How often to look for a newer release (a systemd time span).";
              };
              restart = lib.mkOption {
                type = lib.types.bool;
                default = false;
                description = "Start the service again on an update (else the new one starts at Studio's next launch).";
              };
              repository = lib.mkOption {
                type = lib.types.str;
                default = "FastTrackStudios/studio";
                description = "Where Studio is released (GitHub owner/repo).";
              };
            };
          };

          config = lib.mkIf cfg.enable (
            lib.mkMerge [
              {
                assertions = [
                  {
                    assertion = pkgs.stdenv.hostPlatform.system == "x86_64-linux";
                    message = "programs.studio: Studio's Nix package is x86_64-linux's (the Macs install the .dmg)";
                  }
                ];
                home.packages = [ launcher ] ++ lib.optional cfg.autoUpdate.enable update;
                xdg.desktopEntries.studio = {
                  name = "Studio";
                  comment = "Sets, charts, lighting and the DAW, in one app";
                  exec = "${lib.getExe launcher} %U";
                  icon = "${cfg.package}/share/icons/hicolor/1024x1024/apps/app.fasttrackstudio.studio.png";
                  categories = [
                    "AudioVideo"
                    "Audio"
                    "Music"
                  ];
                };
              }
              (lib.mkIf cfg.service.enable {
                systemd.user.services.studio = {
                  Unit = {
                    Description = "Studio, in the desktop session (its MCP for agents)";
                    PartOf = [ "graphical-session.target" ];
                    After = [ "graphical-session.target" ];
                  };
                  Service = {
                    ExecStart = "${session}";
                    Restart = "on-failure";
                    RestartSec = 5;
                  };
                  Install.WantedBy = [ "graphical-session.target" ];
                };
              })
              (lib.mkIf cfg.autoUpdate.enable {
                systemd.user.services.studio-update = {
                  Unit.Description = "Fetch Studio's newest release";
                  Unit.After = [ "network-online.target" ];
                  Service = {
                    Type = "oneshot";
                    ExecStart = lib.getExe update;
                  };
                };
                systemd.user.timers.studio-update = {
                  Unit.Description = "Look for a newer Studio release";
                  Timer = {
                    OnStartupSec = "2min";
                    OnUnitActiveSec = cfg.autoUpdate.interval;
                    RandomizedDelaySec = "1min";
                  };
                  Install.WantedBy = [ "timers.target" ];
                };
              })
            ]
          );
        };
    in
    {
      studio = module;
      default = module;
    };
}
