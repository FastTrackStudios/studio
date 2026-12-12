# Studio, the rewrite: how to work here

This branch (`rewrite` of FastTrackStudios/studio) is Studio rebuilt on the
FastTrackStudios Rust style guide: the same functionality, far fewer lines, and
a crate graph where an edit recompiles what it touches. It started empty and
shares no history with `main`; nothing here replaces `main` until every item
of the swap gate in the plan is met.

- The plan: `proposals/studio/README.md` in `Codys-Wright/rust-best-practices`
  (branch `studio-rewrite`); the brief every worker follows is
  `proposals/studio/ORCHESTRATION.md` there.
- The style guide: `docs/content/` in that repository, and the `rust-style`
  skill, which is the guide as a review. Load it before writing Rust here.
- Work lands on `rewrite` from `rw/<task>` branches, merged by the integrator
  only after CI is green. Never push to `main`.

## Commands

```sh
just test        # every test, in seconds
just check       # clippy for every target with -D warnings, and cargo xtask layout
just fmt         # cargo fmt --all -- --check
just ci          # fmt, check, test: the whole, strict version
just ci-pr       # what a pull request's `PR checks` runs (see below)
just new <kind> <name> [<area>/<feature>]    # a new crate, in the right folder
just rebuilds    # how many crates recompile when each crate is edited
just engine      # run the engine (it exports to the collector on :4318)
```

The environment is the devenv shell (`.envrc` loads it through direnv;
otherwise `devenv shell -- <cmd>`): Rust 1.99.1, mold, just, and kache as
the rustc wrapper. Check `rustc --version` says 1.99.1 before a long build.
Never set `RUSTFLAGS`, `CARGO_TARGET_DIR` or `RUSTC_WRAPPER`, and keep the
target directory named `target`, or kache stops sharing builds.

## CI: `PR checks` on a pull request, the full suite on main

`main`'s ruleset requires one status, **`PR checks`** (the job's name in
`.github/workflows/ci.yml`; never rename or skip it). It is `just ci-pr`:
`cargo check --workspace --all-targets`, `cargo xtask layout` held to
`layout-baseline.txt` (`scripts/layout-gate.py`: a new problem, or a bigger
recompile count, is red; fewer is fine, so lower the baseline with `just
layout-baseline`), and the tests of a fast set of packages
(`scripts/ci-tests.py --fast`). A push to `main` runs every test, the layout
gate and clippy (reported only).

- A test that is known to fail is named in `scripts/known-failures.txt`
  (`<binary>::<test>`): it still runs, and is reported, not red. A failure that
  isn't listed is red. Fix a test and delete its line; never add one to get green.
- fmt and clippy are not in `PR checks`: the tree isn't rustfmt-clean and clippy
  has findings. Add each the day it passes on `main`.

## Folders follow kinds

Every crate declares its kind in its manifest (`[package.metadata.style] kind`)
and sits in the folder its kind belongs in. `cargo xtask layout` fails on
anything else.

| Folder | What goes there |
|---|---|
| `foundation/<crate>` | the contracts everything stands on (`time`, `processor`, `audio`…). Contracts only. Hardly ever edited |
| `features/<area>/<feature>/<crate>` | a feature's contract, its implementations and its screens, side by side. What every feature in an area shares goes in `features/<area>/shared/` |
| `apps/<crate>` | the binaries, and the assemblies that wire them |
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

Make every crate with `cargo xtask new <kind> <name> [<area>/<feature>]`. It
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
  (`UPDATE_REFERENCE=1 cargo test -p ignition-library --test reference`).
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
  the assemblies (`apps/studio-engine`, and later `apps/studio-screens`), and
  `layout-budget.txt`. The one exception is the line `cargo xtask new` adds to
  the root manifest for a new crate; say so in the report.
- A recompile count that goes up needs `cargo xtask layout --record` and a
  commit message saying why. Only the integrator records.
- A change that architect or the layout tool needs goes in the report as the
  exact change; nobody edits them from here. They're pinned by tag (`lean-0.1.1`).
- Baselines go in `PERF.md`, each with its command.
