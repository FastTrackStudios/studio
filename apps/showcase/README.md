# Showcase

**Dev tool (gallery shots and interaction clips).** Current. `just showcase-publish` makes everything the repo's `README.md` shows.

Scripted people using Studio's windows, filmed. A script is data; every step is something a
person does (a pointer gesture on something named, a key, a screenset), sent through the same
views, handlers and `execute` the app uses. A step the UI can't do fails loudly with what it
looked for, and the run's table says so.

Three pieces:

| What | Where | Builds |
|---|---|---|
| The kit: scripts, what can be pointed at by name, headless windows, the runner, GIF/APNG/PNG | `features/ui/bench/showcase-kit` (ui) | nothing of the app |
| The fast path: one view on a fixture, no engine: gallery shots, stills, interaction clips | `apps/showcase` (this folder; app) | the views and the view kit, like the view bench |
| Real windows in a session: the clips with several people | `apps/studio`, binary `studio-showcase`, feature `showcase` | the app |

The real windows live in `apps/studio` because an app may not depend on another app
(`cargo xtask layout`), and only the studio crate has the window.

## Commands

```sh
just showcase three-clients                 # target/showcase/three-clients.gif and .md (the step table)
just showcase everything --steps            # and one small clip per step group
just showcase everything --png-at 3.5,7     # frames at those seconds, to look at
just showcase everything --apng --above     # an APNG too; the first window above the others
just shot Arrangement --theme ableton       # one view, one shot, fast (about 5 s after an edit)
just showcase-shot "Three people on one project" --theme studio   # a shot taken from a script's moment
just gallery                                # every fast shot in every theme, and docs/showcase/gallery/README.md
just gallery --check                        # which shots look different from the committed ones
just interactions                           # one clip per gesture, a page per view (the arrangement's, the chart's)
just showcase-test                          # the tests
just showcase-publish                       # what the root README shows, into docs/showcase/
```

**For the themes worker**, the stable command line for a theme's gallery:

```sh
cargo run -p showcase -- stills --theme <name> --out <dir>
```

It writes `<dir>/<name>/<shot>.png` for every fast shot in `gallery.styx`. A theme is a value
by name (`showcase_kit::chrome::LOOKS`); the real packs replace that table's rows.

## Scripts (`scripts/*.styx`)

```styx
name everything
seconds 15
opens empty                       // a fixture by name (view-fixtures)
clients ({name Cody, theme studio, screenset Edit})
steps (
    {at 2.1, group mute-solo, does click, on "the mute button of track Drums"}
    {at 3.3, does drag, on "the volume knob of track Drums", by "0 -30", lasts 0.4}
    {at 4.3, does double_click, on "the tempo lane at bar 3", or_action tempo.add_tempo_point, or_args "{\"point\": {\"at\": 4.0, \"bpm\": 132}}"}
    {at 5.0, does drag, on "the lane of track Bass at bar 1", to "the lane of track Bass at bar 3", hold ctrl, then_hold "ctrl+alt"}
)
```

`does`: `click`, `double_click`, `drag` (`to` a name, or `by` "dx dy"), `wheel` (`by` lines),
`key` ("ctrl+shift+z"), `type`, `screenset` (through its number key), `open`/`close` (a panel:
no window has a control for it yet), `action` (behind the UI's back: badged and counted), `wait`.
`hold` holds modifiers through a gesture, `then_hold` switches them halfway through a drag,
`quiet true` lets a step change nothing. `or_action`/`or_args`: when the UI can't do it yet, this
named action runs instead, shown with the "via action" badge and counted; the table says
"not yet through the UI".

A step is **done** only if it changed the document, the person's presence or the window's view
(the table says which) and nothing refused it. Time is the runner's: frame k is at k/fps
seconds; the engine renders offline on that clock; nothing reads the wall.

What a step points at must be in sight. One that's in the window but cut off (scrolled out of its
panel, a sliver at the edge, or under a header stuck to the top, like the ruler and the song's
bands) is scrolled to first, as a person would: the wheel over what it's in, one notch, and on the
next frame the notches still needed, measured from how far that one moved it (a view scrolls on the
frame after the wheel: its scroll is its state). The step starts when it's in sight, a frame or two
late. A double click is one step (`double_click`, two presses at one moment); two click steps on one
spot never make one, however long the frames between them took to draw (Blitz counts double clicks
by the wall clock, so the headless screen moves a press on the spot of an earlier one by 3 pixels).

