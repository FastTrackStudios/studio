# Screen surfaces (AbleSet's Canvas, Studio's way)

A **screen surface** is a control surface drawn on a screen: elements placed
on a grid, each one showing part of Studio's state and running Studio's actions
when pressed. It sits beside the hardware surfaces in this folder and shares
their idea (`control-surface`: a control mapped to an action by name, or to a
value it shows). The difference is that a screen surface can look like
anything, so its elements are data.

| Crate | Kind | What it is |
|---|---|---|
| `screen-surface` | library | the document, the `${…}` language, presses, edits, the built-in surfaces (`surfaces/*.styx`) |
| `screen-surface-view` | ui | the surface drawn in a pane; gestures are pure functions in `model` |
| `apps/studio/src/surface_pane.rs` | app | the `surface` dock panel: builds the readings from the window, runs presses |

**The document** is one styx file per surface (styx is Studio's data
language: key profiles, Mackie zones). It holds a `name`, a `grid {columns,
rows}`, a `ground`, `variables`, and `elements`. Each element has an `id`, a
place `at {x y w h}` in cells, a `kind` (`@button{label press release lit}`,
`@label{text}`, `@fader{label value min max moves each}`, `@meter`, `@panel`,
`@song_progress`, `@section_progress`, `@current_measure`, `@metronome`,
`@clock`, `@setlist`, `@looks{families}`, `@groups`), an optional `visible`
condition, and a `style {background ink accent size}`. The pane stretches
the grid to fit, so the same file works on a 4K desk and on a phone.
`Surface::parse` checks it: there is a grid, every id is unique, and every
element is on the grid.

**Bindings to state.** The host fills a `Readings` each frame: typed values by
path. `readings::PATHS` lists every path with its type, and
`unknown_paths(surface)` names any path a surface reads that isn't listed, so
a typo is reported, not drawn blank. The paths cover transport, `song.*`,
`section.*`, `setlist.*`, `level.master`, `clock.time`, and `lighting.*` (cue,
colour, level, groups, desk columns and entries). Lists (the set, groups,
the desk) are records the list elements iterate over.

**Bindings to actions.** A press is a line written the way `studio do` takes
it, `playback.set_column_param column=${each.column} param=level
value=${value}`. It becomes the same `action_call::Call` that MCP and the CLI
make, is checked by `actions::Action::from_call`, and is run through
`Screen::run_request`. So a surface can do exactly what an agent can do
(transport, perform, mixer, lighting), no more, and a refusal is shown on the
surface. `var.set name value` and `var.toggle name` set the surface's own
variables.

**The expression language** is kept small on purpose. It has templates
(`${path}` or `${path | time|percent|whole|places n|db|upper}`), conditions
(`path`, `!path`, `path == v`, `!=`, `>`, `<`) and colours (a theme token,
`#rrggbb`, or `${path}`). Nothing runs except lookups, so there is no script
to sandbox.

**Variables** are local by default (per pane, per device). A fader whose
`value` is `var.x` is linked: moving it sets `x`. Shared variables
(`scope shared`) are parsed now but still behave as local. The plan is for
them to become one session-document record per surface variable, set by a
`surface.set_variable` action, so they travel through the session's sync like
every other edit. That needs a contract and a row in the actions table, which
is the integrator's.

**Where surfaces live.** Built-ins are in the binary (`builtin::ALL`: Lighting,
Transport). For now the panel shows Lighting, or the file named by
`STUDIO_SURFACE`. Next, a project's surfaces go in `<session>/surfaces/*.styx`
and global ones in Studio's config folder, picked per pane (the pane instance
remembers which one).

**How a surface is shown.** It is a dock panel kind, `surface`, so it can go
in any window and any screenset. Theming comes from frame: the pane is handed
the current frame theme's colours by token (`Look::colors`), so swapping the
theme recolours every surface and a surface's look is only data. Later, a
phone or tablet over the LAN will be the same view fed the same readings, as
JSON from the session host, sending presses back as calls.

**Editor (next).** `Surface::edit(Edit::{Place, Add, Remove, Kind, Style,
Visible})` is the checked rule. The editor UI will be: drag to move and resize
on the grid (`Cells::cell_at`), a palette of kinds (`Surface::free_id`), and a
sidebar for each element's bindings. Saving writes `Surface::to_styx`.
