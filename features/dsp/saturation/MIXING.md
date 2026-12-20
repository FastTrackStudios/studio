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

## Bring in a Saturn 2 sound

1. Copy A to B so you can compare with the original insert.
2. Click **Import .ffp**. On desktop, select an installed preset or paste
   the path to a file and click **Read file**. Studio looks in the user's
   `Documents/FabFilter/Presets/Saturn 2` and
   `Library/Audio/Presets/FabFilter/Saturn 2` folders. The web face uses
   a file picker.
3. Review the route count and any conversion warnings. **Load into
   current side** replaces the multiband settings in one edit. To keep a
   named copy as well, check the name and click **Save**. The project
   stores Studio controls, so reopening it needs neither the original
   file nor the plug-in.
4. Check level first, then compare the drive and modulation on a loop.
   A drive percentage can change substantially during conversion. Studio
   maps each of the 28 Saturn 2 styles to a distinct curve from its 38
   native profiles. It translates drive and level using measured harmonics.
   The translations are approximate, especially for amps,
   nonlinear feedback and time-varying effects. Check hot outputs before
   turning up monitors.

The importer reads Saturn 2 programs with the `FS2a` header (versions
2–4) and a subset of older `FSat` version 4 programs. It rejects unknown
layouts and presets needing more than eight independent XLFO, envelope
and MIDI sources combined. Six XY pads are separate. An unavailable
source or destination leaves its route empty and is counted in the
preview. Individual range limits are also reported. The conversion maps
Good and Superb to 4× live with 8× or 32× HQ offline. Off stays off.
Custom controller names, slider presentation, MIDI hardware bindings,
audition state and host automation are outside the import. Studio does
not write FabFilter files or read host-specific preset containers.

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

Active routes show their source, destination and signed depth. Click a
route to show the source and its destination band. Click × to clear it.
The green sliders under a destination adjust each route's depth. Click
the source label next to one to edit that connection.
Source meters follow the live insert. Choose **16-Step** and drag across
the graph to draw the XLFO. **Snap** quantizes edits to eighths of the
bipolar scale. The step controls below the graph also allow precise
entry. **Balance** changes the length of the first half of the cycle.
**Period** extends a synced duration by up to 16×. **Rate offset** spans
one octave either way. Envelope attack, decay and release slopes can be
edited separately and modulated.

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
