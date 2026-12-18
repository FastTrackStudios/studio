# The accessibility tree: reading and driving a window from outside

Every desktop window (Session, Signal, Ignition, Studio) publishes an
accessibility tree, built by Blitz from the document and from what each
canvas says it draws. A screen reader reads it; so does an automation tool
like cua, which can find an element by name and click it without knowing
where it is.

Three ways in, for three kinds of work:

| Way | For | Reaches |
|---|---|---|
| The accessibility tree (AT-SPI on Linux) | troubleshooting what is on screen, any outside tool, screen readers | what is drawn: every control, and each track row, item and note a canvas shows |
| `session point` | agents driving gestures in the app's own coordinates | the arrangement, the mixer, the MIDI editor, any element by attributes |
| `session do` / MCP | scripting and agents | every action, whether or not it is on screen |

## What is in the tree

- Every element with its box, its role, and a name: its `aria-label`, else
  (for a control) its text, else its `title`. An element something listens
  on for a press is a button and can be clicked.
- `aria-valuenow`/`-valuemin`/`-valuemax`/`-valuetext` as a value,
  `aria-checked`/`aria-pressed` as toggled, `id` as the author id.
- What a canvas draws, through `Widget::accessible_children` (Blitz fork,
  `blitz-dom`):
  - the arrangement: each track on screen as a row, each item on it as a
    cell named `"Keys 2, Keys, 2:43.500 to 3:13.500"`, selected or not
    (`arrangement-canvas/src/accessible.rs`; the selection reaches it
    through `arrangement_canvas::Selected`, set by presence, since it is
    drawn over the items rather than in them);
  - the MIDI editor: the tool bar's buttons, each note on screen as a cell
    named `"C4, bar 3 beat 2"` with its velocity as its value
    (`midi-editor-canvas/src/accessible.rs`);
  - the mixer: each strip on screen as a group (`"Bass strip"`), and each
    control its page places on it: the fader, pan, width and trim as
    sliders with their reading (`"-3.0 dB"`, `"L 50"`), mute, solo, arm,
    phase and solo safe as switches that are on or off, the rest as
    buttons, each labelled `"Bass mute"` with the author id
    `strip:<guid>@mute`, the id `session point` uses
    (`mixer-canvas/src/accessible.rs`);
  - the plug-in graphs (Signal's chain, the plug-in editors): the EQ's
    bands as sliders on their nodes (`"Band 3 Honk, bell, 1.2 kHz,
    +3.0 dB, Q 0.71"`, the author id `band:3`), the compressor's
    threshold line as a slider and a summary of what it is doing, each
    delay tap where it lands (`"Tap 1, 375 ms, -6.0 dB, L 30"`), and a
    summary of what the reverb and modulation pictures show (each crate's
    `accessible`, beside its painter).

  A wrapper widget (`fts_audio_ui::widget::Rasterized`, `Freshened`)
  forwards it; a new wrapper must too.
- The chart (notation): each mark a press lands on (bars, beats, chords,
  sections, cues, text…) is a button named for a person, `"Bar 5"`,
  `"Bar 5 beat 2"`, `"Chord Em7, bar 5 beat 2"`, `"Section Verse"`. They
  are the page's own anchor elements (`notation-view`'s `Anchors`, named
  by `spoken`), not a canvas's list. A mark scrolled out of the chart's
  box keeps its place outside it: check it's on screen before clicking.

A click on any of them (AT-SPI `DoAction`) is a real press and release at
its middle, through the same path as the mouse, so it is traced and reaches
whatever a person's click would.

## Reading it with cua on Linux

Session is a native Wayland window: cua needs its Wayland backend, and its
MCP server may run without it. From a shell:

```sh
export CUA_DRIVER_RS_ENABLE_WAYLAND=1
cua-driver call list_windows '{"app":"session"}'      # gives PID and WINDOW
cua-driver call get_window_state '{"pid":PID,"window_id":WINDOW,"tree_format":"elements","include_screenshot":false}'
# find an element by name and click it, in one call:
cua-driver call run_steps '{"pid":PID,"steps":[{"click":{"pid":PID,"window_id":WINDOW,"name":"Bass mute"}}]}'
```

A shut folder's lane shows its children's items merged into spans
(`"Keys 2"`): a click on one selects the items it was made from.

The splash screen is its own process: wait for the main window's pid. A
second Session on the same machine needs its own show port
(`STUDIO_SHOW_PORT=47799`).

## Not yet

- The web build has no AT-SPI; it would need a hidden DOM copy of the tree.
