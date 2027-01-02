# Studio: how to work here

This repo is the FastTrackStudio apps, written in Rust on the FastTrackStudios style guide: the same functionality as the old Studio in far fewer lines, and a crate graph where an edit recompiles what it touches. [`README.md`](README.md) is the front door; [`docs/apps.md`](docs/apps.md) says what each app is and how they share one song document.

- The style guide: `docs/content/` in the `rust-best-practices` repository, and the `rust-style` skill, which is the guide as a review. Load it before writing Rust here.
- The rewrite's plan and the brief its workers followed: `proposals/studio/README.md` and `proposals/studio/ORCHESTRATION.md` in that repository.

## What's here

**The four apps and their folders** (every folder of `apps/` is described in [`apps/README.md`](apps/README.md), and has its own `README.md`):

| App | Folders |
|---|---|
| Session | `apps/session` (package `session-app`; desktop, iOS and web from one crate) |
| Ignition | `apps/ignition` (desktop, iOS and web), the 3D stage's page `apps/studio-web/stage-page`, its viewer `apps/visualizer-3d` |
| Signal | `apps/signal` (package `signal-app`), desktop wiring `apps/signal/desktop-assembly`, web the same crate (`dx serve --platform web` in `apps/signal`), the rig's browser module `apps/signal/web-assembly` |
| FastTrackStudio | `apps/fasttrackstudio` (web, at `app.fasttrackstudio.app`), its pages `features/setlists/planning/setlist-planner` |

`apps/studio` is the older combined app and also the library Session, Ignition and Signal launch (`studio::launch::main_as(Product::…)`), so an edit there reaches all three. `apps/studio-web` is the web shell every web build runs in.

**The shared layers** the apps are built from:

- `features/<area>/<feature>/<crate>`: contracts, implementations and screens, by area (`session`, `lighting`, `signal`, `engine`, `ui`, `control`, `project`…). The screens of Signal are `features/signal/app/signal-pages`.
- `foundation/`: the contracts everything stands on (`time`, `processor`, `audio`, `dmx`, `midi`…).
- The engine: `features/engine/` (graph, clock, devices, set playback…), assembled by `apps/studio/engine-assembly` and run as a process by `apps/studio/engine`.
- Assemblies (`kind = "assembly"`): `apps/studio/desktop-assembly`, `apps/signal/desktop-assembly`, `apps/studio-web/web-assembly`, `apps/studio/ios-assembly`, `apps/studio/engine-assembly`, `apps/signal/web-assembly`, `apps/studio-web/engine-assembly`.

