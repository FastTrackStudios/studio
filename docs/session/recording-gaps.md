# Recording in Session: the basic workflow, and what's missing

The journey a newcomer takes, in the Session app's own UI (not only the
engine command line or MCP):

1. open Session;
2. make a new session;
3. add an audio track, arm it, pick its input, monitor it, record a guitar
   from the audio interface;
4. add a MIDI track with an instrument, record from a keyboard;
5. play it back, undo and redo, save and reopen.

How this was found: by reading the code on `main` at `dd17b6d08`
(2026-12-15), the UI down to the engine, and the tests that cover each
step. The app wasn't run on battleship before the work moved to Voyager,
so every line below is still to be confirmed in the running app (`session
look`, or the app's MCP `studio.look`), and each confirmed or corrected
there.

## The walk

| # | Step | Today | Where |
|---|---|---|---|
| 1 | Open Session | works | `apps/session/src/main.rs` → `studio::launch::main_as(Product::Session)`. With no arguments it reopens the latest session, or makes an empty one (`apps/studio/src/launch/mod.rs`). |
| 2 | New session | works | Toolbar **New**, Session only (`apps/studio/src/screen.rs`, around 2786–2839) → `launcher::press_new` → `Engine::new_session` (`apps/studio/engine-assembly/src/parts/session.rs`). |
| 3a | Add a track | works | Toolbar **+ Track**, or double-click the empty track panel (`timeline-view/src/tcp.rs`) → `TrackAction::AddTrack`. Every track is the same kind: there's no audio, MIDI or instrument track to choose. |
| 3b | Arm | works | The track panel's `arm` (`tcp.rs`) → `MixerAction::SetRecordArm`. Not on the mixer strips. |
| 3c | Pick its input | works for audio | The track panel's `input` opens `InputList` (`tcp.rs`, from 148): no input, each open channel by the card's name, the stereo pairs, the input device. → `MixerAction::SetInput` (`Input::Audio`, `Input::Stereo`). The desktop engine opens up to 64 inputs. |
| 3d | Monitor | works | `monitor` steps off, on, auto → `SetMonitoring` (`tests/input_monitoring.rs`). |
| 3e | Record audio | works | Toolbar **Record** or the transport bar → `RecorderAction::ToggleRecording`. The recorder writes WAV takes (`features/project/recording/recorder/src/writer.rs`) and each lands as an item (#1241; stereo takes #1287). |
| 4a | A track with an instrument | partial | Add a track, then the **Signal** screenset (`screen.rs`, "pick a track in the mixer"): its chain editor's catalog has `fts:synth` and `fts:sampler`. Hosted plug-ins aren't offered there: the catalog is built with `catalog(Vec::new())` (`screen.rs:2882`). Nothing in the timeline or the add-track gesture says so. |
| 4b | Pick the keyboard | **missing** | `InputList` offers audio channels and stereo pairs only, never `Input::Midi` (`tcp.rs:153–156` use `input_choices` and `stereo_choices`; `mixer-view-model/src/input.rs` can name a MIDI input but nothing offers one). No screen turns a MIDI port on (below). |
| 4c | Record MIDI | engine only | The engine plays an instrument from live MIDI and records MIDI takes (`engine-assembly/tests/midi_in.rs`, `midi_record.rs`); from the UI it can't be reached (4b). Recorded items edit in the **MIDI** screenset. |
| 5a | Play back | works | Toolbar **Play/Stop**. |
| 5b | Undo, redo | keys only | Ctrl+Z, Ctrl+Shift+Z (REAPER's 40029/40030, `key-profiles/src/commands.rs`) → `HistoryAction`. No button or menu. |
| 5c | Save | **missing** | Ctrl+S (40026) is in the not-yet list (`key-profiles/src/commands/not_yet.rs:21`) and no control sends `project_file.save_session`. Every step is kept in `.session-history` as it happens, so nothing is lost; only the `.session` text waits for a save (MCP, `studio do`). A newcomer looking for Save finds nothing. |
| 5d | Reopen | works | Toolbar **Open ▾** lists recent sessions; a fresh start reopens the latest. Save and reopen is tested over MCP (`apps/session/tests/integration/mcp.rs`). |

## MIDI inputs: off, and picked by place in a list

Two things stand between a keyboard and a track, even once the UI offers
MIDI:

- **Every MIDI port starts off.** The app opens the computer's MIDI at
  start (`apps/studio/src/devices.rs:91` → `Engine::open_system_midi`), but
  a new input's settings are `enabled: false`, as REAPER has them
  (`midi-device/src/lib.rs`, `InputSettings`). Only an enabled input gets a
  slot on the audio thread (`midi-ports/src/lib.rs`, around 369–376), and
  only `MidiDeviceAction::EnableInput` turns one on. No screen sends it, so
  in the app no keyboard is ever heard.
- **A track's input names a port by its place in the list.**
  `Input::Midi { device: Some(n) }` is the n-th MIDI input the computer
  lists (REAPER's device number; `engine-assembly/src/parts/mix.rs`,
  `Live::route`). The list counts every input, disabled ones and `Midi
  Through` included, and the order follows what's plugged in, so a track
  set to the Launchkey can hear the S88 after a replug or on another
  machine. A port that isn't enabled routes to nothing (`usize::MAX`), with
  no word. `device: None` (every input) hears only the enabled ones.

What to do: choosing a keyboard in a track's input list turns that port on
(the engine enabling any input a track names is the robust place: it holds
for a session reopened, too), and a track's MIDI input is kept by the
port's name or id beside the number, so a replug doesn't move it.

## The gaps, in the order the journey meets them

1. **No kind of track to add.** `+ Track` makes a plain track; an
   instrument track (a MIDI input and `fts:synth` on it) is several screens
   away. Wanted: `+ Track` offers Audio and Instrument.
2. **No instrument from the timeline**, and the Signal screenset's catalog
   has no hosted plug-ins (`catalog(Vec::new())`).
3. **No MIDI in the input list** (4b).
4. **MIDI ports start off, with no screen to turn one on**, and a track's
   MIDI input is a place in a list (above).
5. **No Save**: Ctrl+S unbound, no button (5c).
6. **Undo and redo by keys only** (5b).
7. Arm, input and monitor only on the track panel, not on mixer strips.

## Testing it deterministically

- **Audio in:** `audio_device::fake::Microphone`
  (`features/engine/devices/audio-device/src/fake.rs`): silent, given
  samples, looping, or a loopback from the outputs; the offline device takes
  it (`with_input`), and `Engine::play_at_inputs` feeds an offline engine.
  `engine-assembly/tests/studio_parts` starts engines as the app does.
- **MIDI in:** `midi_ports::fake::Computer`
  (`features/engine/devices/midi-ports/src/fake.rs`): a computer to plug
  keyboards and synths into. `Computer::ports` gives the real `MidiPorts`
  over it, so the audio thread reads them as it reads hardware; a message
  has arrived when it's been sent, stamped by `midi_ports::Clock::manual`.
  `midi_in.rs`, `midi_record.rs`, `midi_out.rs` and `follow.rs` use it, on
  every platform. The computer's own driver is tested on virtual ports in
  `midi-ports/src/tests/system.rs`, skipped where there's no sequencer.
- **The journey:** `deterministic::Journey` is proposed in #1376
  (`test(onboarding)`, open), with first-run skeletons; the recording
  journey belongs beside them, one `#[ignore]` test through the five steps,
  and a page in `docs/onboarding/` (none covers recording yet).
- **Seeing the app:** `studio look` (`apps/studio/src/agent.rs`,
  `control.rs`) prints a window as JSON (`--elements` for its elements),
  draws its picture with `--out`, and presses with `--press <selector>`;
  `<app> mcp` serves `studio.windows`, `studio.use_window`, `studio.look`.
  For Session it should be `session look` (not yet tried).

## Already there

Recording tests: the recorder's own (`recorder/tests/recorder.rs`), the
engine's `recording.rs` (stereo, an input-less armed track),
`recording_latency.rs`, `input_monitoring.rs`, `midi_record.rs`,
`midi_in.rs`, `instruments.rs`, `device.rs`, and two studios recording
together (`apps/studio/tests/recording_together.rs`). The input picker,
monitoring and 64 inputs came in #1286; stereo takes in #1287.
