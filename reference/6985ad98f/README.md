# The old engine's references (studio `6985ad98f`)

This folder is the "before" that the new engine is judged against
(PARITY.md table 3: **G1** golden lists, **G2/R1** reference renders). It
was made on thebattleship on 2026-11-30 from FastTrackStudios/studio at
`6985ad98f9e3d481be7f26eb446b625ecda7abb1`, built and run headless. Every
number below comes from those runs. The commands are written so the
whole thing can be redone on another machine.

| File | What it is |
|---|---|
| `MANIFEST.tsv` | One row per reference render: file, sha256, frames, channels, rate, format, sample peak, the engine's own integrated LUFS and true peak, length, self-identity, and the actions that made it |
| `INPUTS.tsv` | sha256 of every generated media file the sessions were rendered from (check yours against it before comparing) |
| `sessions/<name>/` | The inputs: each fixture's `.RPP`, `fixture.toml` (and `chart-repeats.kf`), copied unchanged from the old tree's `crates/studio-engine/extensions/daw/tests/fixtures/sessions/`. `Waltz/Waltz.RPP` comes from `.../fixtures/new/from-rpp/`; `Waltz/fixture.toml` is written here (see below) |
| `actions.json` | **G1**: every action of the old engine (290), each with its description and the JSON Schemas of what it takes and gives, sorted by id |
| `mcp-tools.json` | **G1**: the engine's MCP tools (5) and `studio-mcp`'s tools (39), with their input schemas, sorted by name |
| `actions-pieces.json` | How `actions.json` was gathered: every `actions` call made, and which were whole |
| `seeds.txt` | The id list the gathering was seeded with: Appendix B of `proposals/studio/parity/project.md` (Codys-Wright/rust-best-practices, branch `studio-rewrite`, `c84f513`) |
| `../render-old.sh`, `../old-engine.py` | The scripts that made all of it (Python standard library only) |

The WAVs themselves are not in git. Each is 2.8 to 7.7 MB; together with
their checks they come to 433 MB. On thebattleship they are in
`/run/media/Development/studio/reference/6985ad98f/`:

```
renders/<session>.wav          the references (MANIFEST.tsv's files)
renders/<session>.json         MIX_RENDER's answer, the args, open/render times
renders/<session>.engine.log   the engine's log for that render
checks/again/                  a second render of each, in fresh engines
checks/full/                   a third, with MIX_RENDER `full: true` (no listen cache)
checks/user-home-{1,2}/        two renders with the user's real HOME (see "HOME" below)
work/<run>/<session>/          the sessions as staged and opened
lists/                         actions.json, mcp-tools.json, actions-pieces.json, lists.engine.log
MANIFEST.tsv, INPUTS.tsv
```

## The renders

All seven are 48 kHz, 32-bit float, stereo, from `MIX_RENDER` over the
whole song.

| session | frames | seconds | sha256 | peak dBFS | LUFS (engine) | true peak (engine) | self-identical |
|---|---|---|---|---|---|---|---|
| arrangements | 768000 | 16 | `118678157d0a…552b33` | −5.1714 | −14.11 | −5.17 | yes |
| chart-repeats | 960000 | 20 | `a206f3aca0c2…49169d` | −6.2552 | −16.01 | −6.26 | yes |
| drum-kit | 768000 | 16 | `800ba970a1eb…aec071` | −0.2723 | −22.17 | −0.18 | yes |
| markers-only | 576000 | 12 | `ccf35bbfff23…b0df70` | −7.3348 | −31.86 | −7.30 | yes |
| multitrack-click | 768000 | 16 | `118678157d0a…552b33` | −5.1714 | −14.11 | −5.17 | yes |
| same-name | 384000 | 8 | `d95273a8ed55…6aa7f9` | −5.0575 | −13.98 | −5.06 | yes |
| Waltz | 345600 | 7.2 | `a06ddb557b32…736542` | −4.8605 | −14.73 | −4.86 | yes |

(Full hashes are in `MANIFEST.tsv`.) The LUFS and true peak are the old
engine's own measurement (`engine-listen` `analysis::measure`, as
MIX_RENDER answers them). The sample peak was read from the file by
`old-engine.py stats`.

