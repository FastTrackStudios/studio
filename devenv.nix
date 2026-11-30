# Studio's dev environment. devenv-fleet's `rust` module (devenv.yaml) gives
# the toolchain, mold, just and the kache wrapper; nothing here may set
# RUSTFLAGS, CARGO_TARGET_DIR or CARGO_HOME. CI enters this same shell:
# `devenv shell -- <cmd>`.
{ ... }:
{
}
