# Theme packs

A theme pack is a folder of readable files: a `pack.styx` (its name, its
themes, the spec it was written for) and Frame documents under `themes/`.
The app reads a pack's theme into one typed look (`features/ui/kit/theme`,
`theme::look::Look`) that every view draws from.

| Pack | Where it lives | Themes |
|---|---|---|
| `fts` | here, `fts/` (built into the app: the default) | `console` |
| `ableton` | its own repository, `FastTrackStudios/studio-ableton-theme` | `ableton-dark`, `ableton-light` |
| `protools` | its own repository, `FastTrackStudios/studio-protools-theme` | `protools-dark`, `protools-classic` |

## The packs in their own repositories

They are outside data, pinned by commit in `scripts/themes.sh`, and never a
dependency of a crate: an app that doesn't want them doesn't build or fetch
them. `just themes` fetches each at its pin into the themes folder (below).
`studio-reaper-theme` and the `studio-fts-theme` repository stay archived;
FTS's pack is the copy here.

## Adding a pack

Put its folder in the themes directory, named after the pack (`mine`) or
its repository (`studio-mine-theme`), and choose it:

```text
workspace.set_theme {"theme": {"pack": "mine", "theme": "night"}}
```

The themes directory is `<data dir>/studio/Themes`, or what the config
file's `themes` or `STUDIO_THEMES` says (`features/setlists/shared/studio-config`).
A pack that can't be read leaves the window as it was and says why.

## Checking a pack

```sh
cargo run -p theme --bin daw-theme -- check <folder>   # against the spec: names it uses, pages it draws
cargo run -p theme --bin daw-theme -- audit <folder>   # complete, readable, track colours told apart, meters in order
```