## Names (`point`)

A view says what its names mean beside its markup: `timeline_view::POINTING`,
`mixer_view::POINTING`, a list of `(phrase, selector)`, the selector over the `data-` attributes
the view draws (`[data-strip][data-track-name={track}] [data-control=fader]`). A phrase starting
`… ` is a place along that ends another ("… at bar {bar}"). A window gathers its views' lists in a
`Vocabulary` (`studio::showcase::vocabulary`, `showcase::vocabulary`); the runner knows no view.
A view added later (the chart, the lighting views, the signal chain) adds its own list and is
scriptable, with no change to the runner.

## The gallery (`gallery.styx`) and the interactions (`interactions.styx`)

A shot is a view (or the whole window), a state (a fixture, or a script at a moment), an element
to crop to, and a size; it is taken in every theme. Each fast shot's structure (elements, boxes,
texts; no colours) is a committed snapshot (`tests/snapshots/`), the same in every theme; the
PNGs aren't snapshots: `just gallery --check` compares them with the committed gallery (a shot
counts as changed when more than 0.5% of its pixels moved by more than 24 of 255 levels of
lightness) and names those to look at.

An interaction is a 2 to 4 s clip of one gesture on the `song` fixture, with `expect`: names
that must be on screen after ("the time selection", "2 of the item Bass Intro"). What it left
(selection, time selection, every item's place) is a committed snapshot
(`tests/snapshots/interactions/`). The page lists these clips, the view's own gesture table
(`timeline_view_model::GESTURES`) and the mouse map's arrangement contexts, so a gesture with no
clip is a visible gap.

The chart's clips are their own set (`chart-interactions.styx`, on the `lantern` fixture, the page
in `docs/showcase/interactions/chart/`); a clip's snapshot there is the chart's bars after it (each
bar's chord line, key and words). A view added later adds its own set the same way
(`showcase::interactions::SETS`), with its own list of gestures.

## Encoding

- **GIF**: `gif` (MIT or Apache-2.0), palette by `color_quant`'s NeuQuant (MIT). One palette
  for the whole clip learnt from every 8th frame; **no dithering** (a window is flat fills, lines
  and text: dithering scatters noise over every fill, costs bytes on every frame and looks worse);
  each frame stores only the box that changed, unchanged pixels inside it transparent; a frame
  equal to the one before lengthens it. Windows are drawn at 1280x800 and shrunk by 2 (box
  filter) by default.
- **APNG** (`--apng`): `png` (MIT or Apache-2.0), exact colours, changed boxes only. Larger.
- **WebP** isn't written: `image-webp` (MIT or Apache-2.0) encodes stills only, not animation.

Sizes (round 1): the 15 s three-client clip at 10 fps, three windows side by side (1932x400),
is 284 KB; the 15 s one-person clip 79 KB; a step clip 22 to 32 KB; an interaction clip 3 to 7 KB.

Sizes (round 3, the golden multitrack's waveforms in every frame): the 15 s three-client clip 380 KB;
the 15 s one-person clip 212 KB; a step clip 24 to 126 KB (ten, 448 KB); an arrangement interaction clip
31 to 58 KB, in the Studio look only (27, 1 MB); `docs/showcase` 7.9 MB in all, 3 MB of it the MIDI
editor's clips in three looks.

Round 5: stills are written as RGB (a window is opaque) with adaptive row filters, a fifth smaller
than RGBA; `docs/showcase` holds four scripts' clips, their steps, the gallery in five looks and
three views' interaction clips in 8.0 MB.
