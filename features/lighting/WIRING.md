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
