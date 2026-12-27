# Recording in Session: the basic workflow, and what's missing

The journey a newcomer takes, in the Session app's own UI (not only the
engine command line or MCP):

1. open Session;
2. make a new session;
3. add an audio track, arm it, pick its input, monitor it, record a guitar
   from the audio interface;
4. add a MIDI track with an instrument, record from a keyboard;
5. play it back, undo and redo, save and reopen.

Walked again on 2026-12-23, on `main` at `0aa74505a`: a debug build on a Mac,
headless (`session --headless --keep`, then `session look` and `session do`),
in an empty home folder. "Seen" below is what that window drew or did. What
a headless window can't be made to do (press inside a track's row, open its
input menu, hear a sound card) is read from the code and its tests, and says
"by the code". Nothing here was recorded from a real interface or keyboard.

The first version of this page (2026-12-15, #1387) listed seven gaps. Four
are closed: choosing a MIDI input, a screen to turn a MIDI port on, Save, and
arm, input and monitor on the mixer's strips.

## The walk

| # | Step | Today | Where |
|---|---|---|---|
| 1 | Open Session | works | Started plainly, the window reopens the latest session, or a new one when there's none (`apps/studio/src/launch/mod.rs`, by the code). Started with options, it opens on Home, with **New project** and the recent sessions (seen). |
| 2 | New session | works, seen | **New project** on Home, Ctrl/Cmd+N, the title bar's New icon, or File ▸ New Session… on a Mac → `command.new_project`. It's `Songs/Untitled` in the library. |
| 3a | Add a track | works, seen | The **+** over the track panel, or the large **+** under the last track. Both make the same plain track. In the Record and Organize modes a rail of track kinds (Keys, Synth, Lead Vocals…) adds that kind's tracks (`toolbars.rs`, by the code). |
| 3b | Arm | works, seen | The round button on the track's row, and on its mixer strip → `mixer.set_record_arm`. |
| 3c | Pick its input | works; menu by the code | An armed row shows its input field (**No input ▾**), as does the mixer strip: No input, Mono, Stereo, MIDI, monitoring, the audio device (`features/ui/kit/input-select`). |
| 3d | Monitor | works, seen | **Mon** beside the input field, the strip's monitor button, or the input menu: on, off, auto. |
| 3e | Record audio | works; not tried here | **Record** in the title bar, or `R`. The recorder writes WAV takes (`features/project/recording/recorder/src/writer.rs`) and each lands as an item. |
| 4a | A track with an instrument | partial | Add a track, then its instrument: **synth** or **sampler** from the **Signal** screenset's Built in list (seen), or an installed plug-in from the browser's Plug-ins, whose **+** puts it on the selected track (by the code). The Signal screenset's own **Hosted** list is always empty (seen; `screen.rs`, `catalog(Vec::new())`). |
| 4b | Pick the keyboard | works in two places | The input menu's **MIDI ▸** lists every input the computer has, each with its channels, and the virtual keyboard. A hardware port is still off until it's turned on in Settings ▸ MIDI (`apps/studio/src/settings.rs`, `MidiPage`), and the menu doesn't say so (below). |
| 4c | Record MIDI | works, seen | With the track armed on the virtual keyboard, three seconds of recording left a MIDI item on it. Notes from a port are the engine's tests (`midi_in.rs`, `midi_record.rs`). |
| 5a | Play back | works | **Play** and **Stop** in the title bar, or Space. |
| 5b | Undo, redo | keys; on a Mac, the Edit menu too | `u` or Ctrl/Cmd+Z, and Ctrl+R or Ctrl+Shift+Z (`factory-settings/keymaps/studio/editing.styx`). No button in the window. |
| 5c | Save | works, seen | Ctrl/Cmd+S; on a Mac, File ▸ Save → `project_file.save_session`, which writes `Untitled.session`. The menu bar is the Mac's only: on Linux the key is the one way, and nothing on screen names it. |
| 5d | Reopen | works, seen | The session was in Home's recent list after a restart, and opened from there as it was left. |

## Long recordings and free space

An armed mono input uses four bytes per sample. A stereo input uses eight. Monitor-only and MIDI tracks do not count toward the audio estimate. The remaining time is an estimate for the recording volume at the current sample rate. Other writes and quotas can change it.

The bottom bar shows the estimate while audio tracks are armed. It changes colour below 30 minutes and opens an urgent warning below five.

With less than one minute available, starting asks for confirmation. Cancel leaves the recorder idle. Record anyway starts the same take. The estimate never stops an active take. An agent gets a low-space refusal from `recorder.start_recording` or `recorder.toggle_recording` and can explicitly confirm with `recorder.record_anyway`.

Session records float WAV. It reserves a chunk near the start of each file for 64-bit sizes. If the RIFF size overflows, that file becomes RF64 at the next checkpoint without moving the samples or changing the file name. Reopen the song after a crash to recover the last complete checkpoint. Keep the hidden recording log beside the song and the WAV files in their original recording folder until recovery finishes.

## MIDI inputs: off until Settings, and kept by their port

- **A new hardware port starts off**, as REAPER has them
  (`midi-device/src/lib.rs`, `InputSettings`), and only an enabled input gets
  a slot on the audio thread. Seen: with an Axe-Fx III plugged in, only the
  virtual keyboard was on. Choosing a port in a track's input menu sends
  `mixer.set_input` alone, so the track shows the keyboard's name and hears
  nothing until it's turned on in Settings ▸ MIDI.
- **A track keeps its device, not a place in the list** (#1633). The number
  in `Input::Midi { device: Some(n) }` and `MidiOutput` is REAPER's, the n-th
  the computer lists. The mixer keeps the port itself beside it
  (`mixer::MidiPort`: its id and name), in the document and in the session's
  text. The engine finds it by id, then by name, wherever it's listed now
  (`mixer::ListedPorts`), and routes the tracks again when a port comes or
  goes. One that isn't there is never another device: the track hears nothing
  and says `Missing: Keystation 61`. A session from before, or a REAPER
  project, has the number alone and takes the device at that number.

What to do: choosing a keyboard in a track's input menu turns that port on
(the engine enabling any input a track names is the robust place: it holds
for a session reopened, too).

## The gaps, in the order the journey meets them

1. **No instrument track to add.** Both **+** make a plain track; one that
   plays from a keyboard takes an instrument, a MIDI input and a port turned
   on, in three places. Wanted: **+** offers Audio and Instrument.
2. **The Signal screenset's Hosted list is empty**, while the browser has the
   installed plug-ins.
3. **A keyboard chosen on a track stays silent until Settings ▸ MIDI turns its
   port on**, and the track doesn't say so.
4. **Off a Mac there is no menu bar**, so Save, Undo and Redo are keys that
   nothing on screen names.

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
- **The journey:** `deterministic::Journey` (#1376) and the first-run
  skeletons in each app's `tests/integration/onboarding.rs`. The recording
  journey belongs beside them, one `#[ignore]` test through the five steps,
  and a page in `docs/onboarding/` (none covers recording yet).
- **Seeing the app:** `session look` prints a window as JSON (`--elements`
  for its elements), draws its picture with `--out`, and presses with
  `--press <selector>`; `session do <action>` runs an action. Give the
  headless app and these commands the same `HOME` and `XDG_RUNTIME_DIR` to
  keep them off your own library. `--press` finds elements of the page, not
  the areas painted inside a track's row or a mixer strip; `session point`
  does, but only in a window on screen.

## Already there

Recording tests: the recorder's own (`recorder/src/tests/recorder.rs`), the
engine's `recording.rs` (stereo, an input-less armed track),
`recording_latency.rs`, `input_monitoring.rs`, `midi_record.rs`,
`midi_in.rs`, `instruments.rs`, `device.rs` (all in
`engine-assembly/src/tests/`), the input menu's
(`input-select/src/tests.rs`), and two studios recording together
(`apps/studio/src/tests/recording_together.rs`).
