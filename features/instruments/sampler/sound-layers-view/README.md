# sound-layers-view

The face of a kit of layered sounds (`fts:layers`): the kit as it stands on
stage, or as pads; the drum that is chosen with its layers; and the sounds on
this computer. It reads and writes one thing, the block's saved
`sound_layers::Instrument`, and every edit is a `sound_layers::Action`.

What only the app can do (find the sounds, strike a key, let a setting be heard
while it is turned) it asks of a `Host` the app provides. Without one the kit is
still shown and edited.

| File | What |
|---|---|
| `drums.rs` | the drums people know: name, note, colour, place on stage |
| `edit.rs` | what a gesture does to the instrument, as plain functions |
| `colour.rs` | a drum's colour and its layers' shades |
| `kit.rs` | the whole screen: what is chosen, what is being turned, where every edit goes |
| `stage.rs`, `panel.rs`, `sounds.rs`, `controls.rs` | what is drawn |

To look at it without a window: `KIT_PICTURES=<folder> cargo test -p sound-layers-view --lib window`.
