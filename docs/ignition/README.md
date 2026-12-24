# Ignition: programming light shows

Ignition is Studio's lighting system for live shows: a library of **looks**,
**colour presets** and **effects**, played by hand from the phone (busking) or
from a per-song **plan**, with the few moments a plan can't say written into
the song as **intent cues**. Every show is written against **roles** (key,
wash, back, beams…), never fixtures, so it runs on any venue.

This page is three things at once:

1. **A how-to for people** programming or busking a show.
2. **The guide agents read before programming a light show.** If you are an
   agent: read this page, then [concepts](concepts.md), then
   [the workflow](workflow.md), and follow the workflow.
3. The entry to **[REFERENCE.md](REFERENCE.md)**, every look, preset, generic
   action and effect in the library, generated from the library files so it is
   never stale.

| Page | What it holds |
|---|---|
| [concepts.md](concepts.md) | Venue vs show, roles and places, looks, energy, focus, Talking, colour presets, effects, energy-relative hits, the live actions, holds, masters, tempo, Live/Queued/Blind, AUTO |
| [layers.md](layers.md) | The two layers (system ~95%, song intent cues the rest), the plan format, the intent-cue format, the per-venue override, the runtime layering |
| [venues.md](venues.md) | Making a show portable: mapping a rig to roles, sides and order, fallbacks, the strobe ceiling, unmapped findings |
| [workflow.md](workflow.md) | Step by step: programming a new show (for agents and people) |
| [mcp.md](mcp.md) | `ignition mcp`: Ignition's MCP server, registering it in Claude Code, the jobs an agent does through it, busk looks for the Console |
| [examples.md](examples.md) | Worked examples: DTLA's opening, a template rock song, Out Of The Black's hits, one show on two venues |
| [recital-actions.md](recital-actions.md) | JT's Senior Recital read song by song: how it does hits, fills, builds, stops and endings, which patterns became the generic actions and library looks, the coverage of the show by the factory library (95.3%), the mapping method, and two songs rebuilt from the library and rendered beside the designer show |
| [REFERENCE.md](REFERENCE.md) | The library, generated |
| [pages/](pages/README.md) | Ignition's main pages at desktop, iPad and iPhone sizes, 2× (`just ignition-pages-gallery`, on the made-up library), generated |

## How much a show needs beyond the library

The bar: about 95% of a show by time is the library's looks, the six
actions, energy and focus; the rest are a song's signature moments, written
as intent cues. JT's Senior Recital measures **95.3%** (68.8 minutes, 18
songs; [recital-actions.md](recital-actions.md), "Coverage", with the list
of what stays song-specific). When a new show falls short, the gap is a
library change (a look, a continuous effect, a promoted effect, a generic
action), made as that page shows.

## The rule: add to the library, not a one-off

When programming a show reaches for something the library doesn't have (a
look, a colour preset, an effect, a hit type, a tag), **add it to the main
library**, named by what it does, not by the song, and use it from there.
Don't make a one-off in the song or in your user folder and leave it there.

- **Why:** every show gets better when the library does. A one-off helps one
  song once; a library item helps every show after it, on every venue, and the
  busker can reach it live.
- **How:** see "Promoting an item" below. A look or preset is a JSON file, an
  effect a Luau file; then regenerate the reference (`UPDATE_REFERENCE=1 cargo
  test -p ignition-library tests::reference`), bump the library version, and
  open a PR.
- **When a one-off is right:** a moment that only makes sense in one song
  (Out Of The Black's 55 stabs) is an **intent cue** in that song, built from
  library pieces. User-custom looks, presets and effects stay possible for a
  person's own taste; they just aren't where a show's missing piece belongs.

## The generic actions

Every look plays all six live actions, whether it says anything about them
or not. The factory library ships a **generic action** for each, in
`features/lighting/ignition/ignition-library/library/actions/` (compiled into
every build, desktop, iOS and web, like the looks; no bundle step copies
them). The full table, generated, is [REFERENCE.md's "Generic actions"](REFERENCE.md#generic-actions-wired).
They were derived from the recital show: [recital-actions.md](recital-actions.md).

| Action | File | What it does | Parameters |
|---|---|---|---|
| **Hit** | `actions/hit.json` | a sharp bump on the beat falling straight back to the look: soft colour bump low, wash bump in the middle, full-rig flash at the top | `decay_beats` |
| **Fill** | `actions/fill.json` | a drum-fill roll across the groups, held as long as the button: comet low, chase at eighths, strobing chase at the top | `length_bars` |
| **Build** | `actions/build.json` | a riser climbing to full over its bars (the Build fader or length), a quickening chase/strobe at the top, letting go into the next look | `length_bars` |
| **Stop Groove** | `actions/stop-groove.json` | no effect: what plays freezes and rings down; letting go resumes the look (the Ring control, 2 beats by default) | `ring_beats` |
| **Stop** | `actions/stop.json` | a hit-stop: everything cut dead on the cue (`hit stop`), each group's top row held as the accent, then the stage settles low | `settle` |
| **Ending** | `actions/ending.json` | held, a swell (bloom low, white-out at the top); let go, the final crash (`crash`), then the fade over the ring time | `ring_beats`, `crash` |

**A file's fields.** `name` (what the key says), `action` (the file's
stem), `about`; `palettes`: energy bands like a look's (`energy`, `weight`,
`any` tags) over the effects the desk offers; `effects`: per energy band,
library effects **by name**, played when the desk offers nothing the bands
select (so an action always has something, even on a phone whose effect list
hasn't been read); `crash` (Ending's final hit); `timing` in musical time:
`decay_beats`, `length_bars`, `ring_beats`, `settle` (0 to 1). Effects are
named, never fixtures: they play on the groups the desk runs them on, so the
same file works on every rig, and colour effects take the look's preset.

