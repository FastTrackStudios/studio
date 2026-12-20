# Mixing with multiband saturation

Open a Saturation insert in **Panel** view and turn on **Multiband**.
Existing hardware settings stay in the slot when you switch modes.

## Start with a sound

Choose a factory preset from **Load preset**. Try **Lead vocal · velvet**
to keep the low end separate from the vocal body and air. **Bass · small
speakers** adds harmonics in the middle band. **Parallel crunch** blends
a driven signal under the original. The other starting points cover backing
vocals, drums, keys, the mix bus and lo-fi effects.

Use **Copy A to B** to keep a reference. Change A, then click **A → B** to
hear the copy. Switching back restores the edited A. Name a setting and
click **Save** to add it to the slot's preset list. Saving again under the
same name replaces it. Both comparisons and named settings travel with
that project slot. Deleting a preset leaves the current sound alone.

## Set the bands

- Drag the colored handles over the output spectrum to move splits.
  Each trace shows one band's stereo output. Use the split controls below
  the curves for precise values and individual slopes.
- Click a curve to edit that band. Shift-click more curves to group them,
  or use **Link all**. Continuous controls move by the same fraction of
  their range until they reach a limit. Switches and styles take the same
  value. Click one curve to work on it alone.
- Double-click a parameter to reset it. Alt-double-click to type a value,
  then press Enter to apply or Escape to cancel.
- Use solo to hear a band in isolation. Bypass keeps its dry signal aligned.
  Compare with auto gain enabled and check the result at matched volume.

## Add movement

Drag a numbered modulation source onto a highlighted control. The editor
selects the new route with 25% depth, or selects the existing connection.
Adjust depth and polarity in the route row. For a pad, open **X/Y pads**
and drag **Route X** or **Route Y**. The destination menu also works
without dragging.

To map a controller, route MIDI to the track, select a source, click
**MIDI learn** and move a CC knob. Route that source to one or more
controls. Click the learn button again to cancel. The spectrum and learn
button need a local desktop insert. Browser playback uses saved settings
for supported plain insert chains.

## Budget playback

Start with one to three bands at 4×. At 48 kHz with 256-frame stereo
blocks, three bands used 7.63% of one block and six used 16.40% on the
test machine. Leave 32× HQ for offline export. See the
[measurements](../../../PERF.md#multiband-saturation-2026-12-19) for
the test signal, aliasing results and timings at other quality settings.
