# Lighting: what the wiring needs

What's still to wire for lighting, beyond the lighting contracts' own
crates. Done and gone from here (round 6 of the showcase work, on
`rewrite`):

- **The profile and the venue's bindings** as stored state:
  `show.set_library` and `patch.set_bindings`, one record per entry in the
  document, in the `.session` text and its diff, in a project's building and
  clearing actions, tested in `project-conformance`.
- **Output patching as actions**: `dmx_output.*` and `dmx_output_read.*`,
  served by `Engine::run` once a DMX output is set. A universe goes out by
  sACN, Art-Net or a USB serial port (an "Open DMX" converter,
  `OutputKind::Usb`, #1157), or any of them together.
- **The cue list by hand** (`hand.go`, `hand.back`, `hand.go_to`,
  `hand.release`, `show::HandAction`): played by the lighting item player,
  not by `show-engine`. The hand take is one more layer of the items'
  evaluation (`show_cook::live_items`), above every clip, on wall time, so
  the show contract's rule holds between them (it takes over what it sets, a
  dimmer is the higher of the two). Two players at the outlet couldn't keep
  that rule: the outlet merges bytes, latest first, with no idea which is a
  dimmer. `show-engine` (the cue list on the timeline by a cue's own place)
  stays out of the engine until a song's cue list plays by its places as
  well as by hand.

## A fixture under test (the fixture tester)

`playback.test_fixture` / `playback.release_test` (`playback::Tests`, the
rule; `fixture-test`, the model and the bytes) hold one fixture's channels
above everything: its whole footprint, each attribute through its mode
(curves, 16-bit pan and tilt), a byte set by hand over that. The engine
keeps the tests (never in the document) and hands their bytes to the
outlet's `Source::hold`, which lays them over every frame the control side
reads (`Source::lights`): the DMX forwarding, the stage's sACN route, the
stage picture and `lights_read` all get the same bytes, the transport
playing or stopped. Nothing is built and nothing runs on the audio thread
or the lighting tick. A held fixture passes the safety clamp (it's laid
over after it, as a park of a DMX channel is): it's a technician's test.
The bytes are worked out when a test is pressed: a fixture moved to a new
address while held keeps its old one until the next press.

On screen: the Fixture Test screenset (`studio --screenset "Fixture
Test"`), and on the phone the Address editor's Test (Rig, Addresses), the
feed then a visualizer-3d close on it (`stage_pane::CLOSE_KEY`, started with
`--eye`/`--look`).

## A session and its venue (#1149, the owner: "pair any session with any venue with minimal adjustments")

A session is a show; a venue is a room with a rig in it. The session is
paired with a venue and holds nothing of it: open it with another venue
and it plays there, every name looked up again.

- **Venue-owned, never copied into a session:** the room and its model,
  the fixtures, their types and patch (addresses, places, orientations),
  the groups, the focus points and their coordinates, the position
  palettes that are focus points (metres in the room), the beam presets
  (raw fixture channels: a slot of these movers' gobo wheel, a level of a
  white emitter; its `beams.json`), the cameras, the
  profile's mappings (`patch.set_bindings`: which group a role is, which
  point a focus role is), and anything else in metres or DMX addresses.
  The safety rules' fixtures, where its moving heads may point and its
  strobe ceiling are the venue's too: its `safety.json` (`{"protected":
  [...], "movement": [...], "venue_ceiling_hz": 10}`, each optional), laid over the show's own rules (its strobe use, what happens
  on stop, panic) where it plays. A level or ceiling out of range is brought
  into it, with a note; a movement limit that can't be played keeps its heads
  dark and is the pairing's error, the venue played all the same.
- **Session-owned:** the show. Its lanes, clips, presses, hits, the desk,
  the schemes and colours, the intensity and FX palettes, the position
  palettes that are directions or pan and tilt (no place in the room),
  the library
  (the profile's effects, looks, tricks and scenes, which name no
  fixture). It names the rig only by names a venue answers: a role
  (`Audience`, `Vocal`, `Drums`, `Band Wall`), a focus point (`Audience
  Back`), a group (`Movers`, `Wall Bars`, `Towers`).
- **The link:** `show.venue` (`show.set_show_venue`), a venue's name
  among Studio's venues or its folder's path. `patch_import.import_venue`
  pairs: it sets the link (and the library, when the session has none),
  copying nothing of the rig in. Swapping the venue is setting the link.
- **Resolving names:** where the show is played, read or drawn
  (`show_import::pairing::paired`), the paired venue is read and stands in
  for the rig: its fixture types, patch, safety and the position and beam
  palettes it offers.
- **The venue cache** (`pairing::read`, one map in the process, allowed by
  a layout marker): sound because it's a pure read keyed by the venue's
  folder, its profile and its files' stamps (name, time written, length):
  a hit is exactly what reading the files would give, and nothing writes
  through it (a venue edit writes the file, which changes the stamp).
  When it's asked: whenever the engine follows the project (every session
  edit), on opening a session, on every lens call and on a venue edit made
  through Studio (`patch_import.set_venue_focus_point`,
  `set_venue_beam`, which make the stage
  again at once). So a venue folder edited by hand while a show plays
  reaches it at the next session edit or the next load, not the next
  frame: the stage is made on the control side, never on the DMX tick.
- **On a paired session, nothing puts the venue back** (the project's
  apply refuses it, typed `paired`, whoever asks: an action, a session
  text's diff, an agent): adding or changing a fixture type, a fixture,
  a group, a binding, a focus point, a position palette that's a point in
  the room, a beam palette, a protected fixture or the strobe ceiling. Taking one away is
  allowed (that's how a copy is dropped). Through the engine (`studio
  do`, an agent, a window) `patch.*` (but `set_venue` and `set_bindings`)
  and `fixture.add_type` / `replace_type` on a paired session edit the
  venue instead (`pairing::write_patch`, `write_type`): its
  `fixtures.json` record by record (every key the patch doesn't hold
  kept), `groups.json`, the focus points, its own types in
  `fixture-types.json`. The output follows at once, the 3D view from its
  next frame (visualizer-3d's `venue_watch`), and each is one undo step (the
  engine keeps the venue's files as they were; undo puts them back when
  it's the last step taken). `patch_import.rig` reads the rig compactly.
  A focus point also through
  `patch_import.set_venue_focus_point` / `remove_venue_focus_point` (the
  lens's `lighting.set_focus_point`), which write the venue's
  `palettes.json`; a beam preset through `patch_import.set_venue_beam` /
  `remove_venue_beam`, which write its `beams.json`.
- **A palette the show uses that the venue lacks** is never dropped by the
  migration: the session's copy is kept (answered `kept`) and stays an
  `unmapped` finding (fallback "the session's own copy") until the venue
  holds it.
- **A name the venue lacks:** a group the venue doesn't have plays as the
  role of that name where the profile binds one; a position palette it
  lacks plays as the profile's focus role of that name where there is one.
  Otherwise the target plays nothing: never a silent dark, each is a typed
  finding (`unmapped`: the name, what it was taken for, what uses it) in
  `pairing::unmapped` and `lighting.check`.
- **The desk:** session-owned, over names. `desk_convert.desk_from_rig`
  makes columns from the paired venue's groups, by group name (a group of
  masters' lamps as the group holding them, never as channel numbers); on
  another venue a column whose group isn't there is an `unmapped` finding,
  and `desk_convert.refresh_desk` adds that venue's groups' columns.
- **A session that copied a venue in** (before the pairing): opened, its
  copy (patch, fixture types, the venue-owned palettes) is dropped in
  favour of the paired venue (the link, or the copy's own venue name), as
  one step; every difference between the copy and the venue is reported,
  never kept silently (`patch_import.pairing` reads it, with the link and
  what's unmapped). The saved text then holds no coordinate and no
  address.

## Busking and sound input, now that lighting is live

The show is evaluated each DMX frame on the lighting tick
(`show_cook::tick`), from what plays now. Hand takes already work this
way: a command is done on the control side's copy of the hand's player
and swapped in before the next frame (`show_engine::ShowControl`). What
the two remaining live inputs need:

- **Busking**: see "Ignition's live busk" below (what's wired now and
  what's left).
- **Sound input** (beat, level, onsets driving cues' `sound` triggers and
  effects' speed): the graph routes audio to the player's `sound` port
  (`show_player::SOUND`, declared and not fed). The processor turns each
  block into a few numbers (level, onset, beat phase) and hands them to
  the tick with the playhead (`show_cook::tick::Where` grows the fields);
  the tick passes them to `Lights::evaluate`, where
  `CuePlayer::pending_sound_trig` and the trigger bus fire on an onset and
  a `Sound` speed master follows the beat. Analysis stays on the audio
  thread and is allocation-free; the graph change is `project-graph`'s
  (connect a chosen track's audio to every lighting player's `sound`).

## Ignition's live busk (the phone's main page, Macros, Looks, FX, Colour Presets)

The model is `launcher_model::busk` (the controls and what each press asks:
`Drive`), `live_fx` (hits, builds, fills, stops by tags), `gesture`
(momentary, tap, slide-to-lock), `auto` (the planner), `looks` and `desk`
(plain values the app makes from the desk). The app's glue is
`apps/studio/src/lights_busk.rs`: each `Drive` becomes `playback.*`,
`desk.*` and `palette.*` actions through the engine's existing playback
path, and a 40 ms clock (only while something runs on time) moves builds,
the groove's ring, the ending, next-beat landings and AUTO.

**Wired end to end (the lights change):**

- **Looks** are the show's desk data (`playback::Look`): cells over each
  look's own energy steps × five focus steps, recorded from what's live
  (`desk.record_look_cell`), recalled by `playback.recall_look` at the
  energy and focus faders: the recorded cells either side tweened
  (`playback::tween`, `Look::state`). Per family: the same entry both
  sides interpolates its level, rate, size and spread; an intensity or an
  effect on one side only fades with the fader; anything else (another
  colour, effect, gobo or position) switches at the midpoint. A column
  plays one entry and the desk evaluator has no blend of two palettes, so
  a true colour mix or a crossfade of two effects is a switch for now.
- **Energy is also the intensity**: below a look's first step
  `Look::state` scales its intensity and FX columns by `energy / first.at`
  (`playback::intensity`), so 0 is dark and nudging up fades the first
  step in; a library look's hits fade with it
  (`library_looks::intensity_at` in `strength_at`), and the Live page's
  Energy fader reads `Glow 45%` there (`PhoneLook::label`). No look has a
  black step: black, blue and walk-in are holds.
- **Library looks**: the Looks page lists Ignition's factory looks
  (`ignition_library::Library::shared()`); a tap seeds one onto the desk
  when it has no look of its name (`launcher_model::library_looks::seed`:
  each step at Dark, Silhouette, Ambient and All, each role's groups,
  found through the venue's bindings and the library's fallback chains,
  given the level entry nearest its level with the column's master making
  it exact, its colour from the role's preset slot (the entry named the
  colour, else the scheme slot it's written into), and the look's
  continuous effects from their step on, added to the group's FX column
  first where it has no entry for them), writes the look's default preset
  into the `Live` scheme, and lands it at its default focus as a person's
  press (`lights_busk::from_library`). Tested on Room 138's desk
  (`show-import` `src/tests/library_looks.rs`).
- **Walk-in, blue out, black out**: the saved look of that name, else
  made from the desk by data (`PhoneDesk::hold_presses`: the washes' warmest
  colour at 35% and a breathing effect where one is named so; the bluest
  at 20%; every level column out). Walk-in goes up when Ignition opens
  with nothing playing.
- **Hits, builds, fills, stops, the ending's swell and final hits**: picked
  from the effects whose tags the look's palette selects (desk entries'
  `tags`, library effects' tags kept on the desk, `desk.set_effect_tags`,
  else their library family); flashed, selected or, for a library effect
  a column hasn't, added to it (one undo step) and selected. A build's and
  a swell's strength is their columns' level and size.
- **AUTO's Plan mode** (a song whose session holds a plan or cues,
  `desk.plan`/`desk.cues`, written by `studio plan`): the busk's clock
  reads the transport (the beat and bar at the playhead, the regions in
  beats) and `launcher_model::plan_player` says what to press; each act is
  the busk's own press (`plan_player::as_presses`), so a person's press
  overrides it. A library look is seeded onto the desk first, a preset
  written into the `Live` scheme; a cue's roles and strength place and size
  its hit (`drive_with`).
- **Energy-relative hits** (a library look playing): each action's
  choices are its palette's band at the energy (`PhoneDesk::choices_at`);
  the pad shows the next FX and a press fires exactly it
  (`live_fx::next_fx`, a roll that holds still until something plays);
  a hit or fill is pressed only on the groups of the roles the energy and
  focus reach, its columns' level and size set to the look's hit strength
  at the energy, put back to full when let go (`lights_busk::shaped`).
  AUTO picks from the same bands.
- **STOP** (a stop effect, then the stage at 25%) and **STOP GROOVE**
  (frozen, ringing down): `playback.freeze`, the last sent bytes held over
  the outlet with intensity scaled; letting go puts back exactly what the
  desk and the show play (nothing under it changed). A freeze is a moment
  of the song it was pressed in: the transport starting (Studio's Play, a
  followed start, a setlist's) lets go of it (`let_freeze_go_on_play`,
  from the control loop's `link_tick`). Held over a Play, a STOP taken in
  a dark moment kept the stage dark through every song after it, the
  programmed show running unseen underneath (the recital, 2026-12-09).
- **GO MODE** (Immediate, Next-Beat, Queued), **BACK**, **crossfade**
  (`recall_look`'s fade: each selected column's clip fades in; what's
  released snaps), **half/double time** (every running effect's rate).
- **Masters**: `playback.set_masters`. The grand master scales the rig's
  intensity channels in the outlet on every frame (the timeline too); FX
  size and speed scale the desk's effect clips (their intensity and speed:
  the clip has no size of its own).
- **Focus**: the default front layer (front groups by name: Dark 0,
  Silhouette 0 with the back up, Ambient 30%, Lead 30% with the groups
  whose placed fixtures cover a lead point full, All full), unless the look
  is recorded at that focus. **Lead points**: the venue's focus points;
  movers aim by selecting their position entry of the point's name.
- **Colour Presets**: written into a `Live` scheme (the song's own slot
  names; its scheme kept) and played; looks naming a slot recolour.
- **Blind**: the stage view taken off the room's route (it keeps what it
  last drew).

**Left to do:**

- **The preview evaluation (Queued view, auditions, the detail pages'
  feed in Blind/Queued).** Design: the engine evaluates the desk a second
  time for the stage view only, with `Live` plus what's pending applied
  (`PlaybackAction`s replayed on a copy of `Live`, never the engine's), the
  same `desk_items::lights` and show-cook frame the outlet uses, into
  universes routed to the stage view instead of the outlet's (never to
  DMX out). An audition is one more flash on that copy. Until then the
  Queued view shows the room, and an auditioned hit is only named on the
  HIT pad (leaving Blind, the next live hit is it).
- **Every-frame busk state.** The masters and the freeze are already
  per-frame (outlet). A look's fade, the FX masters and the tween are
  presses (each a new `Live`), so a fader drag sends a press per step;
  fine at a thumb's pace. A lock-free state the tick reads would make the
  fader continuous.
- **AUTO's inputs.** Now: the tapped tempo and beat, the song's sections at
  the playhead (while playing), the looks, the tagged palettes, its own
  history. Later: sound analysis (onsets, level, beat phase) from the
  player's `sound` port (below), to fire on what's heard, not only on
  bars and sections.
- **Talking** is a toggle of its own: the House / Talking overlay laid over
  whatever plays (`Drive::Talking`, `lights_busk::talking`) by hand presses
  on its columns, laid again after each stage change. Its level holds
  because a recall's fade doesn't reach columns pressed after it; an engine
  layer above the look would make it one action and survive a recall
  without the re-press.
- **Realtime** (no set) has no session, so no desk: its Ignition pages show
  but don't play.