**Resolution, at every press** (`ignition_library::actions::resolve`,
`PhoneDesk::action_choices`):

1. **The look's own**: a library look's palette band for the action at the
   energy now (or a desk look's palette), when it finds an effect on the desk.
2. **The user's generic action**: `<data dir>/studio/lighting/actions/<action>.json`.
3. **The factory's generic action**: its bands over the desk's effects,
   else its named effects at the energy.

Stop Groove is never a look's: it freezes whatever plays. The keys say where
the FX comes from: the look's own shows just the effect's name, a generic
action's shows `Generic · flash` (`Mine · …` for the user's own), and the
controls panel names the action (`flash · Generic Hit`); the panel's
controls (picker, Ring, Bars, Settle, Crash) work the same for both.

**Overriding one.** Copy the factory file into
`<data dir>/studio/lighting/actions/` (same file name), change it, and it
plays wherever a look has nothing of its own, from the next time Ignition
opens. A file that doesn't read is left out and the factory's plays. Delete it
to get the factory's back. To change one for everybody, edit the factory file
in the repo (then bump the version and regenerate the reference, as in
"Promoting an item"). To give one look its own Hit instead, add a `hit`
palette to the look.

## Status: what plays today, what is data

The library is ahead of the engine on purpose: the formats are fixed and
checked now so shows can be written against them, and the engine catches up.
Every field the engine can't read yet is stored anyway and marked **data**.

