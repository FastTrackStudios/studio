# Writing your own tool

A tool is what a drag in the arrangement does: move an item, trim it,
draw a razor area. You can write your own, in **Luau** or as a
**WebAssembly** module, and bind it to a drag like any built-in one. It
runs on every platform Session does (desktop, iOS, the web), with no
rebuild.

A tool of yours can only ask for actions by name, the same ones a key, a
menu or `session do` runs. So whatever it does is undoable, traced, and
could have been done by name.

## Where it goes

Put the file in the **Tools** folder, next to your **Keymaps** folder (on
Linux `~/.local/share/studio/Tools`). Use `.luau` (or `.lua`) for a script
and `.wasm` for a module. The file `splitter.luau` is the tool
`ext.splitter`. Session reads the folder again whenever a file in it
changes.

## Binding it

Bind it to a place and keys in the mouse map, with the Action List's
Mouse Modifiers (`?`), or by name:

```sh
session do key_bindings.bind_mouse \
  'binding={"place":"item","held":{"alt":true},"does":"ext.splitter"}'
```

The places are `empty_lane`, `item`, `item_edge`, `fade_handle`,
`razor_area` and `take_lane`. `session do key_bindings.list_mouse` lists
them, with what each one offers. Your binding replaces whatever was on
that place and those keys. `key_bindings.reset_mouse` puts the factory's
back.

## What it's told, and what it answers

Each input reaches the tool as one **event**:

| field | |
|---|---|
| `input` | `press`, `move`, `release`, `wheel`, `key`, `cancel`, `hover` |
| `x`, `y` | where, in the lanes' pixels |
| `seconds` | the time there |
| `under` | what's under the pointer, topmost first: each one's `id` (`item:12`), `kind` (`item`, `item@start`, `lane`, `razor`) and `parent` |
| `held` | `shift`, `ctrl`, `alt`, `meta` |
| `button`, `clicks` | on a press |
| `lines`, `across` | on a wheel |
| `name` | on a key |

It answers with one of these:

- **Nothing** (`nil`): nothing happens.
- **`"pass"`**: the press isn't this tool's, so the next binding takes it.
- **`{cursor = "col-resize"}`**: changes the pointer.
- **`{preview = {calls}, readout = "…"}`**: what letting go now would
  do. A preview may only move the view (scroll, zoom, select); a call that
  would change the song is refused until the commit.
- **`{commit = {calls}}`**: the gesture's done, written as one undo step.
- **`{cancel = true}`**: stopped, with nothing written.

Add `done = true` to an answer to let go of the tool. A **call** is
`{action = "item.split_item", id = 12, at = 3.5, new_id = 99}`, the same
as `session do item.split_item id=12 at=3.5 new_id=99`.

## Luau

Define `input(event)`. Keep whatever you need between events in your
own variables. The script runs sandboxed (no files, no OS) with a 16 MB
memory cap.

```lua
-- Split the item you press on, where you let go.
local item = nil
function input(event)
  if event.input == "press" then
    for _, anchor in event.under do
      if anchor.kind == "item" then item = tonumber(string.sub(anchor.id, 6)) end
    end
    if item == nil then return "pass" end
    return { cursor = "col-resize" }
  elseif event.input == "move" then
    return { preview = {}, readout = string.format("split at %.2f s", event.seconds) }
  elseif event.input == "release" and item ~= nil then
    local id = item
    item = nil
    return { commit = { { action = "item.split_item", id = id, at = event.seconds, new_id = 900000 + id } } }
  end
  return nil
end
```

## WebAssembly

The module imports nothing and exports three things:

- `memory`;
- `alloc(len: i32) -> i32`: room for an event of `len` bytes;
- `input(ptr: i32, len: i32) -> i64`: the event, as UTF-8 JSON at `ptr`.
  It returns where its answer's JSON is, as `ptr << 32 | len`, or 0 for
  none.

Any language that compiles to `wasm32-unknown-unknown` works (Rust,
Zig, C, AssemblyScript). Each event may run at most 50 million
instructions.

## When it goes wrong

A tool that doesn't load is left out. One that fails on an event cancels
that gesture. Either way the trace says why
(`tools: a tool of yours …`). A refused call is shown on the window's
line.
