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
| `plain/MANIFEST.tsv`, `plain/INPUTS.tsv` | The second set, **plain**: the same seven files rendered with nothing added (see "The plain set"). The manifest has one more column, `switches`, naming exactly what each render was made with |
| `sessions/<name>/` | The inputs: each fixture's `.RPP`, `fixture.toml` (and `chart-repeats.kf`), copied unchanged from the old tree's `crates/studio-engine/extensions/daw/tests/fixtures/sessions/`. `Waltz/Waltz.RPP` comes from `.../fixtures/new/from-rpp/`; `Waltz/fixture.toml` is written here (see below) |
| `actions.json` | **G1**: every action of the old engine (290), each with its description and the JSON Schemas of what it takes and gives, sorted by id |
| `mcp-tools.json` | **G1**: the engine's MCP tools (5) and `studio-mcp`'s tools (39), with their input schemas, sorted by name |
| `actions-pieces.json` | How `actions.json` was gathered: every `actions` call made, and which were whole |
| `seeds.txt` | The id list the gathering was seeded with: Appendix B of `proposals/studio/parity/project.md` (Codys-Wright/rust-best-practices, branch `studio-rewrite`, `c84f513`) |
| `../render-old.sh`, `../old-engine.py` | The scripts that made all of it (Python standard library only) |

The WAVs themselves are not in git. Each is 2.8 to 7.7 MB; both sets
with their checks come to 795 MB. On thebattleship they are in
`/run/media/Development/studio/reference/6985ad98f/`:

```
renders/<session>.wav          the references (MANIFEST.tsv's files), and
                               arrangements-big-chorus.wav (see below)
renders/<session>.json         MIX_RENDER's answer, the args, open/render times
renders/<session>.engine.log   the engine's log for that render
checks/again/                  a second render of each, in fresh engines
checks/full/                   a third, with MIX_RENDER `full: true` (no listen cache)
checks/user-home-{1,2}/        two renders with the user's real HOME (see "HOME" below)
work/<run>/<session>/          the sessions as staged and opened
lists/                         actions.json, mcp-tools.json, actions-pieces.json, lists.engine.log
MANIFEST.tsv, INPUTS.tsv
plain/renders/                 the plain set (plain/MANIFEST.tsv's files), .json and .engine.log as above
plain/checks/again/            a second plain render of each, in fresh engines
plain/checks/full/             a third, with MIX_RENDER `full: true`
plain/checks/trial/            the first plain run (default MIX_RENDER for every session)
plain/checks/default-path/     markers-only's two 0-frame renders by the default MIX_RENDER path
plain/work/, plain/checks/work/  the sessions as staged and opened
plain/MANIFEST.tsv, plain/INPUTS.tsv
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

**arrangements = multitrack-click: `arrangements.wav` is a duplicate.**
The two renders are identical. Their RPPs differ only in marker GUIDs,
and their media are the same.

**`arrangements-big-chorus.wav`** is the arrangements fixture's "Big
Chorus" arrangement, made over MCP the way the old fixture test makes it
(`tests/fixtures/check.rs` `arrangements`), and then rendered:

1. `SESSION_OPEN` the RPP.
2. `SESSION_CHECKPOINT {"name":"Big Chorus"}`.
3. `SESSION_OPEN` the branch `arrangements.session/Big Chorus`.
4. `SECTION_INSERT {"kind":"chorus","from":"Verse 1","to":"Verse 1 end"}`.
5. `SESSION_SAVE`.
6. `MIX_RENDER`, with the branch still open.

Its sections came out as the fixture expects: IN 0–4 s, CH A 4–12 s,
CH B 12–16 s. **Its audio is still byte-identical to
`multitrack-click.wav` and `arrangements.wav`** (sha256 `118678157d0a…552b33`;
self-identical over two fresh engines). `SECTION_INSERT` only relabels the
span: the verse becomes a chorus, and no item is copied or moved, so the
arrangement changes the song's sections but not its sound. Even made
properly, the arrangement can't tell the two sessions apart by ear. It is
in `MANIFEST.tsv` as its own row; the first seven rows are unchanged.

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

## The plain set (`plain/`)

The first set renders each song **as the old engine opens it**:

- its template applied (folders and buses, FTS EQ, Comp and Saturate
  bypassed on each instrument, template levels such as "Bass DI" 4 dB
  down, processing and panning on Waltz);
- its guide added (click, count and spoken cues through `FTS Guide`);
- the file's own Click track muted.

None of that is in the files, so the new engine can't null against it
until it has all of it. The plain set renders **the files alone**.

**The switch: `FTS_SESSION_PREPARE=0`, in the engine's environment.** It
is the old engine's own: `engine_core::prepare::Prepare::for_song_in`
(`crates/studio-engine/engine/engine-core/src/prepare.rs`) reads it, and
every open path takes its `Prepare` from there: `SESSION_OPEN` through
`setlist.rs`, `engine_open.rs` and `song_stream.rs`. With it set to `0`:

- **organize is off**: no template folders, buses, levels or effects, and
  no muting of trigger tracks, which is organize's too;
- **the chart is not applied**: chart-repeats is its file, 16 s with no
  sections built from `chart-repeats.kf`;
- **the guide is off**: no Guide folder and no click, count or cues; the
  file's Click is not muted, because muting it is the guide's job
  (`engine_domain::guide`).

It was checked, not assumed. Every plain render's `.json` holds
`SESSION_TRACKS` as it was when the render ran:

- every track is the file's, under the file's names and folders
  (arrangements and multitrack-click: Click, Bass, Keys; drum-kit: its
  11; markers-only: none);
- none is muted, none has an effect, and every one is at 0 dB;
- `tracks_rendered` equals the file's track count.

No source was patched; nothing but this switch (and, for one session,
`full: true`) differs from the first set's commands.

| session | frames | seconds | sha256 | peak dBFS | LUFS (engine) | true peak (engine) | self-identical | switches |
|---|---|---|---|---|---|---|---|---|
| arrangements | 768000 | 16 | `5247cc377b5b…9f8525` | −2.4131 | −13.99 | −2.41 | yes | FTS_SESSION_PREPARE=0 |
| chart-repeats | 768000 | 16 | `2c355abba716…3e8390` | −12.0000 | −16.05 | −12.00 | yes | FTS_SESSION_PREPARE=0 |
| drum-kit | 768000 | 16 | `1cd68450865b…3ad3ec` | +0.3330 | −20.25 | +0.40 | yes | FTS_SESSION_PREPARE=0 |
| markers-only | 576000 | 12 | `c4d12623b1d7…30055d` | silence | −150 | −150 | yes | FTS_SESSION_PREPARE=0, MIX_RENDER full:true |
| multitrack-click | 768000 | 16 | `5247cc377b5b…9f8525` | −2.4131 | −13.99 | −2.41 | yes | FTS_SESSION_PREPARE=0 |
| same-name | 384000 | 8 | `330ec98eb8ad…f23ab1` | −5.9827 | −10.05 | −5.98 | yes | FTS_SESSION_PREPARE=0 |
| Waltz | 345600 | 7.2 | `da1b80ea5f6c…452a0f` | −11.9799 | −15.78 | −11.98 | yes | FTS_SESSION_PREPARE=0 |

Self-identity: every plain render is byte-identical across
`plain/renders/`, `plain/checks/again/` and `plain/checks/full/`, each
made in a fresh engine. The six sessions with items are also identical
to `plain/checks/trial/`. drum-kit's float master goes over full scale
(+0.33 dBFS), because nothing in the file turns it down.

**markers-only: the default render path writes nothing.** A song with no
items rendered by plain MIX_RENDER (`"to": "Bridge end"`) writes a
**0-frame** file, though its answer says `"seconds": 12`. This happened
in three fresh engines: the trial run, the first `plain/renders/` run
(since replaced), and the first `plain/checks/again/` run. The last is
kept in `plain/checks/default-path/`, with a copy of the trial's. With `full: true`, it writes the 12 s of
silence it says it rendered. So markers-only's plain reference is the
`full: true` render: the length MIX_RENDER was asked for and answered.
The manifest's `switches` column says so. In the first set, the guide's
tracks give the song items, so this never came up.

**What can't be turned off without a patch:** an arrangement made after
opening. `SECTION_INSERT` runs `organize_edit::insert`
(`engine-project/src/organize_edit.rs`), which always ends by generating
the guide again (`Guide::generate(GuideScope::All)`), whatever
`FTS_SESSION_PREPARE` says. The action takes no option against it, and
its description says so ("the guide is generated again with its cue";
`MARKER_INSERT`'s and `ORGANIZE_PRESS`'s say the same).
With prepare off, the Big Chorus branch came back with a Guide folder and
the file's Click moved into it, muted. So there is **no plain Big
Chorus**; the attempt was removed. Its audio would equal plain
`arrangements` anyway (see above). The seven plain sessions themselves
needed nothing beyond the one switch.

Against the new engine, `just reference` in this repository prints a table
for each set (`apps/studio/engine-assembly/src/tests/reference.rs`). At this commit,
**plain: 5 of 7 null**:

- arrangements, chart-repeats, multitrack-click, same-name and Waltz null,
  with difference peaks from −162.6 to −198.7 dBFS;
- drum-kit and markers-only are listed as expected to fail, each with its
  reason.

As opened, 0 of 7 null.

## The prepared set (`prepared/`)

The third set renders each song **as the old engine prepares it, without
its guide or its chart**: what its golden template and the application of
it make of the file, and nothing else. It is what the new engine's
`--prepare` (`Engine::prepare`, `golden-template`) is compared against.

**The old engine has no switch for "prepare on, guide off".**
`Prepare::for_song_in` turns organize, the chart and the guide on or off
together (`FTS_SESSION_PREPARE`); `Prepare::from_env`'s separate
`FTS_BLITZ_*` switches are read only by the Blitz window, not by
`SESSION_OPEN`. No source was patched. Instead, with the engine's own
actions and nothing else:

- **The chart is left out**: each session is staged without its `.kf`
  (`old-engine.py render --drop .kf`), so `Prepare` finds no chart beside
  it (`only_with_extension(dir, "kf")`). Only chart-repeats has one.
- **The guide is muted** after opening, by `TRACK_SET {"mute": true}` on
  the `Guide` folder and on each of `Guide/Click`, `Guide/Count`,
  `Guide/Guide` and `Guide/Shaker` (`--then`), before `MIX_RENDER`. The
  file's own click is inside the Guide folder (the guide moved it there and
  muted it as `Click Audio`), so it is silent too, as in the first set.

Checked, not assumed:

- markers-only, whose only tracks are the guide's, renders to **exact
  silence**, byte-identical to its plain render.
- chart-repeats' samples equal its plain render's for all 16 s of the
  file; its render is **60 s** long because `MIX_RENDER` renders to where
  the last item ends, and the muted guide's items run on (a length the new
  engine's song can't have: see the table's reason).
- Each render's `.json` holds `SESSION_TRACKS` as rendered: every guide
  track muted, everything else as prepared.

**Self-consistency:** every render is byte-identical across
`prepared/renders/`, `prepared/checks/again/` and `prepared/checks/full/`
(`full: true`), each made in a fresh engine.

```sh
OLD=/run/media/Development/wt/studio-ref-old-engine
O=/run/media/Development/studio/reference/6985ad98f
MUTE=(--drop .kf --then 'TRACK_SET={"track":"Guide","mute":true}' \
  --then 'TRACK_SET={"track":"Guide/Click","mute":true}' --then 'TRACK_SET={"track":"Guide/Count","mute":true}' \
  --then 'TRACK_SET={"track":"Guide/Guide","mute":true}' --then 'TRACK_SET={"track":"Guide/Shaker","mute":true}')