| Piece | Status |
|---|---|
| Effects: Luau files, hot reload, user folder over factory | **wired** |
| Effects' `kind`, `weight`, `tags` select the busk's Hit/Fill/Build/Stop/Ending FX (`list_effect_files` answers them; the busk's palettes match on them, else on the family) | **wired** |
| Effects' places, normalised (`f.side` −1..1, `f.height`/`f.depth` 0..1, `f.rank`, `f.column`/`f.columns`, `f.row`/`f.rows`, among the fixtures an effect plays on) | **wired** (`light_effect_library::places`); every library effect reads these, none reads metres or group names |
| Effects' `not_portable` (why one only reads right on one rig) | **wired** in `list_effect_files`; shown in the reference (no factory effect carries it now) |
| Effect aliases (`alias`: a song's old name for a merged effect, with that song's settings) | **wired**: sessions naming the old name play the merged effect; live palettes never pick an alias |
| The busk: looks as energy × focus cells, walk-in/blue/black out, live FX by tags, Stop/Stop Groove, Ending, masters, Colour Presets, Live/Queued/Blind, GO/BACK, AUTO | **wired** (see `features/lighting/WIRING.md`, "Ignition's live busk") |
| Energy is also the intensity: below a look's first step the whole look (its levels, continuous effects and hits) fades to dark at 0; every library look's first step is at 0.2, so every look fades from dark (a library test holds it), its palette bands and hit-strength curve moved with its steps so the first step picks its lowest band (a test holds it); a look built on the desk spaces its steps from 0.2 to 1 too (saved steps keep their places); the Energy fader reads `Glow 45%` there; black, blue and walk-in are holds, never energy steps | **wired** (`playback::intensity` in `Look::state`, `library_looks::intensity_at`, `PhoneLook::label`, `playback::evenly`, `looks::evenly`) |
| Library looks on the desk: picked on the Looks page ("From the library"), seeded onto the show's desk from each role's levels at each step and focus through the venue's roles (towers play as the back and movers as the beams where a step doesn't name them), the effects their continuous layer needs added to the desk, the default preset written into the `Live` scheme, then played as a person's press | **wired** (`launcher_model::library_looks::seed`, `lights_busk::from_library`); Lead is left to the busk's front layer |
| Energy-relative hits: while a library look plays, Hit, Fill, Build, Stop and Ending pick from its palette's band at the energy now (weight and tags; an effect that says its kind plays only as that action), the pick shown on the pad is the one a press fires, a hit or fill plays on the roles the energy and focus reach (lead → back → all; never the faces in Dark or Silhouette) at the look's `hit_strength` | **wired** (`PhoneDesk::choices_at`, `live_fx::next_fx`, `lights_busk::shaped`); a desk look of the busker's own picks from its whole palette as before |
| Colour presets with role slots and section variants | **wired** where a library look or a plan plays: its preset (a section's, or a variant of the song's) written into the `Live` scheme, back/accent/front/hit into Primary/Secondary/Tertiary/Accent, and a seeded look's colour columns taking each role's slot; the Colour Presets page still lists the show's own or ones made from its colours |
| Role vocabulary: `towers`, `blinders`, `strobe` | **wired**: profile roles (`Towers`, `Blinders`, `Strobe`) a venue binds; Room 138 binds `Towers` to its tower lamps |
| Fallback chains between roles | **wired** for the chains the profile declares (`Towers`, `Blinders`, `Strobe`: a show naming one a venue lacks plays on its fallback, `show_import::pairing`); the rest are **data** (`ignition_library::resolve`), and a name with no binding and no fallback is an `unmapped` finding |
| Venue strobe ceiling | **wired** (a venue's `safety.json`) |
| Moving heads kept off the audience: pan and tilt limits, a top speed, keep-out boxes | **wired** (a venue's `safety.json`, `movement`; [venues.md](venues.md#strobe-ceiling-and-safety)); no venue sets any yet |
| Per-song plans and intent cues stored in the song's session (the desk's `plan` and `cues`; `studio plan`, `desk.set_ignition_plan`/`set_ignition_cues`) | **wired** |
| AUTO's Plan mode: sections by region name or bars, each section's look (seeded from the library), energy (and ramps), focus, preset (and variants), timed actions with pinned FX, held lengths, a person's override until the next section, Follow plan | **wired** (`launcher_model::plan_player`, `lights_busk::play_plan`) |
| Intent cues at `bar.beat` times and `follow` rules on the beat or every n bars in named sections: hits and stabs (by role, at their strength), blackouts for their beats, stops, builds, swells; `move` and `pattern` fire an effect of their tags on their roles | **wired** |
| Intent cues' `follow` on drum pieces or markers, `order`/`side`/`zone`/`points` targets, per-attribute `timing`, `cut-except` as a cut (it plays as a hit on its roles), cue modes (All / Hits only / Off) and the per-venue override | **data** |
| Factory/user layering of looks and presets, update report, stale overrides, findings for removed items | **data**: pure functions in `ignition_library::layers`; the effect folder already layers factory and user |
| Generic actions: every look plays Hit, Fill, Build, Stop Groove, Stop and Ending; where the look has nothing of its own (or nothing on the desk), the user's generic action, else the factory's (`library/actions/`), by tags then by named library effects; the keys say `Generic` | **wired** (`ignition_library::actions`, `PhoneDesk::action_choices`, the Console's keys) |
| Talking: a toggle of its own (next to Focus), the House / Talking overlay laid over whatever plays at its own `level`, whatever the Energy fader (0 too) and the focus; its key on the key groups lighting the venue's talking point (else the centre, else the lead), the audience and house through their roles, in its white preset; on again after every stage change, its columns given back when off; House / Talking on the Looks page and in a plan section is the same toggle, an older `talking` focus reads as it | **wired** (`launcher_model::talking`, `Drive::Talking`, `lights_busk::talking`, `plan_player`) |

## Where the library lives and how it updates

### On disk: two layers

| Layer | Where | Who writes it | On install or update |
|---|---|---|---|
| **Factory** | In the Studio binary: `features/lighting/effects/light-effect-library/library/*.luau` (`light_effect_library::shipped::FILES`) and `features/lighting/ignition/ignition-library/library/**/*.json` (`ignition_library::FILES`), compiled in with `include_str!`, like the fixture types and the default profile | This repository, through PRs | Replaced wholesale: it *is* the binary |
| **User** | `<data dir>/studio/lighting/`: `effects/` and `actions/` (today), `looks/` and `presets/` (designed). `<data dir>` is `~/Library/Application Support` on macOS and `$XDG_DATA_HOME` or `~/.local/share` on Linux (`dirs::data_dir()`, `studio_config::Config::lighting_effects`) | The person, Studio's editors, agents (`effect_library.*`) | Never touched |

This builds on what is already there rather than adding a path scheme: the
effects have shipped in the binary with a user folder laid over them since the
effect library landed (`effect-library-folder`), and `studio.styx` already
names a `factory_presets` folder for plug-in presets the same way. A bundle
gets the factory library with the binary, so an installed Studio needs no
checkout and nothing can drift: the factory library is exactly the version of
the code that reads it.

**Why read-only factory:** an update must be able to replace it without asking
anybody, and a person's work must never be lost to an update. So the person
never edits the factory copy; they edit a user copy.

### Resolution: user over factory

- An item's id is its kind and name: `effect/glimmer`, `look/cinematic-hang`,
  `preset/night` (`layers::item_id`). A user item of the same id **shadows**
  the factory one; the factory one comes back when the user file is deleted.
  This is how effects behave today.
- **Editing a factory item saves a user copy** that shadows it. Studio records
  which factory version the copy was made from (its fingerprint, in
  `<data dir>/studio/lighting/overrides.json`, designed) so it can tell later
  whether the factory item has moved on.
- Every item has an **origin** (`layers::Origin`), shown on the Looks, FX and
  Colour Presets pages and by `list_effect_files`:

| Origin | Means | Shown as |
|---|---|---|
| `factory` | shipped, untouched | no mark |
| `user` | the person's own; no factory item has its id | "user" |
| `override` | the person's copy shadows a factory item | "user override of factory" |
| `override_stale` | the factory item changed after the copy was made | "factory updated since you overrode it": keep mine, take the new one, or compare |

Today `list_effect_files` answers `origin: shipped | user`; telling an
override from a plain user effect and the stale case are designed, not yet
wired.

### Versioning and updates

- The factory library has a version, `library/library.json`'s `version`
  (CalVer with a counter, `2026.12.09.1`), printed at the top of
  [REFERENCE.md](REFERENCE.md). Bump it whenever anything in the library
  changes: the reference test refuses a changed library at an old version.
- `library/factory-inventory.json` is the factory's inventory at that version:
  every item's id and fingerprint (FNV-1a of its file, `layers::fingerprint`),
  effects included. It is regenerated with the reference.
- **On first run after an update** (designed): Studio compares the inventory it
  last saw (`<data dir>/studio/lighting/factory-seen.json`) with the one now
  installed (`layers::update`) and reports *library 2026.12.09.1 → 2027.01.15.1:
  4 added, 2 changed, 1 removed*, listing each, with any of the person's
  overrides that became stale. Then it stores the new inventory.
- **A removed item never crashes a show.** Plans, cue files, desk looks and
  sessions that name an item no layer answers any more get a typed finding
  (`layers::Finding`: the item, what used it, `removed` or `unknown`, and what
  plays instead: the previous look, the look's default preset, or the action is
  skipped), shown with `lighting.check`'s `unmapped` findings. So remove
  factory items rarely; prefer renaming the file and keeping the old one until
  shows have moved.

### Promoting an item

Promoting a user item to the factory is moving it into this repository:

1. Copy the file from `<data dir>/studio/lighting/…` into the library folder
   (`light-effect-library/library/` for an effect, `ignition-library/library/
   looks|presets/` for a look or preset). Name it by function.
2. Fill in what the library asks of every item (an effect's `kind`, `weight`,
   `tags`, `about` with " — where it belongs"; a look's intent, roles, steps,
   palettes…). Use roles only; if it reads room metres, group names or lamp
   counts, say so in `not_portable` or make it portable.
3. A new effect file also goes in `shipped::FILES`; a new library file in
   `ignition_library::FILES` (the tests list what's missing). A new recipe
   effect means re-baking the default profile: `cargo run -p
   light-show-authoring --example bake-profile --
   features/lighting/shared/lighting-data/data/profiles/ignition.ig-profile`.
4. Bump `library.json`'s version, run `UPDATE_REFERENCE=1 cargo test -p
   ignition-library tests::reference`, then `cargo test -p ignition-library -p
   light-effect-library`.
5. Open a PR. Once it ships, everyone has it on their next install or update,
   and the person's own copy shows as an override of the factory item they can
   delete.

## Where things are

| What | Where |
|---|---|
| Effects (factory) | `features/lighting/effects/light-effect-library/library/` |
| Looks, presets, generic actions, roles, example venues, plans, cues (factory) | `features/lighting/ignition/ignition-library/library/` |
| Their formats, in Rust | `features/lighting/ignition/ignition-library/src/format.rs` |
| The default profile (roles a venue binds, colours, the baked recipes) | `features/lighting/shared/lighting-data/data/profiles/ignition.ig-profile` |
| The busk's model and its wiring | `features/places/launcher/launcher-model` (`busk`, `live_fx`, `auto`), `apps/studio/src/lights_busk.rs`, `features/lighting/WIRING.md` |
| Changing a running show from an agent | `docs/agents/lighting-live.md` |
| The design analysis behind the library (JT's Senior Recital) | summarised in [layers.md](layers.md) and [examples.md](examples.md) |

Why two folders: the effects are loaded and evaluated by the effect runtime
(`light-effect-library`, Luau), and were already shipped from there; looks,
presets and the rest are plain data read by `ignition-library`. Both are the
factory library, versioned together by `library.json` and listed together in
the reference.