**Self-consistency: every render is bit-identical to itself.** Each
session was rendered four times, each time in a freshly started engine
with a fresh copy of the session:

- a trial run;
- `renders/`;
- `checks/again/`;
- `checks/full/` (with `full: true`, which skips the listen cache).

All four are byte-for-byte the same for all seven sessions (the trial
run's checksums were checked against `renders/` with `sha256sum -c`).
None of these sessions has free-running modulation or a time-based seed:
there are no third-party plug-ins, and the fixture media come from a
seeded generator.

**arrangements = multitrack-click.** The two renders are identical. Their
RPPs differ only in marker GUIDs and their media are the same. The
"Big Chorus" branch that the arrangements fixture builds at test time is
not rendered here: these references render the song as its file holds it.

### What a render holds (so the new engine knows what to match)

Opening an `.RPP` makes the old engine build the song from its template.
`SESSION_TRACKS` on multitrack-click shows:

- a `Guide` folder at −6 dB, holding `Click`, `Count` and `Guide`, each
  through the `FTS Guide` plug-in; `Shaker`; and `Click Audio`, the
  fixture's own click.wav, **muted**;
- a folder per instrument (`Bass/Bass`, `Keys/Keys`), each with
  `FTS EQ`, `FTS Comp` and `FTS Saturate` **bypassed**.

So the click heard in every render is the engine's guide click, not the
fixture's file. That is also why `markers-only`, which has no
recordings, renders to −31.86 LUFS rather than silence. MIX_RENDER's
`tracks_rendered` counts these: 15 for multitrack-click, 48 for
drum-kit, 30 for Waltz. Opening an RPP also writes
`<name>.session` (plus `-wal`, `-tshm` and `.log`) beside it, so every
run renders from a fresh copy.

### HOME: why the references use a private one

The guide reads its samples from `$HOME/.config/fts/guide-samples/`
(`engine-host/src/guide.rs` `config_dir`) and uses synthesized ones when
they are not there. On thebattleship that folder holds the owner's
Cowbell click and English Female counts (with `- 8.wav` missing). With
the user's real HOME, every session's render differs from the
private-HOME render: peak difference −5.45 dBFS, LUFS up to +1.98 LU
(markers-only −29.88 against −31.86). The two user-HOME runs are still
bit-identical to each other.

So **the references are made with an empty private HOME**
(`old-engine.py render --home sandbox`, the default). They then depend
on nothing outside the repository and the old tree, and can be redone
anywhere. A new engine compared against them should use its synthesized
guide, or none, as decided when the comparison is written. The
`checks/user-home-*` renders are kept for anyone who wants the other
case.

## How it was made

### 1. The old tree

A detached worktree of the read-only checkout. This writes only into that
checkout's `.git/worktrees`, never its files or HEAD:

```sh
git -c safe.directory='*' -C /run/media/Development/studio/main \
  worktree add --detach /run/media/Development/wt/studio-ref-old-engine \
  6985ad98f9e3d481be7f26eb446b625ecda7abb1
```

Elsewhere: `git clone --filter=blob:none https://github.com/FastTrackStudios/studio <dir> && git -C <dir> checkout --detach 6985ad98f9e3d481be7f26eb446b625ecda7abb1`.
Its post-checkout hook only reports that `rig-models` is not linked, which
these sessions don't need. No `just assets` was needed.

### 2. Build, and generate the media: `just test-fixtures`

In the old tree, in its own dev shell (`.envrc` loads devenv; rustc
1.99.1):

```sh
cd /run/media/Development/wt/studio-ref-old-engine
direnv allow .
direnv exec . just test-fixtures
# = cargo nextest run --cargo-profile desktop-dev --target x86_64-unknown-linux-gnu \
#     -p daw-extension --test fixtures --no-fail-fast
```

This is the recipe the repository's own fixture tests use. It builds
`target/x86_64-unknown-linux-gnu/desktop-dev/daw-extension` (404 MB) and
runs the 27 fixture tests, which all passed in 87.2 s. While running, the
tests generate every session's media into
`target/x86_64-unknown-linux-gnu/desktop-dev/fixtures/runs/<test>/`,
which is where `render-old.sh` copies them from. On thebattleship, with
kache warm from other worktrees, cargo finished in 5 min 08 s (1,069
crates). The tree's `target/` then held 6.0 GiB, 1.88 GiB of it
exclusive.

For the golden lists, also build `studio-mcp` (19.6 s; there is no `just`
recipe for it):

```sh
direnv exec . cargo build --profile desktop-dev --target x86_64-unknown-linux-gnu -p studio-mcp
```

### 3. The renders

From this repository:

```sh
OLD=/run/media/Development/wt/studio-ref-old-engine
O=/run/media/Development/studio/reference/6985ad98f
reference/render-old.sh $OLD $O renders                        # the references
reference/render-old.sh $OLD $O/checks again                   # self-consistency
reference/render-old.sh $OLD $O/checks full --full             # full: true
reference/render-old.sh $OLD $O/checks user-home-1 --home user # the HOME check
reference/render-old.sh $OLD $O/checks user-home-2 --home user
python3 -I reference/old-engine.py compare $O/renders/drum-kit.wav $O/checks/again/drum-kit.wav
```

For each session, `render-old.sh` does the following (the code is in
`old-engine.py render`):

1. It stages a fresh copy: the committed files from the old tree's
   `tests/fixtures/sessions/<name>/` (Waltz: `new/from-rpp/`), plus the
   generated WAVs from `fixtures/runs/<name>/sessions/<name>/` (Waltz:
   `runs/new-rpp/Waltz/`).
2. It starts its own engine, with the environment below.
3. It waits for the registry file `$T/engines/studio-<pid>.json` to name a
   bound port, then for `ping`.
4. It calls `SESSION_OPEN {"path": "<staged>/<name>.RPP"}`, then polls
   `SESSION_OPENING` until `state` is `idle` and every `SESSION_SONGS` row
   is `open`.
5. It calls `MIX_RENDER {"to_file": "<out>/<name>.wav"}`. markers-only
   also gets `"to": "Bridge end"`.
6. It stops the engine on its control socket
   (`$T/engine/control.sock`, `{"stop":true}`) and kills it if it is
   still running after 20 s. Every engine stopped by itself (exit 0).

### 4. The golden lists

```sh
P=$OLD/target/x86_64-unknown-linux-gnu/desktop-dev
python3 -I reference/old-engine.py lists --bin $P/daw-extension --studio-mcp $P/studio-mcp \
  --seeds reference/6985ad98f/seeds.txt --out $O/lists
```

Run twice; both outputs were byte-identical.

### 5. The manifests

```sh
python3 -I reference/old-engine.py manifest --renders $O/renders \
  --against $O/checks/again $O/checks/full \
  --out $O/MANIFEST.tsv --work $O/work/renders --inputs $O/INPUTS.tsv
```

## The recipe, corrected

PARITY.md's recipe (and parity/project.md §3) works with these
corrections:

| Recipe says | What works |
|---|---|
| `cargo build --profile desktop-dev -p daw-extension` | `just test-fixtures` builds the same binary *and* generates the media; without it there is nothing to render. Add `--target <host triple>` if building by hand, to share the tree's keys |
| `FTS_DAW_LEAD_PORT=0` *(inferred)* | **A free port, not 0.** The harness (`tests/unbreakable/engine.rs`) binds `0.0.0.0:0`, reads the port and passes that. The engine tries that port and the nine after it |
| the env as listed | Also set `XDG_RUNTIME_DIR` (its facade socket), `XDG_DATA_HOME` (recent songs) and `STUDIO_INSTANCE` (its `last-open` file) to private values, as the harness does. Unset `FTS_MCP_TOKEN`, `FTS_MCP`, `FTS_DAW_OPEN`, `FTS_ENGINE_SILENT`, `STUDIO_ENGINE`, `STUDIO_EXT_DEV` and the `OTEL_EXPORTER_OTLP_*` variables. `OTEL_SDK_DISABLED=true` keeps it off any collector. For references, give it a private `HOME` and `XDG_CONFIG_HOME` (see "HOME") |
| `MCP=$(jq -r .mcp $T/engines/studio-*.json)` | The file is `studio-<engine pid>.json`, and it first names port 0 (`…:0/mcp`). Wait until it names a real port and `ping` answers |
| `tools/call` without `initialize` *(inferred)* | **Confirmed.** A plain HTTP POST of `{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"run","arguments":{"id":…,"args":…}}}` with `content-type` and `accept: application/json` works. The answer is in `result.structuredContent` (or JSON in `result.content[0].text`), and `result.isError` marks a failed action |
| `MIX_RENDER {"to_file":…}` renders the song | It renders from 0 to where the last *item* ends. A song with no items (markers-only) answers `nothing to render`, so give `to` (a moment: `"Bridge end"`) |
| render twice in one engine | MIX_RENDER replays unchanged tracks from an in-memory listen cache. Render each repeat in a fresh engine, or with `full: true`. Here both gave identical bytes |
| stop the engine | SIGTERM ends its thread, not the process. Send `{"stop":true}` on `$FTS_DAW_ENGINE_DIR/control.sock` |

Each engine served its MCP on `127.0.0.1` only (`FTS_MCP_PRIVATE=1`), used
the null audio device, and ran in `/tmp/refold-*`, which was removed after
each run. One warning shows in every log: `EngineHost is UNGATED`, from
its loopback-only `/vox` host.

## The golden lists (G1)

**`actions.json`: 290 actions** (77 read-only, 209 mutating, 4
destructive), each its `id`, `name`, `category`, `group`, `effect`,
`takes_args`, `shortcut`, `description`, `takes` (JSON Schema of its
arguments) and `gives` (of its answer). `enabled`, `checked` and
`disabled_reason` are left out: they depend on the engine's state (here,
no song open), not on the action.

