# The Action List: every input is a named action

Status: proposal, 2026-12-17. Scope: Session first (the arrangement, the MIDI
editor, the mixer, the window), then the other apps and plug-in UIs.

## What we want

Nothing a keyboard or a mouse can do is anything but an action in one list.
REAPER splits this into **Actions** (with their shortcuts) and **Mouse
Modifiers** (per context: what a click, a drag, a double-click does with each
modifier held). We keep that split and add two things REAPER doesn't have:

1. **One way in.** A key, a mouse gesture, a menu item, a toolbar button,
   `session do`, `session point` and an MCP tool all run the same action
   through the same dispatcher, under the same trace span. An agent can do
   exactly what a hand can, and we can see what either did.
2. **Tools as data, then as code you load.** The behaviours a mouse context
   offers (move an item, razor, trim, draw a MIDI note, paint velocity…) are
   named, and people can compose their own tools from them without a
   rebuild, and later write new ones.

## Three levels (the owner, 2026-12-18)

1. **The UI**: what's on screen, driven by the mouse map and the tools.
2. **The Action List**: what a person binds to keys. The keymap's
   commands, and actions that need nothing but their name (a binding can
   give a command its arguments: `recall_screenset slot=1`), plus anything
   already bound. Reads, and actions that need an id, a position or an
   amount, aren't listed unless "Scripting actions too" is on.
3. **`session do`, `session point` and MCP**: literally everything, for
   scripts and agents: every catalog action, reads, the pointer's moves and
   presses on any surface, selections.

All three run the same actions, through the same dispatcher and spans:
the levels only decide what a person is shown to bind.

## The rules

1. **Every input resolves to an action.** A key resolves through the Keymap,
   a pointer gesture through the Mouse Map, to an `Action` from the catalog
   (`features/control/actions/actions/src/lib.rs`), or to a named
   **behaviour** (below). No handler decides what a key or a modifier does in
   its own code.
2. **Bindings are data.** The keymap and the mouse map are `.styx` files: the
   factory's, with each person's layered on top (the `Keymaps` folder, as
   today). They're read again when they change.
3. **Bindings are edited by actions.** `bindings.bind`, `bindings.unbind`,
   `bindings.reset`, `bindings.use_profile`, and the reads `bindings.list`,
   `bindings.for_action`, `bindings.conflicts`. The Action List window is one
   client of these; the CLI and MCP are others.
4. **One dispatcher, one span.** Every action runs through one function that
   opens `action.run {name, source, binding, window, took_ms, outcome}`.
   `source` is `key | mouse | menu | button | cli | mcp | agent_pointer`.
   A gesture opens `gesture {context, trigger, held, behaviour}` around the
   actions it commits.
