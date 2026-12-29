# golden-template

Old Studio's golden template, whole, as data, and preparing a project with
it: what old Studio did to every song it opened (`engine_core::prepare`,
organize on), as one pure function whose actions run as one undo step.

## The data: `golden.styx`

| Part | What | From old Studio (`6985ad98f`) |
|---|---|---|
| `metadata` | 9 fields every name is read for (Section, Arrangement, Layers, Channel, Playlist, MultiMic, Performer, RecTag, Effect), 302 words | `MetadataFields`, `dynamic-template/src/metadata_patterns.rs` |
| `groups` | 116 groups (19 at the top), 30 field groups, 937 patterns, 164 exclusions, 70 field values, 2 tagged collections; each group's colour (116), icon (111), bus (23 attachment points) and slot band | `dynamic_template::default_config()`, `colors::color_for_path`, `icons::icon_for_path`, `buses::{is_attachment_point, bus_for_path}`, `music_catalog::groups::SLOT_BANDS` |
| `buses` | 18 buses, their parents, sources and 27 other names, colours | `buses::BUS_TREE` |
| `mix` | 45 effect slots with their settings; gain-staging targets; the kit's loudness; the Process folder; the golden kit; the vocal returns and their levels; gates; one-note tracks; triggers; order | `engine-mix/src/mix_chains.rs`, `engine-runtime/src/client/gain_stage.rs`, `apply/mod.rs`, `apply/live.rs`, `golden_session/shape.rs`, `engine-core/src/{prepare,fundamental}.rs`, cited part by part in the file |

`metadata`, `groups` and `buses` were written by running old Studio's own
code: `extract/dump.rs` (built in a scratch workspace that reuses the old
tree's lock file and `[patch]` tables, `extract/dump-Cargo.toml.txt`) prints
`default_config()` and the tables as JSON, and `extract/to_styx.py` writes
the Styx. `mix` was lifted by hand. The test `its_counts_are_old_studios`
pins every count above; `it_writes_back_what_it_read` round-trips the text.

## Old Studio's plug-ins, mapped (`effects.rs`)

Every effect is named and set in old Studio's words (`FTS Reverb`,
`"Decay Div" "1/4"`). `effects::TABLE` maps each plug-in to the rewrite's
effect id and its contract's parameter list, a setting by its name (the
same in both nearly everywhere), with the differences explicit:
`RENAMED` (the gate's Range is the rewrite's Reduction), `convert` (note
values as indexes, `Sync`/`Free` as a switch, `Bandpass` as `Band Pass`, an
EQ slope in 6 dB/oct steps), `NOT_IN_THE_REWRITE` (with why).

**Unavailable** (kept in the data, marked, reported when prepared):

- `FTS Unison` (the vocals' Wide return): the rewrite has no unison effect.

**Settings the rewrite's effect can't carry** (the effect is still added):

- `FTS Gate` `Key=Sidechain`: the rewrite's gate (`gate::parameters`:
  Threshold, Reduction, Length, Mode, Debleed, Ghost, Output) has no key
  input, so the trigger can't key it.
- `FTS Gate` `Attack`, `Hold`, `Release`: the rewrite's gate has none (its
  envelope is Length and Mode).

## Preparing (`prepare.rs`)

`prepare(state, golden, heard, fresh)`: the project and the template in,
the ordinary project actions out. Steps, in old Studio's order:

1. Filing: every top-level track into the template
   (`track_template::organize`), the buses made and fed.
2. The file's own Click (Count, Guide) muted.
3. Triggers muted, their post-fader sends pre-FX.
4. Unless it's a separated record: the kit's Process folder; gain staging
   (by listening: each drum mic's and bass DI's take peaks, as old Studio's
   `.reapeaks` cache gives them, to the reference kit's levels, as item
   gain; a track with a switched-on effect that answers to level, as an
   amp or a compressor, keeps the level that was set for); the Drums folder to -23 LUFS short-term (K-weighted, by
   listening); the golden kit; the vocal returns; gates keyed by the
   triggers; every track's chain.
5. The top level's order.

Prepared again, a project gives no actions. Against the old engine
(`reference/6985ad98f/prepared/`), the item gains it finds are old Studio's
to the last digit and the kit's fader to 8 parts in 10⁹.

**Not ported** (no project state for them yet, or nothing these sessions
play): hiding tracks from the track panel; the kit's kinds written on
tracks (`SESSION_MARK_KINDS`); the REFERENCES and REHEARSAL folders and
filing the song's reference; unwrapping a folder the multitrack came in;
the drums' colour shades (`drum-shades` is in the data); arrange's
collapsing of a group of one below the top (Drums/Drum Kit/Kick for a lone
`Kick In`); the vocabulary's fields and descriptors (performer, multi-mic…)
as sub-folders, and prefixes. A drum's fundamental is found from its
trigger read through a box resampler, where old Studio read through
REAPER's accessor: the band-pass's frequency may differ by a fraction of a
hertz.
