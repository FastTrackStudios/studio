# Plug-in UI: Pro and faces

Every built-in effect has one engine state: its contract's parameters, a
block's `params`. Every view of it is a **package** drawn by Frame:

- the effect's **Pro**: every parameter, the complete interface;
- an algorithm's **face**: an LA-2A that looks like an LA-2A, some of the
  parameters through value laws, with the algorithm it selects.

Faces and the Pro are two views of the same state, never two plug-ins.
Switching to a face selects its algorithm and changes nothing else.
Switching to the Pro shows the full engine, starting from what was dialled.
Pro settings a face can't show (the lookahead, the side-chain EQ…) are kept
and still heard; the face marks them ("Pro settings active") and its Clear
puts them back to their defaults. The view is the block's (`face`, saved
with the project, undoable): `effects.set_block_face {"owner", "layer",
"block", "face": "fts.comp.la2a-gray"}`, or `"face": null` for the
effect's own Pro.

The panel's picker lists the effect's own Pro ("Pro": the factory's, or a
person's package with its id), every other Pro by name, then the faces, the
ones for the running algorithm first. Switching keeps every value. A block
whose view isn't installed here is shown with the effect's own Pro, says so,
and keeps its choice until another view is picked.

| Crate | What it is |
|---|---|
| `effect-face` | the package format: the manifest, its checks against an effect's schema, the value laws, the face ⇄ engine translation |
| `effect-schemas` | each built-in effect's schema: its contract's parameters, the parameter that picks its algorithm, its analysis feeds, its schema version |
| `face-library` | the packages in the factory folder (`factory/`, carried in the app) and the person's own, checked, reloaded when a file is saved |
| `effect-panel` | a package drawn and played (frame's `Embed`), the view switch, and (feature `window`) the panel in a Blitz window |
| `pro-faces` | generates each effect's Pro package from its contract: `cargo run -p pro-faces` |

## A package

A folder with a manifest, `face.styx`, and a Frame document:

```text
la2a-gray/
  face.styx            the manifest and the mapping
  face.frame           the Frame document (markup, or a bundle)
  face.frame.assets/   its pictures, fonts and shaders, if it has any
```

```styx
format 1                      // the package format (refused if newer than Studio's)
id fts.comp.la2a-gray         // unique: <author>.<effect>.<name>; what a block saves
name "LA-2A"
version 1.0.0
author FastTrackStudios
license CC-BY-4.0
kind face                     // or `pro`
effect comp                   // the effect's schema name
algorithm la2a                // the algorithm a face shows and selects (a Pro names none)
schema 1                      // the effect's parameter schema version it maps
document face.frame
size (906 258)                // the document's designed size

controls {
    "opto/peak_reduction" {   // the Frame address a control in the document binds
        label "Peak Reduction"
        range (0 100)         // its own units
        default 23.2          // where a double-click puts it
        writes ({param la2a_peak_reduction, law @linear{slope 0.01, at 0}})
    }
    "opto/power" { label Power, range (0 1), default 1, bypass true }
    "opto/meter" { label Meter, range (0 2), default 1, labels ("Output +10" "Gain Reduction" "Output +4"), local true }
    "opto/limit" { label "Compress / Limit", range (0 1), default 0, labels (Compress Limit),
                   unbound "the measured model has no Limit mode yet" }
}
meters { "opto/gr" gain_reduction }   // a Frame stream id → one of the effect's feeds
ignores (macro1 macro2)               // parameters a face never counts as set in Pro
```

**Also.** One drawing for several effects: a package lists the other
effects it serves, each with the id a block of that effect saves and the
schema its mapping was written against. Its controls must map onto each
(they're checked against every one), and the library offers it to each
effect as a package of its own. The amp faces are the amp simulator's and
the capture player's alike, carried once.

```styx
effect amp-sim
also ({effect nam, id fts.nam.ac30, schema 1})
```

**Views.** What a face shows but nobody turns, in its own units: a
picture's input (an echo picture's feedback in 0…1 while the knob shows %,
the machine's family). The panel fills each from its parameter through its
law; nothing writes back, so a view never clashes with the knob that writes
the same parameter.

```styx
views {
    "delay/feedback_picture" { param feedback, range (0 1.1) }
    "delay/family_picture" { param profile, law @lookup{values (0 0 1 1 2 2 3 3 4 4 4 5 5 5)}, range (0 5) }
}
```

`@lookup{values (…)}` maps an index (an algorithm) to a value (its family):
many to one, for a view.

**Tempo.** A view of `"@bpm"` shows the host's tempo (Session's song, Signal's
song or tapped tempo; 120 when the host gives none), and a view of a time can
follow a note value when the effect is synced:

```styx
views {
    "delay/bpm_picture" { param "@bpm", range (20 400) }
    "delay/time_picture" { param time_l, range (0 10000), synced {when time_sync, note div_l} }
    "reverb/decay_picture" { param decay_time, range (0 120), synced {when decay_mode, is 2, note decay_div} }
}
```

While `when` is at `is` (1 unless said), the view shows the note's length at
the tempo, in the parameter's units. A note value typed on a time (`1/8.`,
`1/8d`, `1/4t`) reads as its length at the tempo. A host gives its panels the
tempo with `effect_panel::window::use_tempo(|| …)`, or puts it in the values
it passes under `effect_face::TEMPO`.

**Pictures without a GPU.** Frame's echo and space pictures mark the
machine's family (tape's wow, a plate's ringing) in their GPU shaders. The Pros
also draw each family's tag and mark in plain vectors inside the picture's
fallback (`pro-faces`' `marks`), so a window drawn on the CPU (Blitz, a
screenshot) shows which machine it is.

**Files.** A package can pick a file the block holds (an amp's capture, a
cabinet's impulse response) with a `files` entry: a Frame button bound to the
action `<key>` opens the picker, and the file's name shows in the text param
`<key>/name`. The file goes into the block's asset (into its state where a
preset keeps the path there, as a capture player's), or one field of its state:

```styx
files {
    "nam/choose" { label Capture, accepts (nam), asset true }
    "amp/choose_cab" { label Cabinet, accepts (wav), state cab }
}
```

The picker offers every accepted file in the Signal home (or a host's own
`FileSources`), narrowed as you type.

A control does one thing: **writes** parameters (the first one is what it
shows), is **local** (the face's own state: a meter's source), is the
**bypass**, or is **unbound** with the reason. `log true` makes a knob's
travel even in ratio. `unit` prints its readout.

**Two sides.** A knob about a middle (a gain, a pan) draws its arc from the
middle. It is taken for one when its range is even about its default (−12 to
12 at 0) and it has no `labels` and no `log`; `bipolar true` or `false` says
it outright: an amount that starts halfway (a mix at 50 %) is
`bipolar false`.

**Feeds.** A `meters` entry shows any feed the effect's schema lists: the
panel hands each to the face by its name and knows none of them. What kind of
reading a name is (a level, a spectrum, a decay time at each frequency) is
said once, in `face_library::feed_kind`.

**Laws** (a control's value → the parameter's; every one runs both ways):

| Law | Meaning |
|---|---|
| `@same` | the same number (the default) |
| `@linear{slope s, at a}` | `engine = s × control + a` |
| `@log{face (a b), engine (lo hi)}` | the control's `a…b` over `lo…hi`, spaced as a log |
| `@curve{points ((c e) (c e) …)}` | straight lines through a printed scale's points (strictly rising or falling) |
| `@table{values (v0 v1 …)}` | a choice's position `i` is `values[i]`; a value shows as the nearest |

One control may write several parameters (a Peak Reduction that sets a
threshold and a ratio), each through its own law.

## On a phone

A Pro has a second form for a phone: a **picture** that is played with the
fingers, and under it **pages of knobs**, four across. The picture is the
package's drawing for `place phone` (402 × 240, on the page's own dark
ground, into which it fades: no header, no knobs); the pages are data in the manifest, drawn by
the phone's page itself, so every effect's look and work alike. A cell names
a control of the package: its range, its choices and what it writes are the
control's own, so a phone and a desk turn the same thing. Only the names of
its choices may be shorter here (`says`).

It is quiet: nothing has a box, the one colour is what is lit, a cap says its
number alone, and the unit is said while it is held.

```styx
sizes ({place phone, document phone.frame, size (402 240)})
phone {
    light "#ffc928"                            // the effect's one colour
    bands ({name Band, most 6, count "comp/bands", picked "comp/band", tint {…}})  // what the picture has several of
    pages (
        {name Band, of Band, cells ({at "comp/mb_threshold_{n}", name Threshold} …)}  // {n}: the picked one
        {name Main, cells ({at "comp/threshold", name Threshold} {at "comp/panmode", name "Pans are", says (Centre Sides)} …),
         when ({at "comp/bands", is (0)})}     // there while this holds
        {name "Key EQ", each ({name Point, most 6}), cells ({at "comp/scfreq_{n}", name Frequency} …)}
    )
}
```

A page of several of the same has a row of numbers over it (`each`; a second
one is `{k}`, a step of a source), and one the picture has a view of its own
for turns it there (`sets {at "reverb/page", to 1}`).

Checked when loaded, as the rest of the package: a page naming a control the
package hasn't got is refused. `pro-faces`' tests hold a face to more: every
control of the effect stands on some page, and names fit their place.

What a finger does, in every effect:

- **The picture.** A finger anywhere takes the handle nearest to it, from where it
  stands (nothing jumps), and what it holds is said at the picture's top,
  name and value. Two fingers spread the picked band. A tap on empty ground
  adds a band, where there can be one.
- **A knob.** A slide turns it, up or to the right for more; twice
  tapped it goes back to its default; held it opens for typing. A switch is
  a key; a choice opens its list from below.

In Rust (`effect_panel::phone`, feature `window`): `PhoneFace` is all of an
effect, `PhonePicture` the picture alone, for a page with other controls, and
`Knob` a knob of a thumb's size. To draw one for an effect, start at
`pro-faces/src/eclipse_phone.rs`.

## Checked when loaded

A package that can't be used is refused with every reason at once, logged
(`faces` target), and never stops the rest, never crashes: a newer format
or schema, another effect, an unknown algorithm, parameter or feed, a law
that can't run or misses its parameter's range, a parameter two controls
write, a Pro that leaves a parameter out, a document that doesn't parse, a
document control bound to an address the manifest doesn't declare, a
declared control nothing in the document shows.

## Where packages are read from

1. The factory's, `face-library/factory/` (in a development build read from
   the source tree, so saving a file redraws a running window; in a release,
   unpacked from the app into its cache folder).