reference/render-old.sh $OLD $O/prepared renders "${MUTE[@]}"
reference/render-old.sh $OLD $O/prepared/checks again "${MUTE[@]}"
reference/render-old.sh $OLD $O/prepared/checks full --full "${MUTE[@]}"
python3 -I reference/old-engine.py manifest --renders $O/prepared/renders \
  --against $O/prepared/checks/again $O/prepared/checks/full --switches \
  --out $O/prepared/MANIFEST.tsv --work $O/prepared/work/renders --inputs $O/prepared/INPUTS.tsv
```

`prepared/INPUTS.tsv` equals `plain/INPUTS.tsv`. The manifest's `switches`
column says `staged without *.kf`; its `command` column lists the
`TRACK_SET` steps.

**What the prepared sessions hold**, as the old engine's own reads say
(`prepared/probe/muted2/*.json` beside the WAVs: `MIX_STATE` of every
track with each enabled effect's parameters, `SENDS_LIST` of every send,
and `MIX_EXPORT`'s `.RPP` in `prepared/probe/work/muted/`):

- every instrument in its group folder (`Bass/Bass`, `Keys/Piano`,
  `Vocals/Vox`), the folder's parent send off and a post-fader unity send
  to its bus under `MIX BUS/INST BUS` or `MIX BUS/VOX BUS`;
- `FTS EQ`, `FTS Comp` (and `FTS Saturate` on recorded tracks) on every
  bus, group and recorded track, **bypassed**;
- gain staging as **item volume**: same-name's `Bass DI` at 0.630973 (its
  measured level to -10 dBFS), drum-kit's mics to the reference kit;
- drum-kit's `Drums` folder at -7.90 dB (-23 LUFS short-term), its golden
  kit (Sum, Sample, Sub and Fund with a band-pass `FTS EQ` and keyed
  `FTS Gate`), its gates keyed by the triggers through pre-FX sends into
  channels 3/4, its Process folder (5 compressors, 7 reverbs, all muted);
- Waltz's `Vox FX` returns (Slap -6.7 dB, Verb Short -16.5, Verb Long
  -28.6, Oct- -29.4 on; the rest muted at -20) with their effects set.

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

# The Big Chorus arrangement (the first set's style), twice
reference/render-old.sh $OLD $O renders arrangements-big-chorus
reference/render-old.sh $OLD $O/checks again arrangements-big-chorus

# The plain set
reference/render-old.sh $OLD $O/plain renders --env FTS_SESSION_PREPARE=0
reference/render-old.sh $OLD $O/plain/checks again --env FTS_SESSION_PREPARE=0
reference/render-old.sh $OLD $O/plain/checks full --full --env FTS_SESSION_PREPARE=0
# markers-only's reference and its check, with full: true (see "The plain set")
reference/render-old.sh $OLD $O/plain renders --full --env FTS_SESSION_PREPARE=0 markers-only
reference/render-old.sh $OLD $O/plain/checks again --full --env FTS_SESSION_PREPARE=0 markers-only
```

`--env KEY=VALUE` sets a switch in the engine's environment and records
it in each render's `.json`. Each render's `.json` also holds the steps
it ran, the song's `SESSION_TRACKS` and `SESSION_SECTIONS` as they were
when it rendered, and MIX_RENDER's answer.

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
python3 -I reference/old-engine.py manifest --renders $O/plain/renders \
  --against $O/plain/checks/again $O/plain/checks/full --switches \
  --out $O/plain/MANIFEST.tsv --work $O/plain/work/renders --inputs $O/plain/INPUTS.tsv
```

`self_identical` counts the `--against` folders that have the session. The
first set's Big Chorus has only `checks/again`, so it reads `yes (1/1)`.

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
- No plain "Big Chorus": it can't be made without the guide (see "The
  plain set").
- No loudness tool beyond the engine's own was run. Its LUFS and true
  peak are in the manifest; a comparison should measure both sides with
  the same tool.
