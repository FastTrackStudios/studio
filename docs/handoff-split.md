# Handoff: splitting Ignition, Session and Signal into separate apps (step 2 onward)

The branch is `rw/apps-split` in the worktree `/run/media/Development/t3-worktrees/rewrite/one-app`. Nothing is pushed: don't push, and don't merge into `rewrite` or `main`.

The tip is `d2df07b72` (when this doc was written; this doc's own commit sits on top of it).

## Goal

`apps/ignition` becomes its own app, built from small shared crates. It must not depend on the `studio` crate, so no chart, lyrics, notation or audio-editing code is linked into it.

After Ignition, Session gets the same treatment. Then Signal: on desktop first, then inside Session as a track insert, then on iOS. Web comes last for all three apps.

**Saturday 2026-12-12 is a show.** The combined Studio app is that show's build, so it must keep building, and its phone and launcher tests must stay green. Studio's assembly registers every part, so Studio's behaviour doesn't change.

## Owner decisions

- **Engine core.** It keeps the project, transport, setlists/songs, timeline playback, media and follow. Every other feature is its own crate, which an app's assembly registers:
  - lighting/DMX/stage
  - video
  - plug-in hosting
  - DSP
  - recording/comping
  - RPP import
  - the guide
  - Signal
  - chart
- **Unregistered actions.** They are refused with a clear reason (`ActionError::NotInThisApp`).
- **Style guide.** Follow the layout: contract, implementation, fake and assembly wherever a feature has a service.
- **Chart data types.** The `chart` crate stays in `actions` for now.
- **Porting.** Move code as it is, and simplify only where it pays.
- **Ignition gets no notation or lyrics views at all.** It does want a timeline, a lighting one:
  - one lane for the song's single reference audio: a waveform, for seeking and listening;
  - the shared sections and tempo map on top;
  - the lighting items as the arrangement below: cues, looks, hits, and the moments embedded in the song's `.ignition` show;
  - no multitrack audio, MIDI, chart or lyric lanes, and no audio editing.
- **Not decided yet; leave as is:**
  - the Instant/Beat setting;
  - a Console-style redesign of the show page;
  - the Home screen design.
- **Live busking keeps the Console look:** `console.css`, the amber colour, and the transport and bar.

## Done

| Step | Commit | What |
|---|---|---|
| 1 | `d2e240263` | The shared song primitive, split out:<br>- `song-base` (contract + fake), with sections, the tempo map and the reference;<br>- `song-base-project` (impl);<br>- `show-follow` (contract, the show-link follow protocol). |
| 2.1 | `0e18ce4b1` | The chart as a registered engine part:<br>- `engine-part` (library), defining `Part` and `Core`;<br>- `chart-part` (impl);<br>- the engine's part registry (`register`, `has_part`, `run_part`);<br>- `studio_assembly::engine_parts()`;<br>- `studio::start_engine` and the engine binary register those parts. |
| 2.2 | `d2df07b72` | Template preparation, the guide and colouring tracks by name, as a service:<br>- `song-template` (contract + fake);<br>- `golden-prepare` (now an impl, `GoldenTemplate`);<br>- `studio_assembly::song_template(project, media)`;<br>- engine tests use `apps/studio/engine-assembly/src/tests/template/mod.rs`, which keeps the old method names. |

**Effect:**
- `studio-engine` went from 941 crates to 641. The only chart-related crates left in it are `chart` (the kept data types) and `keyflow-annotate`, which comes in through `sampler-bank`.
- `cargo tree -p ignition` went from 1207 crates to 1153. Ignition still reaches every chart crate through the `studio` crate.
- Layout went from 492 problems to 490.

## Set aside

There is a stash on this worktree:

`stash@{0}: "2.3 WIP (untested): effects/hosting -> built-in-effects + effect-making crates"`

- It is the start of 2.3a: the engine's effects and plug-in hosting moving into the new crates `features/engine/plugin-hosting/built-in-effects` and `effect-making`.
- It touches 23 files.
- It compiled, but no tests ran on it.
- **Option 1:** pop it, then run the engine suite. Tests that make effects will need the effects registered in their engines.
- **Option 2:** drop it and redo the slice.

## Remaining plan

### 2.3: the rest of the engine becomes registered parts

Do these in order of payoff for Ignition's tree, one commit per feature. Use whichever pattern fits the feature:
- **Action-routed features:** a registered `Part`, as 2.1 did. An action of an unregistered part is refused with `NotInThisApp`.
- **Features apps call with typed methods:** a service contract (with a fake, and `// conformance:none.` plus a reason) and an impl, handed out by a `studio_assembly::<fn>`, as 2.2 did.

The features, in order:
- **a. Plug-in hosting and DSP:** built-in effects, CLAP hosting, `sampler-bank` and `sampler-engine`. This removes `keyflow-annotate` from the engine. The stash above is the start of it.
- **b. Video:** `VideoItems`, capture, pictures.
- **c. Recording and comping.**
- **d. RPP and old-session import.**
- **e. Signal:** the rig, `signal-engine`, and the live rig.
- **f. Lighting/DMX/stage:** a part that both Ignition and Studio register.

If a feature is too entangled to move safely, or moving it would change how Saturday's Studio build behaves, leave it and note why.

### 2.4: the timeline split

- **Already generic:** `features/project/timeline/arrangement-canvas` (ui) paints lanes and knows nothing about tracks or charts.
- **Where chart comes in:** `timeline-view-model`, which depends on `chart`, `chart-editing`, `chart-apply`, `score-items`, the MIDI crates and so on, and which `timeline-view` reads.
- **New crate: a shared timeline (ui).** It holds:
  - the ruler, the sections and tempo bands, the playhead, lanes, zoom/scroll and seek;
  - its own small lane model (rows, bands, items, and a slot painter), with no chart.
- **Move into it from `timeline-view`:** `bands.rs`, `moving.rs`, `presence.rs` (the parts that aren't editing), `painted.rs`, `meter.rs`, and the generic part of `slots.rs`.
- **New crate: a reference-waveform lane.** It reads the song's reference through `song-base` and the waveform in `timeline-view-model/src/waveform.rs`.
- **New crate: a lighting-items lane.** It holds cues, looks, hits and the moments embedded in the `.ignition` show (`lighting-item`, `timeline-view-model/src/hits.rs`).
- **Session keeps:**
  - `timeline-view`: the audio, MIDI and chart lanes, the track panel (`tcp.rs`), toolbars, `score.rs`, editing and `geometry.rs`;
  - `timeline-view-model`.

### 2.5: other crates that pull chart in

Split these by feature folder, not cfg flags:
- `launcher-home` (pulls in `chart-editing`);
- `session-people`;
- anything else `cargo tree -p ignition -i <chart crate>` shows.

### 2.6: Ignition's own crates

- **New `ignition-app` (ui):** the launcher shell plus Ignition's pages, the lighting pages only.
- **New `ignition-assembly`:** the engine core, plus the lighting part, plus the shared timeline with the two Ignition lanes.
- **`apps/ignition`** becomes a thin binary with no dependency on the `studio` crate.

### 2.7: the report

Give the owner the full before/after numbers (see "Measuring" below):
- `cargo tree -p ignition`: the crate count, and every crate in the chart check (see "Chart presence check" under Measuring), which must all be absent;
- the layout count;
- a fresh build time;
- the iOS binary size.

### Then

1. **Session:** the same treatment as Ignition.
2. **Signal:**
   1. on desktop;
   2. loaded inside Session as a track insert (Signal loads in Session like a plug-in);
   3. on iOS.
3. **Web** for all three apps.

## Must stay green

`/tmp/claude-1000/regress.sh` runs all of these. Recreate it from this list if it's gone.

```sh
cd /run/media/Development/t3-worktrees/rewrite/one-app
export IGNITION_RECITAL=/run/media/Development/tmp/ignition-recital/library \
       IGNITION_RECITAL_EMBEDDED=/run/media/Development/tmp/ignition-recital-embedded/library
direnv exec . cargo test -p launcher-model
direnv exec . cargo test -p launcher-view
direnv exec . cargo test -p launcher-home
direnv exec . cargo test -p song-base -p song-base-project -p show-follow -p show-link -p set-performance -p progress-view-model
direnv exec . cargo test -p ignition --features showcase --test integration -- seek:: recital:: home:: badge::
direnv exec . cargo test -p studio --features showcase,window --lib phone:: --lib launcher::
direnv exec . cargo check -p studio-web
direnv exec . cargo xtask layout          # count must not rise (490 at d2df07b72)
direnv exec . cargo check --workspace --all-targets
```

When a feature moves, run its own engine tests too, for example `cargo test -p studio-engine --lib chart:: --lib guide:: --lib prepare::`.

### The 35 engine tests that already fail

These 35 tests in `cargo test -p studio-engine --no-fail-fast` fail at `64f6e725c` (before any of this work) and still fail, unchanged, at `d2df07b72`. They are sample-accuracy, plug-in delay compensation, effects, sends, served, and "served names" drift. They aren't caused by the split; a slice must simply not add to them.

The list (also in `/tmp/claude-1000/split/fail-base.txt`; to compare, grep `^test .* FAILED$` from the log and sort):

```
a_delay_line_delays_by_its_length_across_blocks
a_delay_line_is_a_delay_whatever_its_length_against_the_block
a_hosted_clap_effect_renders_to_what_it_computes_by_hand
a_line_with_nothing_in_it_goes_cold
a_locate_is_declicked_where_it_is_heard_rendered_ahead
a_locate_is_declicked_where_it_is_heard_rendered_whole
a_locate_meets_from_its_first_frame_longer_than_the_declick
a_locate_meets_from_its_first_frame_shorter_than_the_declick
a_locate_while_playing_is_declicked_rendered_ahead
a_locate_while_playing_is_declicked_rendered_whole
a_looped_triangle_item_on_the_volume_nulls_at_every_block_size
a_muted_send_adds_nothing_and_a_panned_one_follows_the_balance_law
an_eq_parameter_has_one_number_on_its_slot_and_in_a_signal_chain
an_item_s_mute_lands_on_its_frame_and_old_saved_envelopes_still_load
an_item_s_volume_envelope_is_heard_sample_for_sample_at_every_block_size
an_offline_render_keeps_the_song_it_began_with
an_offline_render_sleeps_as_the_live_one_does_and_says_how_much
a_play_rate_the_players_dont_follow_is_refused
a_ramp_after_a_latent_plug_in_is_heard_on_its_frames
a_realtime_render_is_the_offline_render_sample_for_sample
a_send_at_minus_6_db_into_a_bus_adds_exactly_that
a_sent_copy_meets_the_direct_path_aligned_when_one_path_is_late
a_signal_blocks_slot_follows_its_values_numbered_as_the_signal_plugin
a_small_wav_projects_render_is_pinned_to_its_bytes
a_synced_delay_follows_the_transports_tempo
automating_a_hosted_plug_ins_gain_is_heard_within_a_hundredth_of_a_db
a_volume_ramp_to_minus_12_db_over_a_second_is_the_curve_sample_for_sample_at_every_block_size
every_action_answers_over_mcp_as_the_engine_serves_it
every_action_says_whether_the_engine_serves_it
every_device_host_name_is_served
every_history_file_and_comp_analysis_name_is_served
every_shape_over_a_sine_nulls_against_the_curve_at_every_block_size
only_the_current_song_of_a_set_made_ready_sounds
the_eq_is_built_in_flat_at_first_and_follows_the_slots_values
the_saturator_is_built_in_late_by_its_declared_latency_and_dry_at_mix_0
```

The full engine suite takes about 6 minutes; `tests/served.rs` alone takes about 320 s. Run it in the background.

## Measuring

### "Before" numbers

They were taken at `64f6e725c` in a separate worktree: `/run/media/Development/tmp/ign-before`, with its target at `/run/media/Development/tmp/ign-before-target`. Reuse it for baselines, and remove both once 2.7 is reported.

| Measure | Before |
|---|---|
| `cargo tree -p ignition` | 1207 crates (349 of them workspace crates) |
| Chart-related crates present | all of the list below |
| Fresh uncached debug build | 230 s, 1207 crates compiled |
| Debug binary | 524 MB |
| iOS executable | 369 MB |
| iOS ipa | 196 MB (the library is 105 MB of it) |

### Tree

Run:

```sh
direnv exec . cargo tree -p ignition -e normal --prefix none | sed 's/ (\*)//' | sort -u | wc -l
```

`tree-before.txt` in `/tmp/claude-1000/split/` is the "before" listing.

**Chart presence check.** Every crate matching this pattern must be absent from Ignition's tree:

```
chart|chord|keyflow|engrav|notation|lyric|score-items|midi-editor|timeline-view|lrc
```

That covers:
- `chart-apply`, `chart-editing`, `chart-heard`, `chart-midi`, `chart-reader`, `chart-part`, `chord-chart`;
- `engraver`, `engraving-canvas`, `keyflow-annotate`, `keyflow-lang`;
- `lyrics`, `lyrics-view`, `notation-view`, `score-items`;
- `midi-editor-*`, `timeline-view`, `timeline-view-model`.

The one exception is the `chart` data crate, which the owner said to keep for now. Report it separately.

### Fresh build

Use a fresh target directory and no cache wrapper:

```sh
CARGO_TARGET_DIR=<new empty dir> RUSTC_WRAPPER= direnv exec . cargo build -p ignition
```

Time it (`SECONDS`), and count the `Compiling` lines. Never clear kache to get there.

### iOS size

Build on airlock with `~/claude-scratch/tf-ignition.sh`:
- **Code transfer:** send the code as a git bundle into `refs/heads/b/apps-split` of `/Volumes/build-disk/development/studio/rw-one-app`, then run `git checkout --detach`.
- **One build at a time:** run only one `dx bundle` at a time. Check with `pgrep -f "dx bundle"` first.
- **Signing:** never modify `~/tf-rewrite-2/sign.sh`.
- **SSH:** connect with `ssh -o IdentitiesOnly=yes -i ~/.ssh/id_ed25519 rat@airlock`, and run commands inside `bash -c` with `</dev/null` and `PREK_ALLOW_NO_CONFIG=1`.
- **dx:** `DX=/nix/store/l62wp2mxfyy7pr9w2rxx3ysgdzhbgbdd-dioxus-cli-0.8.0-alpha.3/bin/dx`.

Report the executable size inside the `.app`, and the ipa size. Only build for measuring; uploading to TestFlight is a separate decision. When an upload is authorized, it goes to internal groups only, with `OTLP_ENDPOINT=http://100.68.255.30:4318`.

## Pitfalls hit

- **No assembly may depend on another assembly.**
  - `studio-engine` has kind `assembly`, so `studio-assembly` can't name `studio_engine::Engine`. The assembly hands out parts or services (`engine_parts()`, `song_template(project, media)`), and each app does the registering.
  - `studio-web-engine → studio-engine` is an existing violation.
- **An app may depend only on contracts, libraries, ui crates and assemblies, never on an implementation crate.** Apps reach impls through the assembly. (`studio → lan-carrier` is an existing violation.)
- **Contracts are `no_std`.** A contract type can't hold a `PathBuf`. `song-template` carries paths as `String`, and test helpers convert them.
- **Every new crate needs a budget line in `layout-budget.txt`, edited by hand.**
  - Never run `cargo xtask layout --record`.
  - When a count rises, say why in the commit message.
  - Many "was N" lines already exist, so compare problem counts, not individual lines.
- **Never `git stash` while new crates are untracked.**
  - A plain stash leaves those crates on disk while `Cargo.toml` loses them, and a build in that state rewrites `Cargo.lock`, which then blocks `stash pop`. It happened twice.
  - To recover: `git checkout Cargo.lock && git stash pop`.
  - For baselines, use the `ign-before` worktree instead.
- **Calling a service's methods on its `XRef` (`Arc<dyn DynX>`) needs the trait in scope:** `use x::X as _;`. A helper should take `&XRef`, not `&dyn X`.
- **Fakes:**
  - `#[architect::service(fake)]` generates `FakeX::new()`, `.on_<method>(…)` and `.calls()`.
  - The contract needs `[features] fake = ["architect/fake"]`.
- **Making crates:** create new crates with `cargo xtask new <kind> <name> <area/feature>`.
- **Warnings:** the many `unused import` warnings in signal-model, synth-dsp, sampler-bank and others predate this work.
- **Environment rules:**
  - Kill processes by pid only.
  - Never clear kache.
  - No repo-wide fmt.
  - Never change show files, sessions, sidecars or venue files.
  - Never restart the no-fx watcher.
  - Don't deploy the web anywhere.
  - On Voyager, only staging and read-only checks, and first check whether Studio is in use.
