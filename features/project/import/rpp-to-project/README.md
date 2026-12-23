# rpp-to-project

A REAPER project (`rpp::ReaperProject`) as the project actions that build
it, and a list of what it holds that they don't (`NotCarried`).

## Envelopes: every chunk and what it becomes (#1127)

| Chunk | On | Becomes |
|---|---|---|
| `VOLENV2` / `VOLENV` | a track | its volume after / before its effects |
| `PANENV2` / `PANENV` | a track | its pan after / before its effects |
| `WIDTHENV2` / `WIDTHENV` | a track | its width after / before its effects (kept; width isn't heard yet) |
| `MUTEENV` / `MUTEENV2` | a track | its mute, the value turned over (REAPER's 1 plays) |
| `TRIMVOLENV` | a track | its trim volume (`parameters::strip::TRIM_VOLUME`; kept, not yet heard) |
| `AUXVOLENV` / `AUXPANENV` / `AUXMUTEENV` | a track's receive | the send that receive became (the `AUXRECV` line it follows) |
| `PARMENV` | an effect | the effect's parameter by its index (the engine resolves it to a stable id when the plug-in lists one) |
| `VOLENV`, `VOLENV2` / `PANENV`, `PANENV2` | the master | the master's volume / pan |
| any other | a track | kept by its name (`other/<CHUNK>`), not played |
| any other | the master | noted, left out |
| `TEMPOENVEX` | the project | the tempo map |
| `<POOLEDENV>` | the project | an automation pool (its points, its length) |
| `POOLEDENVINST` | an envelope | an automation item of its pool: position, length, start offset, play rate, loop, mute; REAPER's baseline (the curve's centre, 0.5 leaves it) less half the amplitude is ours (the curve's bottom) |
| `AUTOMODE` | a track | the track's automation mode |
| `ACT`, `VIS`, `ARM`, `LANEHEIGHT`, `DEFSHAPE` | an envelope | bypassed (when not active), visible, armed, its lane's height, its default shape |
| `PT` | an envelope | its points: time, value, shape (`Shape::from_reaper`), bezier tension |

Not carried yet: `SPEEDENV`, `PITCHENV`, `MASTERPLAYSPEEDENV` (the project's
play rate), parameter modulation (`<PROGRAMENV`: LFO, parameter link, audio
control), pooled items on an effect's envelope (noted), the project's
"timebase for envelopes". Written back out by `project-to-rpp`: a track's
own envelopes (volume, pan, width before and after its effects, mute, trim,
one kept by name), their points' shapes and tensions, the automation items
and their pools, `AUTOMODE`, the receives (`AUXRECV`) and hardware outputs
(`HWOUT`) and each receive's envelopes, the master's volume and pan
envelopes (`MASTERVOLENV2`, `MASTERPANENV2`, as REAPER saves them) and an
item's volume, pan and mute envelopes; a hardware output's, an effect's or
the master's trim or width envelope, and one timed in beats that plays
automation items, are listed as not written (any other timed in beats is
written in seconds, where it plays). A track's chain of JS effects, VST3s, VST2s, CLAPs and Audio
Units is written too, each as REAPER finds it, with its state (a VST3 by
its class id, a VST2 by its file, a CLAP by its id, an AU by its name);
one holding anything else (Studio's own blocks) is listed whole. A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`,
ReaEQ taken out), read and written here, renders in REAPER sample for
sample as REAPER's own file does.
The fixtures for the newer rows are written by hand from the format and
not yet checked against a file REAPER saved.