How it was gathered:

- The MCP `actions` tool cuts any answer at 100,000 bytes, and all 209
  mutating actions are more than that. `actions` with `effect` gives the
  read-only and destructive actions whole.
- The mutating ones were asked for by id prefix (`filter: "TRACK_"`,
  then longer prefixes for a cut piece). Prefixes come from every id seen
  in any answer or description, plus `seeds.txt`, until no answer named a
  new id: 99 calls (`actions-pieces.json`).
- Each piece's `count` matched its rows, and the whole read-only and
  destructive lists matched what was gathered.
- Each action was then merged with the MCP `describe` tool's answer.

`SESSION_ACTIONS` is not the full list: it answers the 42 actions that
take nothing (the command palette's).

Against parity/project.md's Appendix B (a static scan):

- 284 of its ids are actions here.
- 2 actions here are not in it: `SESSION_CHART` and `SESSION_FOLLOWED`.
- 26 of its ids are not actions of the headless engine:
  - the REAPER extension's `DAW_*` (10);
  - the rig and tone actions (`BASS_RIG`, `RIG_LOAD`, `RIG_BROWSE`,
    `RIG_BLOCKS`, `RIG_BLOCK_SET`, `TONE_SET`, `TONE_INSERT`), and
    `DRUMS_SAMPLES` and `DRUMS_SAMPLES_ALIGN`;
  - the test-only `TEST_OFF_LOOP_*` and `CLAP_TEST_*`;
  - the app's `IGNITION_SESSION_*`;
  - the window option `AUTO_CROSSFADE`.

  These belong to the REAPER extension, the desktop app, or a feature
  this build doesn't include.

**`mcp-tools.json`:**

- **engine, 5 tools:** `actions`, `batch`, `describe`, `run`, `watch`,
  from `tools/list` on the engine's door.
- **studio-mcp, 39 tools** (server `studio` 26.10.3), with its
  `instructions` text. studio-mcp is a stdio bridge to the **desktop
  app's** control socket (`<runtime>/fts/studio.sock`, architect-control).
  The headless engine serves no such socket: its only one is
  `fts/engine-<pid>.sock`, a vox router. So the list was taken with no
  app to reach. It still lists all 39 after waiting about 15 s for the
  app, but each action tool's schema is studio-mcp's built-in one, not
  one the app described. Capturing the described schemas needs the
  desktop app running, which was out of scope here.

## Not done here

- **R2** (drum-kit with its fx chain at 64, 128 and 1024 frames,
  render-ahead on and off), **R3** (Unbreakable) and **R4** (the
  `template.rpp` round trip) are not made. This folder is R1 and G1 only.
- The `arrangements` "Big Chorus" branch is not rendered.
- No loudness tool beyond the engine's own was run. Its LUFS and true
  peak are in the manifest; a comparison should measure both sides with
  the same tool.
