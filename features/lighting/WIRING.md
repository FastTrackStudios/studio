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
feed then a stage-viz close on it (`stage_pane::CLOSE_KEY`, started with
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
  The safety rules' fixtures and strobe ceiling are the venue's too: its
  `safety.json` (`{"protected": [...], "venue_ceiling_hz": 10}`, each
  optional), laid over the show's own rules (its strobe use, what happens
  on stop, panic) where it plays.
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
  next frame (stage-viz's `venue_watch`), and each is one undo step (the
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

- **Busking** (faders, flash and swop buttons, a tap tempo, a grand
  master): each is a value the tick reads every frame, not a build. Add a
  small lock-free state the control side writes and the tick reads
  (`show_cook::tick::Shared` is the pattern: atomics, or a ring of
  messages for a press), and have `Lights::evaluate` apply it: a fader as
  a playback master (`light_playback::Playbacks::set_master`), a flash as a
  playback entry with its own player held by a press, the tap tempo as the
  `Tap` speed master (`SpeedMasters`), the grand master scaling dimmers
  before encoding. Actions: one table group (`busk.set_fader`,
  `busk.flash`, `busk.tap`, `busk.grand_master`) routed by `Engine::run`
  to the show engine's control. Nothing needs rebuilding, so a fader moves
  the lights in the next frame (25 ms at 40 Hz).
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
