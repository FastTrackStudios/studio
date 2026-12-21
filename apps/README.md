# apps/

Every folder here is a binary or an assembly. Each has its own `README.md` saying what it is, who uses it and how to run it. What the four apps are: [`docs/apps.md`](../docs/apps.md).

## The shipped apps

| Folder | What it is | Web build |
|---|---|---|
| [`session`](session/README.md) | Session, the coordinator (package `session-app`) | [`session`](session/README.md) (`dx serve --platform web`) |
| [`ignition`](ignition/README.md) | Ignition, the lights (desktop, iOS and web) | [`ignition`](ignition/README.md) (`dx serve --platform web`) |
| [`signal`](signal/README.md) | Signal, the rig (package `signal-app`) | [`signal`](signal/README.md) (`dx serve --platform web`) |
| [`keyflow`](keyflow/README.md) | Keyflow, the charts (package `keyflow-app`, desktop and web) | itself (`just web-app-keyflow`; will be `keyflow.fasttrackstudio.app`) |
| [`fasttrackstudio`](fasttrackstudio/README.md) | FastTrackStudio, the hub: setlists, lineups, sending a set to the musicians, gig prep (web first) | itself (`app.fasttrackstudio.app`) |
| [`studio`](studio/README.md) | the combined app, and the library the three above launch (live, transitional) | [`studio-web`](studio-web/README.md), the shell every web build runs in |


## The rest, by kind

| Kind | Folders |
|---|---|
| Assemblies (name implementations and wire them; no logic) | [`studio-assembly`](studio-assembly/README.md) (desktop), [`signal-assembly`](signal-assembly/README.md) (Signal on a desktop), [`studio-ios-assembly`](studio-ios-assembly/README.md) (phone, status unclear), [`studio-web-assembly`](studio-web-assembly/README.md) (web), [`studio-engine`](studio-engine/README.md) (the native engine) |
| Web modules and pages | [`signal-web`](signal-web/README.md) (Signal's rig in an AudioWorklet), [`studio-web-engine`](studio-web-engine/README.md) (the web audio engine), [`stage-page`](stage-page/README.md) (the 3D stage page) |
| Processes | [`engine`](engine/README.md) (the engine and its command line), [`device-relay`](device-relay/README.md) (MCP across devices), [`visualizer-3d`](visualizer-3d/README.md) (the 3D stage viewer) |
| Tools | [`kf`](kf/README.md) (chart command line), [`keyflow-lsp`](keyflow-lsp/README.md) (editor language server), [`studio-connect-ableton`](studio-connect-ableton/README.md) (the friend's Ableton installer) |
| Dev tools and benchmarks | [`view-bench`](view-bench/README.md), [`view-bench-join`](view-bench-join/README.md), [`chart-bench`](chart-bench/README.md), [`launcher-dev`](launcher-dev/README.md), [`showcase`](showcase/README.md), [`arrangement-raw`](arrangement-raw/README.md) |

## Names that mislead

- `studio-engine` is an assembly. The engine process is `engine`.
- `signal-web` is the rig's browser module. Signal's web app is `apps/signal` itself, built for the web (one crate, one `Dioxus.toml`).
- `session` and `signal` build the packages `session-app` and `signal-app` (`cargo build -p session-app`), because the contract crates own the names `session` and `signal`.