2. The person's: `STUDIO_FACES`, else `<data dir>/studio/Faces`. Folders may
   nest (`<author>/<package>/face.styx`). A package with a factory
   package's id replaces it (fork one by copying its folder).

Each folder is looked at a few times a second: save a file, and every panel
showing it redraws. A mistake leaves the factory's (or nothing) in its place
until it is fixed, and says why.

## Drawn while it moves

A panel asks for frames while something in it moves (a control, a fade, a
popover's delay, a transition, the fall of a meter's peak) and for none once
the picture is still, so an open panel nobody plays costs nothing. A motion
driven by time alone keeps it drawing only while it changes the picture.

## Standard controls

On every package: double-click resets a control to its default;
Alt+double-click, a click on the header's readout, or Enter types its value
(in the control's units, or one of its labels), and Enter again sets it.

What the standard doesn't take is the face's: a double-click where no
parameter's control is, a right-click (a menu), the wheel with its modifiers,
Shift, Alt, Ctrl and Cmd each by itself (also changed during a drag), the
pointer leaving, and some of the keys the keymap below doesn't bind (after the
table).

A panel's keys are the plug-in's own keymap (`plugin-input`, the `control`
context, which a person can rebind in any host), acting on the control last
touched, or the first one if none was:

| Key (factory) | Action | Does |
|---|---|---|
| Enter | `control.type_value` | opens the value field; in the field, sets what's typed |
| ↑ → / ↓ ← | `control.step_up` / `control.step_down` | a fiftieth of the travel (Shift or Ctrl finer) |
| Page Up / Page Down | `control.page_up` / `control.page_down` | a tenth of the travel |
| Home / End | `control.to_min` / `control.to_max` | the ends |
| Backspace / Delete | `control.reset` | its default |

Of the other keys the window's own come first, so Space plays and letters are
the window's shortcuts whatever was last clicked on the face. The face has:

- every key while text on it is typed into; while a menu is open or a shape is
  being drawn, every one but plain letters;
- Space (and Enter, where no keymap has it), held on the momentary button or
  the footswitch last pressed, until it comes up. On a switch, a list or a
  trigger they are the window's;
- a letter with Alt, for what is picked (a band's placement);
- the named keys (Escape, Delete, the arrows in a mixer strip, which has no
  keymap) when they do something there.

Any other key goes on to the host's window, and so does one that repeats
without having gone down on the face. While a value is typed, the window's keys
stand aside. What is held on the face, by a key or by the pointer, is let go
when the panel shows another view, is read again or closes; what a key holds,
also when its window loses the keyboard. The page can't see that, so an app's
window says it: `effect_panel::window::use_window_focus`.

## Changing an effect's parameters

Raise the effect's version in `effect-schemas` when a parameter a package
may map is renamed, removed or changes its units, and regenerate its Pro
(`cargo run -p pro-faces`): a package written for the newer schema is then
refused by an older Studio rather than misread.