5. **Text fields keep their typing.** Characters, the caret, selection inside
   a field and its own Backspace stay local (they aren't actions). Enter and
   Escape in a field are the context actions `field.commit` and
   `field.cancel`, so they're bindable too.

## The parts

### Actions (exists; tighten)
The catalog already names about 980 actions (`contract.op`, effect,
schema, permission) and `session do` and MCP already reach them.

- **Add window and view actions for what's missing**: `window.open_settings`,
  `window.new_project`, `screenset.recall {slot}`, `dock.*` for layout
  (share, edge size, collapse, chrome), `midi_editor.*` view state (grid,
  snap, lane, camera), `stage.camera.*`, and the modal ones (`menu.*`,
  `list.*`, `dialog.cancel`, `field.commit`/`cancel`).
- **`command.*` stays the "relative to what's shown" layer** (step track,
  zoom to selection), resolved into catalog actions at run time, as today.
  Keep `command` callable by its full name only.

### Keymap (exists; one store, editable)
Today there are two keymaps: the window reads the factory `.styx` plus the
`Keymaps` folder once, and the `key_bindings.*` actions edit `device.styx`,
which no window reads. Make them one: the `bindings.*` actions write the
person's keymap file, and the window reloads it.

- Contexts: `Global`, `Main` (arrangement), `Midi`, `Chart`, `Mixer`,
  `Browser`, `Stage`, `Field`, `Menu`, `List`, plus `Custom`.
- Native menu accelerators are read from the keymap, not written as strings.
- Held keys that arm a mode (Z for the zoom tool, W for arranging panels)
  become **momentary bindings**: `{keys "z", hold true, action
  "tool.arm zoom"}`.

### Mouse Map (new as data; the parts exist)
A mouse binding is **context × trigger × held → behaviour**:

- **Context**: what's under the pointer, from the geometry's anchors:
  `item`, `item.edge`, `item.fade`, `lane`, `ruler`, `track_panel`,
  `envelope.point`, `envelope.segment`, `razor_area`, `marker`,
  `midi.note`, `midi.note.edge`, `midi.lane`, `midi.velocity`,
  `mixer.fader`, `control.knob`, `dock.divider`…
- **Trigger**: `click`, `double_click`, `drag`, `wheel`, each with a button.
- **Held**: any of shift, ctrl, alt, meta.
- **Behaviour**: a named thing a tool does, `<tool>.<behaviour>`:
  `drag.move_item`, `drag.copy_item`, `drag.trim`, `drag.razor`,
  `drag.marquee`, `drag.select_time`, `midi.draw_note`, `midi.paint_velocity`,
  `wheel.zoom_time`, `wheel.scroll_rows`… Behaviours are listed in the
  Action List beside actions, with what each commits.

The pieces are there: `tool::Profile`/`Pick` (serde already), the tool host
with an unused `set_profile`, `bindings.rs`'s `Place × Held → Does`, and a
REAPER-style `MouseMap` in `midi-editor-view-model` that nothing used (deleted with it, #843). The
work is to make `Bindings`/`Does` serde, give every `Does` a behaviour name,
load the profile from the `.styx` (the factory's `mouse-profile.styx`
becomes real), and take the modifier decisions out of tools' code (the
wheel, the panel's select modes, click-to-add) into picks.

### Tools (exist; make them loadable)
A **tool** (the `tool::Tool` trait) turns press, move, release, wheel and key
into a preview and, at the end, a commit of catalog actions. Three levels:

1. **Compose** (data, first): a tool is a set of picks over existing
   behaviours. "My razor": drag on a lane makes a razor area, Alt-drag moves
   it, double-click splits at its edges. A `.styx` file, no code.
2. **Describe** (data, second): a small state machine over primitives
   (anchor hit, drag delta, snapped time, the rows crossed) whose commit is
   an action template, e.g. `item.place {id: $hit.item, position:
   $snapped.start}`. Enough for most custom editing tools.
3. **Write** (code, later): a scripted tool behind the same trait, sandboxed,
   whose only output is catalog actions, so it's traced, undoable and
   reachable from the CLI like any other. Lua (REAPER users know it; `mlua`
   is already a dependency somewhere) or wasm. **Owner's call.**

Every level's output is actions, so a custom tool can't do anything a
person or an agent couldn't do by name.

### One pointer path for agents
`session point` and MCP `studio.point` drive every surface a mouse can use,
by anchor (`midi.note[pitch=60]`, `mixer.fader[track=Bass]`), by element
(`[data-title-drag=tempo]`) and by pixel. The canvases that draw what isn't
an element keep their own entry (the arrangement's `AgentPointer`, the
mixer's `MixerRemote` (#1451), the MIDI editor's `MidiRemote` (#1455)),
answering with what their tools committed; everything else gets the mouse's
own DOM events in the live window (`crate::window_pointer`, through the
vendored `dioxus_native_dom::handle_ui_event_in_runtime`), answering with
the actions the window ran.

### The Action List window
One window, two tabs, like REAPER's:

- **Actions**: search; filter by context and by "bound / unbound"; columns
  name, description, context, shortcuts, effect. Select one to add a
  shortcut (press it), remove one, or see conflicts. Run it from here.
- **Mouse Modifiers**: pick a context (or point at something to pick its
  context); a row per trigger × held, its behaviour, a menu of the
  behaviours that context offers, and reset to factory.
- Profiles (Session, REAPER, Logic, Pro Tools) switch both at once.

The which-key popup and the menus read the same data.

## Where it isn't the case today

From a read of the code on 2026-12-17 (main at #1436).

### Keyboard (about 56 handler sites)
- **16 real commands outside the keymap**, among them:
  - ⌘1–9 is handled three times (`apps/studio/src/screen.rs:2447`,
    `features/ui/kit/dock/src/host.rs:621`, and the keymap). The first
    returns early, so the keymap's own `<D-1..4>` never fires.
  - ⌘, Settings, ⌘N new project, ⌘⇧L lights to manual
    (`screen.rs:2428/2437/2459`), all before the keymap and untraced.
  - Native menu accelerators are hardcoded strings (`menus.rs:33-66`).
  - The MIDI editor's key table (Ctrl+A/I/D, Delete, arrows, Q, M, #, B, N:
    `midi-editor-view/src/view.rs:472`) runs before the keymap and stops it.
  - Notation's note-input keys (`notation-view/src/lib.rs:303`, `modes.rs`,
    `gesture.rs:263`).
  - The arrangement's `S` split duplicates `command.split_at_cursor`
    (`timeline-view-model/src/tools.rs:490`); Z arms the zoom tool
    (`arrangement_view.rs:1813`); W arranges panels (`dock/src/host.rs:635`).
  - The stage camera keys (`stage-3d/src/process_view.rs:203`,
    `controls.rs:131`), which also bubble on to the keymap.
  - The EQ's band keys (`eq-view/src/ui/control_view.rs:437`).
- **17 modal or navigation keys** (menus, lists, dialogs, focused controls):
  become context actions.
- **17 text-field keys**: stay local (rule 5), Enter and Escape aside.
- `song-arrangement` looks up only the shipped profile, ignoring the
  person's keymap; Signal's tablet runs a local `Command` enum, not actions.

### Mouse (about 1030 handler sites)
- **About 10 go through the tool host**: the arrangement and notation.
- **About 30 change state with no named action** (Session):
  - MIDI editor grid, snap, selection, lane, wheel camera
    (`midi-editor-view/src/view.rs:385-488`);
  - mixer fold and scroll (`mixer-view/src/components/mixer.rs:226/263`);
  - the dock's share, edge size, collapse, chrome (`screen.rs:575`,
    `dock/src/host.rs:803/864/953/999`);
  - the progress toggle (`title_bar.rs:367`);
  - the browser, media bay and FX bay view state.
- **About 45 drags in Session outside the tool host**: the MIDI roll's own
  tool system, mixer faders and knobs (their own `hit::press`), the title bar
  tempo, position and rate drags, the zoom sliders, the progress scrub, the
  dock's dividers and panel drags, browser drag-and-drop, the stage camera.
  Plug-in UIs and widgets add about 150 more, other apps about 40.
- **About 560 buttons that already run named actions**: fine, but each
  should go through the dispatcher so it's traced with `source: button`.
- `timeline-view/src/tcp.rs` (`TrackRow`) is dead code duplicating the panel
  tool.

### The plumbing
- No span per action; only `ui.key`, `ui.control` and service spans.
- No reverse lookup (action → its keys), no `bindings.list`.
- The keymap is read once, never reloaded.
- `ACTION-SERVED.md` counts 912 actions, the catalog has 980: regenerate.
- The `command` contract is in no MCP tool set; Session's MCP help text and
  profile disagree on the default sets.

## Plan

Each step ships on its own, behind tests, and leaves the app working.

1. **Quick wins.** Remove the hardcoded ⌘1–9 (both), move ⌘, ⌘N and ⌘⇧L
   into the keymap, read menu accelerators from it, make the two keymaps
   one, regenerate `ACTION-SERVED.md`, put `command` in an MCP set.
2. **One dispatcher and its span.** Every input path calls it with its
   `source`. Add `bindings.list`, `bindings.for_action`, `bindings.conflicts`;
   reload the keymap when its files change.
3. **The Mouse Map as data.** Serde `Bindings`, name every behaviour, load
   the factory and personal mouse map, move tools' own modifier checks into
   picks, add the `gesture` span. `session do bindings.bind` works for mouse
   rows.
4. **The Action List window**, both tabs, over those actions.
5. **Bring the stragglers onto the tool host**, one surface at a time, each
   with its contexts in the mouse map and `session point` reaching it: the
   MIDI editor (adopting the unused `MouseMap`'s contexts), the mixer, the
   title bar drags and zoom sliders, the dock, browser drag-and-drop. Then
   the MIDI editor, notation, stage and EQ key tables into their contexts.
   Done (2026-12-18): the dock's dividers, edges and the title bar's
   panel and progress buttons are `dock.*` / `workspace.*` actions served
   by the window; the value controls (title bar tempo, position, rate, the
   zoom sliders, the progress scrub, the mixer's faders, pans and knobs)
   share `value-drag`'s places and behaviours (`drag.adjust`,
   `drag.adjust_fine`, `double_click.reset`, `double_click.type_value`; a
   double click is its own place, `mixer.fader.double_click`); the mixer's
   pointer is a tool on the tool host. The MIDI editor: its keys are
   `command.midi_*` in the `Midi` context (#1447), its grid, snap, lane and
   camera `midi_editor.*` (a window's own), its selection `midi_selection`
   (presence); its pointer is a tool on the tool host (`fts.midi`) whose
   gestures are the mouse map's `midi.` places (`midi.note`,
   `midi.note.click`, `midi.note.double_click`, `midi.note_edge`,
   `midi.empty`, `midi.empty.double_click`, `midi.velocity`, `midi.cc`,
   `midi.cc.double_click`, `midi.keys`, `midi.wheel`) and behaviours
   (`midi.move_note`, `midi.copy_note`, `midi.marquee`, `midi.draw_note`,
   `midi.paint_velocity`…). The chart's keys are `chart_view.*` (36 window's
   own actions, `chart::ChartViewAction`), bound in the factory's
   `chart.styx` under the `chart` context, which the chart says while it's
   editing (an input mode, something selected); the view keeps only what's
   typed into a field, and a view with no keymap (Signal, the web) reads
   the same table (`notation_view::keys::action_for`, a test holds the two
   together). The 3D stage's camera keys are `stage_camera.*`
   (`recall_camera`, `camera_back`, `save_camera`, `toggle_follow_cuts`;
   `lights::StageCameraAction`), bound in `stage.styx` under the `stage`
   context: the pane no longer sends its keys to the viewer (they reached
   both it and the window before); the window sends the action it bound,
   by name, and the viewer's own window reads the same table
   (`stage_3d::controls::key_action`). `session point` and MCP's
   `studio.point` reach the mixer: a mixer target (`mixer.fader[track=Bass]`,
   any control or `mixer.strip`; a strip's anchor id), a window point over
   its strips, or what follows a press there goes to its tool host
   (`mixer_view::MixerRemote`), anything else to the arrangement. The
   mixer's wheel is `mixer_view.scroll_mixer` (and `scroll_mixer_to`;
   `mixer::MixerViewAction`, a window's own). They reach the MIDI editor
   too: a `midi.` target (`midi.note[pitch=60]`, `[pitch=60,at=bar 3]`,
   `midi.empty[pitch=64,t=2.5]` with `t` in quarter notes into the item,
   `midi.velocity[note=…]`, `midi.key[pitch=60]`…), one of its anchor ids
   (`note:7`, `note:7@end`, `stem:7`, `row:60`; `midi:<id>` for any), a
   window point over it, or what follows a press there goes to its tool
   host (`fts.midi`, `midi_editor_view::MidiRemote`) as the mouse's does,
   held keys and all; its geometry publishes a `ticks` axis across the roll
   and each note's `pitch`. `session point` reaches the rest of the window
   (2026-12-18): a window point off the arrangement's lanes, the mixer's
   strips and the MIDI editor, or an element by its attributes
   (`[data-title-drag=tempo]`, `[data-switch=mute]`, `[data-dock-divider]`,
   `dom:<selector>`), is pressed, moved, let go, double-clicked and wheeled
   as the mouse's own events in the live window's document (Blitz's event
   driver run inside the window's runtime: hover, press, click, capture,
   focus, then the handlers), a drag begun there staying the window's until
   let go (a browser chip dropped on a lane), each step answering the
   element under it and the actions the window ran. That covers the title
   bar's drags and buttons, the zoom sliders, the progress scrub, the dock,
   the track panel and toolbars, the bays, the browser, the inspector, the
   notes, the Action List, Settings and the 3D stage's mouse camera (its
   pane forwards the DOM's events to the viewer). Window tests: the tempo
   dragged, a dock divider, a Track Manager switch, a template dropped on
   the lanes (`apps/studio/src/tests/window_point.rs`). Left: typed values
   over a control (#904), a pop-out window (only the main window's document
   is handed over), and what isn't the window's document (the native menu
   bar, which runs named actions anyway; the title strip's window drag;
   files dragged in from the desktop). Held keys are momentary bindings: a
   binding with a `release` (`{keys "z", action "arrangement.arm_tool
   tool=fts.zoom", release "arrangement.arm_tool tool=fts.arrange", context
   @Main}`) runs its action as its key goes down and its release as it comes
   up, takes no key from a sequence (`z` held and `z z` side by side), and
   is one chord; the arrangement no longer reads `z` itself. W for arranging
   panels was already gone (#1442).
6. **Custom tools**: compose (level 1), then describe (level 2), then the
   scripted tool (level 3) once the language is chosen.
7. **Plug-in editors have their own.** Decided 2026-12-18: a plug-in is
   its own product (a CLAP or VST3 editor in any host), so its keys and
   mouse gestures don't depend on Session's keymap. Every FTS plug-in
   editor shares one layer, `plugin-input`
   (`features/engine/plugin-hosting/plugin-input`, a library over the
   key-bindings contract's `Keys`, `Binding` with `release`, `Context`,
   `MouseBinding` and `KeyAction`): what a plug-in ships (`Offered`: its
   named actions, factory key bindings, places with the behaviours each
   offers, factory mouse rows), those with a person's changes over them
   (`PluginInput`, changed by the contract's `bind`, `unbind`, `reset`,
   `bind_mouse`… and refusing an action or a behaviour the plug-in
   doesn't have), kept per plug-in in
   `<config>/FastTrackStudio/Plugins/<plugin>/input.json` (in a browser,
   in memory), typed mouse maps over them (`MouseMap<P: Place>`), and one
   span per action run (`action.run {plugin, action, source}`). Cmd is
   Ctrl in a plug-in's maps, as hosts read them.
   Done: the value controls every editor has (`fts-audio-ui`'s knobs,
   sliders, levers, ramps, range knobs, the XY pad, the hardware faces'
   knobs) take their gestures from it: places `control.knob`,
   `control.slider`, `control.pad`, each with `.click` (`click.grab`,
   `click.reset`), a drag (`drag.adjust`, `drag.adjust_fine`,
   `drag.adjust_finest`), `.double_click` (`double_click.reset`) and
   `.wheel` (`wheel.step`, `wheel.step_fine`, `wheel.step_finest`); a
   focused control's keys are actions in the `control` context
   (`control.step_up`, `_fine`, `_finest`, `control.step_down…`,
   `control.page_up`, `control.page_down`, `control.to_min`,
   `control.to_max`, `control.reset`, `control.type_value`). The
   factory's bindings are what the controls did (a test holds every
   combination of keys to it); Page Up and Page Down became keys a binding
   can name (`pageup`, `pagedown`). `plugin_core::editor::input::
   use_plugin_input` provides an editor's bindings to its controls;
   `PluginRoot` does it under the editor's title, so every editor built
   on the chrome has its file.
   The EQ (`eq-view`'s `eq_bindings`) is the first editor with its own:
   its keys are actions bound in its keymap (`eq.remove_bands` on Delete
   and Backspace, `eq.place_mid`/`_side`/`_left`/`_right`/`_stereo` on
   M/S/L/R/N, `eq.delta` on D, and held `eq.focus` on F, `eq.sweep` on B
   and `eq.sweep_cut` on Shift+B, released by `eq.unfocus` and
   `eq.sweep_end`); its graph's gestures are the mouse map's places
   `eq.band.click` (`band.select`, `band.add_to_selection`,
   `band.range_select`, `band.toggle_bypass`, `band.cycle_shape`,
   `band.cycle_slope`), `eq.band` (`drag.move`, `drag.frequency`,
   `drag.resonance`, `drag.resonance_fine`), `eq.band.double_click`
   (`double_click.name`), `eq.band.wheel` (`wheel.width`, `wheel.gain`,
   `wheel.range`, `wheel.gain_and_range`, each with `_fine`), `eq.graph`
   (`drag.marquee`, `drag.marquee_add`) and `eq.graph.double_click`
   (`double_click.add_band`, `_dynamic_band`, `_spectral_band`). The
   factory's rows and keys are made by the EQ's old resolvers, every key
   and combination of keys held (tests hold the two together). An editor
   that embeds the graph without shipping its places (the saturator, the
   reverb) gets the factory's. The graph's handlers stay (`eq_graph.rs`
   and the band popup only route events and pump the drag), so their
   input counts in `layout-baseline.txt` don't fall; what they decide is
   the map's.
   Every editor has an action of its own, `editor.show_bindings` (`?`),
   and a list to answer it: `plugin_core::editor::input::InputList`, the
   `action-list` crate's view over the plug-in's bindings (its actions
   with their keys, its places by combination of keys held), every change
   the contract's action, applied and kept in the plug-in's file, keys
   bound to a control's action going to the `control` context. The EQ
   opens it over its graph. Left: running an action from the list (its
   Run button does nothing in a plug-in: what an action does there is the
   editor's code), the other editors opening the list (they have the
   bindings, through `PluginRoot`, not yet the key), the band popup's own
   field keys (a text field's: rule 5), and `plugin-core`'s older canvas
   controls (`canvas/controls`), which no editor on the chrome uses.

A test guards each step from going back. **Done:** the layout gate
(`scripts/layout-gate.py`, run by `just pr-merge`) counts, in each file of
`apps/` and `features/` (tests aside), the places that read a key's
identity or take a raw press, move or wheel themselves, and holds each to
`layout-baseline.txt` (90 files, 323 places when it started). A new file
that reads input itself, or more places in one, is red; fewer pass. A
text field's own typing counts too: a new one raises the baseline by hand
with the reason in the commit.

## Decisions for the owner

1. The scripting language for level 3 tools: Lua or wasm (or both).
2. Scope of the first pass: Session only, or plug-in UIs' knobs and faders
   too (they'd become `plugin.set_param` actions with `control.*` mouse
   contexts for fine adjust, reset, type a value).
3. Whether the REAPER profile ships as a full second keymap and mouse map
   from day one.
