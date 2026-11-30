# Studio's dev environment. devenv-fleet's `rust` module (devenv.yaml) gives
# the toolchain, mold, just and the kache wrapper; nothing here may set
# RUSTFLAGS, CARGO_TARGET_DIR or CARGO_HOME. CI enters this same shell:
# `devenv shell -- <cmd>`.
{ pkgs, ... }:
{
  # The sound card (features/engine/devices/sound-card) is cpal, which links
  # ALSA on Linux and finds it with pkg-config. Today's Studio adds the same.
  packages = with pkgs; [
    pkg-config
    alsa-lib
    alsa-lib.dev
  ];
}