**Building an app** (each app's `README.md` has its own line):

| Target | Command |
|---|---|
| macOS app (signs and notarizes on the build host; `NOTARIZE=0` signs only) | `APP=<studio\|ignition\|session\|signal> scripts/bundle/macos.sh` |
| iPhone app | `APP=<studio\|ignition\|session\|signal\|keyflow> scripts/bundle/ios.sh sim\|device`; TestFlight upload: `APP=<ignition\|session\|signal\|keyflow> scripts/bundle/testflight.sh` |
| Linux (Studio) | `just bundle-linux` |
| Web, one app | `just web-app-session`, `just web-app-ignition`, `just web-app-signal` (or `just web-apps`; `just web-apps-check` walks them in headless Chrome); Studio: `just bundle-web` |
| Run in a window | `just studio`; the engine alone: `just engine` |

These are `dx bundle` underneath (each app's `Dioxus.toml`); the scripts add signing, notarizing and what iOS can't take.

**Where the docs are:**

- Apps and the shared session: [`docs/apps.md`](docs/apps.md); devices, modes and roles: [`docs/devices-and-modes.md`](docs/devices-and-modes.md).
- Ignition: [`docs/ignition/`](docs/ignition/README.md). Signal: `docs/signal/` (`mcp.md`, `factory.md`, `plans.md`). Session: [`docs/session/mcp.md`](docs/session/mcp.md). Each app's MCP server is `<app> mcp`.
- MCP across devices: [`docs/mcp/devices.md`](docs/mcp/devices.md). The web builds and landing pages: [`docs/web.md`](docs/web.md), `docs/web/landing.md`.
- Telemetry and observing the apps: [`docs/telemetry.md`](docs/telemetry.md), `docs/agents/`. Tests: `TESTS.md`; performance baselines: `PERF.md`.

## Branches and merging

`main` is the one long-lived branch. The rewrite became `main` on 2026-12-11 (#1161); the old `main` is kept unchanged as the branch `legacy`.

- Work on a short-lived branch from `origin/main` (`<type>/<slug>`, for example `docs/app-map`), open a pull request into `main` and title it as a conventional commit, as `git log` shows (`feat(signal): …`, `fix(ci): …`, `docs: …`). A lone PR is squash-merged.
- `main` takes changes only by pull request. CI is off by default (next section): check locally, then merge. Never wait for CI.
- **Merge with `just pr-merge <n>`**, never `gh pr merge` by hand: it runs the PR's fast checks on this machine (fmt, `cargo check --workspace --all-targets`, clippy on the affected packages, the layout gate, `Cargo.lock`'s budget, the gates' own tests; no other tests), posts each as a commit status (`local/*`) and one comment on the PR, and only if all passed squash-merges (admin) and cancels the PR's GitHub CI runs. `just pr-verify <n>` checks without merging; `just pr-verify-full <n>` also runs the tests and rt-check, for before a release. [`docs/agents/local-ci.md`](docs/agents/local-ci.md).
- Issues carry an `app:` label (session, signal, ignition, keyflow, fasttrackstudio, engine) and a priority: [`docs/agents/issues.md`](docs/agents/issues.md).
- Releases are tags of `main`, one CalVer version (`YY.M.MICRO`) for every app (`docs/apps.md`, "Versions"); the fleet's `release-workflow` skill has the steps. Before the tag, `just check-ios` on a Mac: nothing else compiles for iOS.

## Commands

```sh
just test        # every test, in seconds
just check       # clippy for every target with -D warnings, and cargo xtask layout
just fmt         # cargo fmt --all -- --check
just ci          # fmt, check, test: the whole, strict version
just ci-pr       # what a pull request's `PR checks` runs (see below)
just new <kind> <name> [<area>/<feature> | <app>]    # a new crate, in the right folder
just rebuilds    # how many crates recompile when each crate is edited
just engine      # run the engine (it exports to the collector on :4318)
```

The environment is the devenv shell (`.envrc` loads it through direnv;
otherwise `devenv shell -- <cmd>`): Rust 1.99.1, mold, just, and kache as
the rustc wrapper. Check `rustc --version` says 1.99.1 before a long build.
Never set `RUSTFLAGS`, `CARGO_TARGET_DIR` or `RUSTC_WRAPPER`, and keep the
target directory named `target`, or kache stops sharing builds. The shell sets
`CARGO_INCREMENTAL=0` (incremental state is about 19 GB a worktree): turn it on
only in the owner's main checkout, or for one command with `CARGO_INCREMENTAL=1`.

## CI: off by default, the full suite on a release

A pull request runs nothing on GitHub unless it carries the **`ci`** label; the full
suite runs on a release tag (`v*`) and by hand (`gh workflow run CI`). The gate for a
merge is local: the compiler, and the tests of the packages you changed.

`main`'s ruleset requires one status, **`PR checks`** (the job's name in
`.github/workflows/ci.yml`; never rename it). Without the label it is skipped, which
counts as passing. With it, it is `just ci-pr`:
`cargo check --workspace --all-targets`, `cargo xtask layout` held to
`layout-baseline.txt` (`scripts/layout-gate.py`: a new problem, or a bigger
recompile count, is red; fewer is fine, so lower the baseline with `just
layout-baseline`), `Cargo.lock` held to `lockfile-budget.txt` (`just
lockfile-budget`: more outside packages, or more in several versions, is red;
a dependency that is really needed takes `--record --allow-worse` and its
reason in the pull request), and the tests of a fast set of packages
(`scripts/ci-tests.py --fast`). A release tag runs every test, the layout
gate and clippy (reported only).

- A test that is known to fail is named in `scripts/known-failures.txt`
  (`<binary>::<test>`): it still runs, and is reported, not red. A failure that
  isn't listed is red. Fix a test and delete its line; never add one to get green.
- A git dependency is pinned by `rev` or `tag`. One that follows a `branch` needs a
  comment on its line or just above saying why; the layout gate is red without it.
- A hook (`use_…`) is called at the top of its component, never in a closure or a
  branch with hooks after it: one that runs at some renders only empties the
  window (#2978, #2980). `local/layout` is red for a new one.
- A key or a press is read through the Action List, not in a handler of your own; a
  press that only stops there or keeps the focus isn't counted, and a key compared as
  text is (`scripts/layout-gate.py` says the rule).
- The layout gate is red for what `main` already has too (#2996). `just layout-new`
  names only what your branch adds since it left `main`: fix that, or say why in the
  pull request (a new crate's recompile count is the integrator's to record).
- Run `cargo fmt --all` before you commit: the tree is rustfmt-clean (#1811).
  clippy is not in `PR checks`: it has findings. Add it the day it passes on `main`.

## Folders follow kinds

Every crate declares its kind in its manifest (`[package.metadata.style] kind`)
and sits in the folder its kind belongs in. `cargo xtask layout` fails on
anything else.

| Folder | What goes there |
|---|---|
| `foundation/<crate>` | the contracts everything stands on (`time`, `processor`, `audio`…). Contracts only. Hardly ever edited |
| `features/<area>/<feature>/<crate>` | a feature's contract, its implementations and its screens, side by side. What every feature in an area shares goes in `features/<area>/shared/` |
| `apps/<app>` | an app's binary; `apps/<app>/<platform>-assembly` its wiring on one platform, `apps/<app>/<program>` another program it ships. An app uses only its own assemblies (the style guide's crate-layout, "Several apps, several platforms") |
| `xtask/` | the one tool |

Names are what a person would call the thing, with no abbreviations. Inside a
feature the bare name is the contract; `-engine`, `-player` or `-document` does
the work; `-view`, `-face` or `-lane` is on screen.

## Kinds

| Kind | What it is | May depend on (workspace crates) |
|---|---|---|
| `contract` | values, actions, the rule for each action, errors, service traits. `#![no_std]`, `#![forbid(unsafe_code)]`, outside crates only from `contract-allow` | contracts |
| `library` | pure code: an algorithm, a file format, a parser | contracts, libraries |
| `impl` | does a contract's job: a document, a processor, a device, an adapter | contracts, libraries |
| `fake` | an in-memory implementation, for tests (also allowed in anyone's `[dev-dependencies]`) | contracts, libraries |
| `ui` | a screen for one idea | contracts, libraries, ui |
| `assembly` | names implementations and wires them. No logic | all of the above |
| `app` | a binary. Calls `telemetry::setup::init` first in `main` | contracts, libraries, ui, assemblies |
| `tool` | `xtask` | contracts, libraries |

The line that does the work: **an implementation is used by assemblies only**,
so editing one recompiles itself, an assembly and the apps. `cargo xtask layout`
also fails when an implementation recompiles **more than three crates**.

Make every crate with `cargo xtask new <kind> <name> [<area>/<feature>]` (an
assembly: `cargo xtask new assembly <app>-<platform>-assembly <app>`). It
writes the manifest with its kind, the starting `lib.rs` or `main.rs`, and the
crate's one line in the root manifest.

## Tests each kind owes

From the guide's `testing/_index.md`: a contract tests every action and every
refusal with plain values, and ships conformance tests (`time::conformance`);
every implementation and fake runs them; a processor is tested by calling
`process` by hand with the allocator counting; a screen tests every gesture as
a pure function; an assembly tests that everything is registered and the engine
starts; an app tests that it starts and does its one thing. No sleeps, devices
or network: seconds, not minutes. A ported crate brings its old tests first.

## A command that "never applies": dropped, or not seen?

A `#[processor]` pair has four stages: **sent** (`execute` returned `Ok`:
it passed the rule and is in the queue; a full queue is `Busy`, never
silence), **applied** (the processor popped it in a block), **readable**
(the controller's `#[state]` getter), **woken** (subscribers, through the
state pump thread). To tell which stage lost it:

- Compare the processor's own getter (`processor.state()`, real-time side)
  with the controller's straight after the block. Processor right,
  controller wrong: not seen. Both wrong: not applied.
- Stop rendering and wait (`controller.wait_for_<field>`). If it arrives
  with no further block, it was applied and only not yet seen.
- Since architect `d885d405` (branch `lean-transport-fix`) a state getter
  reads what the last finished block set, so after `render_wav` or
  `rig.run` returns, `state()` is exact: assert it, don't loop "until it
  applies". Before it, the read came from the pump thread's copy, and an
  offline engine could render 16 blocks before the OS ran the pump (the
  transport flake: 1 run in 18). Only subscribers still lag, by a wakeup.
- `state()` is what blocks have applied, not what has been sent. To restore
  something after a temporary change, save what was *sent*, or render a
  block first: reading `state()` right after an `execute` and writing it
  back later undoes that `execute`.

## Devices, modes and roles: docs/devices-and-modes.md

Anything that touches what opening a setlist loads, the engine mode (Control ·
Synced · Follow · Full), loading Signal or Ignition on demand, or a show run
over several machines (roles Tracks · Signal · Lights · Control, one phone
controlling them all, routing, failover): read
[`docs/devices-and-modes.md`](docs/devices-and-modes.md) first. It marks what
is built and what is only designed. Every product follows it.

## Lighting: start at docs/ignition

Programming a light show, or changing what Ignition plays: read
[`docs/ignition/README.md`](docs/ignition/README.md) first (the guide agents
follow), then [`docs/ignition/workflow.md`](docs/ignition/workflow.md); every
look, colour preset and effect is in the generated
[`docs/ignition/REFERENCE.md`](docs/ignition/REFERENCE.md). The library is data
(effects in `features/lighting/effects/light-effect-library/library`, looks and
presets in `features/lighting/ignition/ignition-library/library`), never Rust.

- Shows name roles, sides and stage points, never fixtures or a venue's group
  names.
- **When programming reaches for something the library lacks, add it to the
  library** (named by function, tagged, with its intent), bump
  `library.json`'s version and regenerate the reference
  (`UPDATE_REFERENCE=1 cargo test -p ignition-library tests::reference`).
  Don't leave a one-off in a song or a user folder.
- The running show from the command line: `docs/agents/lighting-live.md`.

## Telemetry

`telemetry::setup::init(name)` once, first in each app's `main`, keeping the
guard. It prints to stderr and exports OTLP over HTTPS to
`otel.fasttrackstudio.app` (OpenObserve, never Teley) with an ingest key baked
in at build time (`FTS_OTLP_INGEST_KEY`; never commit or print it), or to the
collector `OTEL_EXPORTER_OTLP_ENDPOINT` names (e.g. `http://localhost:4318`).
`OTEL_SDK_DISABLED=true`, `DO_NOT_TRACK=1` or `FTS_TELEMETRY=off` turns export
off. It also installs the crash hook. [`docs/telemetry.md`](docs/telemetry.md):
the key, rotation, privacy, what is built. To ask what the apps sent (the last
crash, errors in the last hour): [`docs/agents/observability.md`](docs/agents/observability.md).
Every metric's name is a constant in `telemetry::metric`, listed in `ALL`.
Every service is wrapped in `architect::Traced` once, in its assembly.

## One worker, one folder

- A worker owns one folder (a feature, or one crate) and edits nothing outside it.
- **The shared files are edited only by the integrator**: the root `Cargo.toml`,
  the assemblies (the `kind = "assembly"` crates of `apps/`), and
  `layout-budget.txt`. The one exception is the line `cargo xtask new` adds to
  the root manifest for a new crate; say so in the report.
- A recompile count that goes up needs `cargo xtask layout --record` and a
  commit message saying why. Only the integrator records.
- A change that architect or the layout tool needs goes in the report as the
  exact change; nobody edits them from here. They're pinned by tag (`lean-0.1.1`).
- Baselines go in `PERF.md`, each with its command.
