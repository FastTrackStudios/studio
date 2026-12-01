#!/usr/bin/env bash
# The theme packs kept in their own repositories, each fetched at the commit
# it's pinned to into the themes folder Studio reads added packs from
# (studio-config's `themes`): the first argument, else $STUDIO_THEMES,
# else the data folder's studio/Themes. Choose one in Studio with
# `workspace.set_theme {"theme": {"pack": "ableton"}}`.
#
# They're data, not crates: an app that doesn't want them never builds or
# fetches them. Moving a pin is one line here, in the commit that tests it.
set -euo pipefail

pins=(
  "ableton FastTrackStudios/studio-ableton-theme a27cc04755adf94e09d8fd5ddba74785902c364b"
  "protools FastTrackStudios/studio-protools-theme e75b69ed79c131e612ff5cb8a59a5e2149bae8c5"
)

into="${1:-${STUDIO_THEMES:-}}"
if [ -z "$into" ]; then
  case "$(uname)" in
    Darwin) into="$HOME/Library/Application Support/studio/Themes" ;;
    *) into="${XDG_DATA_HOME:-$HOME/.local/share}/studio/Themes" ;;
  esac
fi
mkdir -p "$into"
for pin in "${pins[@]}"; do
  read -r name repository rev <<<"$pin"
  folder="$into/$name"
  if [ ! -d "$folder/.git" ]; then
    git clone --quiet --no-checkout "https://github.com/$repository" "$folder"
  fi
  git -C "$folder" fetch --quiet origin "$rev"
  git -C "$folder" -c advice.detachedHead=false checkout --quiet --detach "$rev"
  echo "$name: $repository at ${rev:0:12}, in $folder"
done
