# face

The form factors every face is drawn in, the registry by which a processor
says which ones it has a face for, and the generic face every processor has.

## The form factors

These are taken from what the faces actually are (`plugin-faces`,
`fts-audio-ui`'s editor forms), not from a wish list:

| Form factor | Size rule | Must expose | Where the code has it |
|---|---|---|---|
| `Block` | 184 × 184, 16 bleed | name, bypass, ≤ 2 controls, a picture | `plugin-faces/rig_cells` (the routing grid's block) |
| `Lane` | 760 × 164 | name, bypass, ≤ 8 | `plugin-faces/lane::Shape::Lane` (one of two in a track's FX lane) |
| `LaneTall` | 760 × 328 | name, bypass, ≤ 16 | `lane::Shape::Tall` |
| `Pedal` | 390 × 844 | name, footswitch, ≤ 6 knobs | `rig_blues`' pedals |
| `AmpHead` | 792 × 392 | name, bypass, ≤ 12 | `rig_faces::AMP` |
| `Rack { units: 1..=3 }` | the face's width; its 2U height × units / 2 | name, bypass, ≤ 8 a unit | `EditorForm::Rack1U..3U`; faces drawn at 2U (the reverb's 960 × 300) |
| `Series500 { slots: 1..=2 }` | 281.2 × 984.2 a slot | name, bypass, ≤ 6 a slot | `EditorForm::Series500*` |
| `Panel` | responsive: what the face asks for | everything | `EditorForm::Responsive` |
| `Mini` | responsive | the controls alone, no artwork | `EditorForm::Mini` |

There's no cabinet form: no old face draws a cab on its own (a cabinet is
part of an amp's face or a block's picture).

## Declaring and drawing

A processor's `-view` crate, beside the processor, declares
`pub static FACES: face::ProcessorFaces = ProcessorFaces { processor: "fts:reverb", faces: &[(FormFactor::Rack { units: 2 }, rack), …] }`
(`reverb-view/src/ui/forms.rs`). The assembly builds one `Registry` from
every view's `FACES`. A chain view draws a block with
`ProcessorFace { registry, processor, face: FaceProps { parameters, values, form, … } }`:
the processor's own face for that form factor, or `GenericFace` built from
the parameter list alone (a list for a choice, a switch for a toggle, a
slider along the taper for the rest, each value as `Parameter::text` prints
it; as many as the form factor has room for). A hosted plug-in has only the
generic face, from what `plugin-host` describes.

## Splitting `plugin-faces` (not done here)

Checked again with the adapter in place (`plugin_faces::adapter`, which
paints a Frame face for the registry): the leaf faces themselves (`eq`,
`modulation`, `comp_fet`) are imported only by `lib.rs`, but each imports
drawing helpers that live inside another processor's module, so none can
move to its `-view` crate yet. Uses from outside the module that holds them:
`reverb::ui` 92, `reverb::jitter` 41, `delay::parts` 46, `delay::art` 6,
`reverb::spring` 4; and the shared modules `face` (152 files), `rigkit`
(19), `lane` (15). Step 1 below (a kit crate for those) comes first.

`plugin-faces` (one crate, 49 modules) draws `frame` scenes, not Dioxus
elements. Its faces become `.frame` files a host plays, so even after a split
they reach the registry through a frame player. The split would go:

1. **A shared kit first.** `face.rs` (the `Face` type, `canvas`,
   `stable_ids`), `animate`, `lane`, `rigkit`, and the drawing helpers every
   face borrows from another face's module. That means `reverb::ui` (74
   uses outside the reverb: `toggle`, `glowing`, `formatted`, `glass`,
   `display`) and `reverb::jitter` (41). These move into a
   `features/ui/kit/face-kit` (or into `frame`'s `surface::kit`, where most
   of them belong).
2. **Then one crate per processor, beside it.** `comp_*` and `comp_look`
   become `dynamics-view`'s faces, `eq` goes to `eq-view`, `delay` to
   `delay-view`, `reverb` to `reverb-view`, `saturate` to `saturation-view`,
   `modulation` to `modulation-view`. Each declares its `FormFactor`s
   (`lane` becomes `Lane`/`LaneTall`, the 2U fronts become `Rack`).
3. **The rig's units go to the instruments that are those units.** `rig_amp`,
   `rig_faces` and the `suite_*` amps go to `amp-sim` and `neural-amps`
   (`AmpHead`); `rig_blues` pedals go to their processors (`Pedal`);
   `rig_cells` and `rig_units` become each processor's `Block` face.

**What stops it today:**

- **The modules import each other.** `rig_time` (22,873 lines) uses
  `rig_cells`, `rig_faces`, `rigkit`, `suite_boutique_clean`,
  `suite_funk_rhythm` and `suite_studio_blues`. `rig_blues` uses ten of its
  siblings. `eq` uses `comp_vca`; `comp_sc` uses `delay`. `saturate`, the
  `suite_*` and the rig modules use `delay`'s and `reverb`'s parts. Every
  such edge has to become a use of the shared kit, or stay inside one crate,
  before the crates can separate. Each one is a judgement about which face
  owns a drawing.
- **The two face systems differ.** These faces are `frame` scenes bound by
  `ParamInfo` addresses (`<ns>/<name>`), and `face`'s are Dioxus elements
  over `parameters::Parameter`s. Registering a frame face needs a render
  function that plays the scene and maps its addresses to `FaceProps`'
  parameter ids. That adapter belongs in this crate, behind a `frame`
  feature, and isn't written.
- **Faces aren't matched by processor id.** `faces.json` matches a block by
  `<type>:<name>` words (a capture's file name, a pedal preset's name), not
  by a processor id. A rig's NAM amp is one processor, `fts:nam`, drawn as
  seven different amp heads depending on the capture. So the registry needs
  a second key for these (the asset or preset a block holds) before amp and
  pedal faces can be declared per processor.
