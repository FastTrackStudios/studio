# Which way to the sound card and the MIDI ports

What Session opens on each system, why, and what each has been checked with.
The code is `features/engine/devices/sound-card` and
`features/engine/devices/midi-ports`; both are behind contracts
(`audio-device`, `midi-device`), so nothing else in Studio knows them.

## Sound: cpal, two streams, one callback

| System | What it opens |
|---|---|
| macOS, iOS | CoreAudio |
| Linux | PipeWire when it runs, else ALSA |
| Windows | WASAPI, shared |

- **Output leads.** The engine is called from the output's callback. The
  input is a stream of its own at the same rate, and hands its frames over
  through a ring that takes no lock and no memory. A frame that isn't there in
  time is played silent and counted; one that finds the ring full is dropped
  and counted.
- **Not one native duplex stream.** cpal has none, and an input and an output
  are often two devices (a microphone and headphones), which a duplex stream
  can't open without joining them in the system first. The cost is what waits
  in the ring, at most a buffer or so; it is measured from the driver's own
  timestamps and taken off what's recorded, and a player hearing themselves
  has the surplus skipped.
- **An input that can't run at the output's rate stays shut**, and the output
  plays without it. Two devices with clocks of their own drift apart: that is
  a counted drop now and then, not a slow slide.
- **No ASIO.** It would need its maker's kit to build. On Windows an
  interface plays through WASAPI.
- **Names.** A device is remembered by its name, matched in any case and with
  spaces aside. On PipeWire an output is offered as an input too (what it
  plays); that one is never taken for the interface's input.
- **Asking to listen.** macOS and iOS ask the person once whether an app may
  hear an input, and don't ask again. So the input stays shut until the person
  presses "Allow input…" under a line that says what it's for, or chooses an
  input, or arms a track. Playing never asks. Refused, Settings says where the
  system keeps the switch.

## MIDI: midir

| System | What it opens | What a port is remembered by |
|---|---|---|
| macOS, iOS | CoreMIDI | its name |
| Linux | ALSA's sequencer | its client's name and its own |
| Windows | WinMM | its name |

- **Never the system's number.** CoreMIDI's ids are new for every virtual
  port, ALSA's change when a device is plugged in again, and WinMM's paths name
  the USB socket. A name is the one thing each keeps.
- **Two alike** are told apart as `… (2)`. A port keeps its id while it's
  plugged in, and one plugged in takes the lowest number free.
- **An input is opened only while it's on**, since Windows gives one to one
  program at a time.
- **A name that changes** (a system in another language, a renamed device) is
  a new port: its settings and what listened to it have to be chosen again.

## What is checked, and where

| Checked | How |
|---|---|
| The ring, the splitting into blocks, late callbacks, a device going and coming back | `cargo test -p sound-card`, no device needed |
| The meter that Settings and Start here show | `cargo test -p device-input` |
| The test sound: left, right, and then the engine as before | `cargo test -p studio-engine` |
| Port names, two alike, unplugging, stamping to the audio clock | `cargo test -p midi-ports`, on made-up devices |
| Real ports through ALSA or CoreMIDI | `midi-ports`' `src/tests/system.rs`: virtual ports |
| A real card | `sound-card`'s conformance tests, ignored: `cargo test -p sound-card -- --ignored` opens the default device |

Not checked by a test on any system: the system's own question about the
microphone, and WASAPI and WinMM with real devices.
