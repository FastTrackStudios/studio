# signal-view

The chain editor: one owner's signal chain (a track's effects, a rig, an
instrument) drawn as lanes of faces, each lane in its form factor, every
gesture an `effects.*` or `presets.*` action. Built on `signal-view-model`
(pure: what is drawn, what each gesture sends) and the `face` kit (form
factors, the registry, the generic face).

## Faces by processor and form factor

`own`: the processor's own face in that form. Most are its `-view` crate's
design (`face::hardware::Design`: what's printed on it, its finish, which of
its contract's parameters are knobs and switches, a picture of its own drawn
from its parameters) drawn by the kit as the form's hardware: a stomp box
with its footswitch, an amp head, a rack unit, a strip in the FX lane, a
grid block, a panel. The reverb's rack and panel are its drawn space; the
modulation's rack and the mic modeller's block are still `plugin-faces`'
Frame pictures. `by name`: an amp's or a pedal's face, chosen by a word of
the block's name. `·`: the generic face, from the processor's parameters.
Every processor has a face in every form; a hosted plug-in has the generic
one.

The same face is drawn wherever the block is: in any lane of any chain, and
in the mixer's FX slot (the strip form, `lane`).

## Live

A host with an engine provides `LiveTaps`: a meter between every two blocks
and at each end (what the engine's tap there heard, `listen.open_live_tap`
at `fx_in`/`fx_out`), the spectrum of the chain's output, and what's coming
in with its monitoring latency. A chain the engine runs as one node (more
than one layer, or modules) can't be tapped between its blocks, and the
view says so instead of drawing meters.


<!-- faces table: made by tests/readme.rs -->
| processor | block | mini | lane | lane_tall | pedal | amp_head | rack_1u | rack_2u | rack_3u | series_500 | series_500_x2 | panel |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `fts:eq` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:comp` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:de-esser` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:gate` | · | · | own | own | · | · | · | own | · | · | · | own |
| `fts:bass-channel` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:limiter` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:master-limiter` | · | · | own | own | · | · | · | own | · | · | · | own |
| `fts:transient` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:bass-enhancer` | · | · | own | own | · | · | · | own | · | · | · | own |
| `fts:saturation` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:modulation` | · | · | · | · | · | · | · | own | · | · | · | · |
| `fts:delay` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:reverb` | own | · | own | own | own | own | · | own | · | · | · | own |
| `fts:pitch` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:unison` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:pitch-correction` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:mic-modeling` | own | · | · | · | · | · | · | · | · | · | · | own |
| `fts:drum-trigger` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:amp-sim` | own | · | own | own | own | own | · | own | · | · | · | own |
| `fts:cab` | own | · | own | own | own | own | · | own | · | · | · | own |
| `fts:nam` | own | · | own | own | own | own | · | own | · | · | · | own |
| `fts:synth` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:sampler` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:layers` | own | · | own | own | own | · | · | own | · | · | · | own |
| `fts:note-transpose` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-velocity` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-scale` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-chord` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-length` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:arpeggiator` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-repeat` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-echo` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-random` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:note-filter` | · | · | · | · | · | · | · | · | · | · | · | · |
| `clap:com.example.room` | · | · | · | · | · | · | · | · | · | · | · | · |
<!-- end of faces table -->
