# signal-view

The chain editor: one owner's signal chain (a track's effects, a rig, an
instrument) drawn as lanes of faces, each lane in its form factor, every
gesture an `effects.*` or `presets.*` action. Built on `signal-view-model`
(pure: what is drawn, what each gesture sends) and the `face` kit (form
factors, the registry, the generic face).

## Faces by processor and form factor

`own`: the processor's own face in that form (the reverb's drawn space; the
others are `plugin-faces`' Frame faces, painted by its adapter). `by name`:
an amp's or a pedal's face, chosen by a word of the block's name (its
capture's or preset's). `·`: the generic face, from the processor's
parameters. Every processor has a face in every form; a hosted plug-in has
the generic one.


<!-- faces table: made by tests/readme.rs -->
| processor | block | mini | lane | lane_tall | pedal | amp_head | rack_1u | rack_2u | rack_3u | series_500 | series_500_x2 | panel |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `fts:eq` | · | · | · | · | · | · | · | own | · | · | · | · |
| `fts:comp` | · | · | own | own | · | · | · | own | · | · | · | · |
| `fts:gate` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:limiter` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:transient` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:saturation` | · | · | · | own | by name: mild drive, teal drive, boost | · | · | own | · | · | · | · |
| `fts:modulation` | · | · | · | · | · | · | · | own | · | · | · | · |
| `fts:delay` | · | · | · | · | by name: short delay, haze delay | · | · | own | · | · | · | · |
| `fts:reverb` | · | · | · | · | · | · | · | own | · | · | · | own |
| `fts:pitch` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:unison` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:mic-modeling` | own | · | · | · | · | · | · | · | · | · | · | · |
| `fts:drum-trigger` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:amp-sim` | · | · | · | · | · | by name: clean head, lead head | · | · | · | · | · | · |
| `fts:nam` | · | · | · | · | · | by name: clean head, lead head | · | · | · | · | · | · |
| `fts:synth` | · | · | · | · | · | · | · | · | · | · | · | · |
| `fts:sampler` | · | · | · | · | · | · | · | · | · | · | · | · |
| `clap:com.example.room` | · | · | · | · | · | · | · | · | · | · | · | · |
<!-- end of faces table -->
