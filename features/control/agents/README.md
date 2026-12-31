# Agents: MCP and the control socket

Everything Studio does is a named action (`actions::CATALOG`). Agents reach those actions on the Studio the owner is looking at, through the same paths a press takes. The design is studio#1147; the epic is #981.

| crate | what it is |
|---|---|
| `action-surface` | the action table as an architect `Surface`: each action is an op with its schema and effect, a refusal is a typed `Fault`, a group of calls is one undo step, and `watch.changes` is a subscription |
| `studio-mcp` | Studio's MCP server (architect's `architect-mcp` over that surface): tool sets, the old tools' parity table and aliases, prompts |
| `agent-socket` | the running Studio's control socket: owner-only, behind a pass kept on a `0600` card beside it; also the wire, finding the newest Studio, and the client |
| `mcp-client` | for tests: a client of an app's `mcp` server over stdio. A server that ends early fails the test with its own stderr and its headless app's, and only a few run at once |

The app side lives in `apps/studio/src/control.rs` and `apps/studio/src/agent.rs`. A request waits until the window takes it in on its next frame, and the window runs it as its own person, exactly as a press. It shows in the window at once and that person's undo takes it back. Whatever no window serves goes to the engine. Nothing runs on the audio thread.

## Using it

Studio must be running (`studio …`); every Studio serves the socket unless `STUDIO_AGENTS=0` is set. Without a running Studio, `studio mcp --start` starts a headless one.

An MCP client (Claude Code's `.mcp.json`, or any client that starts a server on stdio):

```json
{
  "mcpServers": {
    "studio": { "command": "studio", "args": ["mcp"] }
  }
}
```

The command is `studio` on `PATH`, or the full path to the binary, e.g. `target/release-fast/studio`. These `args` change what `studio mcp` attaches to and how it serves:

| args | what they do |
|---|---|
| `--session <folder>` | attach to the Studio hosting that folder |
| `--socket <path>` | attach to one Studio by its socket |
| `--tools core,mix,lighting` | the tool sets to offer (default: `core` and `window`) |
| `--start` | start a headless Studio if none is running |
| `--http 127.0.0.1:<port>` | serve streamable HTTP instead of stdio |

From a shell, with no MCP client:

```sh
studio do read.get_transport                         # any action; its answer as JSON
studio do mixer.set_volume id=1 gain=0.5              # field=value (JSON where it parses)
studio do workspace.recall_screenset --json '{"screenset": {"slot": 4}}'
studio look --out window.png                          # the window's picture; its elements as JSON
```

Exit codes: `0` done, `2` refused (the refusal printed as JSON), `3` no Studio running.

## Tools

These tools are always offered:

| tool | what it does |
|---|---|
| `actions` | search the actions |
| `describe` | one action's schemas |
| `run` | call any action |
| `batch` | several calls as one undo step, all or nothing |
| `watch` | events, e.g. `watch.changes` |
| `tools` | switch tool sets |

Each set adds one tool per action in it, named `contract_action` (for example `mixer_set_volume`). The running app adds three window tools:

| tool | what it does |
|---|---|
| `studio_windows` | each window's screenset, selection and edit cursor |
| `studio_use_window` | which window later calls go to |
| `studio_look` | a PNG of the window and its element and anchor tree, or of a view framed as asked ([looking at one part of the song](../../../docs/session/mcp.md#looking-at-one-part-of-the-song)) |

A batch holds 64 calls. For more, or with reads and listening between, open a step first (`project_history_begin_history_step`), make as many calls as it takes, and end it: all of it is one undo. Where nobody else can edit the song (`studio mcp --offline`) batches join the open step too, and one refused part way takes back only its own part; with the app open a batch in an open step is refused as a conflict. A step left open is closed when its client goes, or after its `timeout_s` with nothing joining it (an hour in all at most); it stays one step, called "… (unfinished)".

Reads are also resources (`studio://read.get_project`).

## A refusal

The same over MCP (`structuredContent`, with `isError`) and over the engine's HTTP (`/action`, `/batch`, where the refusal's own fields are beside it):

| field | what it says |
|---|---|
| `class` | what kind of no: `bad_call`, `not_found`, `refused` (a rule), `conflict`, `not_allowed`, `busy`, `not_served`, `unavailable`, `limit`, `failed` |
| `retry` | `never`, `after_reading` (change the call), or `later` with `after_ms` |
| `see` | the reads that answer the question |
| `message` | its words |
| `detail` | the contract's own error (`{"contract": "mixer", "error": "no_such_track", "id": 4}`); a batch's names its `step` |

The classes are one table over every contract's errors: `features/control/actions/actions/src/refusals.rs`. A new error doesn't compile until it has a row.

## Asking first

`run {name: "preview.preview_actions", args: {actions: [{action: "track.remove_track", id: 2}]}}` says what calls would do without doing them: whether they'd be applied or which is refused and why, what each touches, and everything they'd destroy. An action that isn't an edit of the document (the transport, a device, a file) says it wasn't tried.

## The names are an API

[`docs/api/ACTIONS.md`](../../../docs/api/ACTIONS.md) lists every action, and `reference/api/actions.json` each one's arguments, as published. A change that would break a caller (a name or a field gone, a range narrower) fails `cargo test -p action-surface --lib api`, which says what to do: add the old name to `ALIASES`, or keep it in `DEPRECATED` until the next major version. What only adds passes, and asks for a minor version. The rule is in `features/control/actions/actions/src/api.rs`.

## Tests

- `apps/studio/tests/integration/agents/mcp.rs` (in the `integration` program): a real MCP client (`rmcp`) drives `studio mcp` attached to a headless Studio. It lists the tools, reads the project and the window, switches the screenset, selects a track, moves an item, undoes the move, and looks at the window.
- `apps/studio/engine-assembly/src/tests/served.rs`: the #1017 sweep. Every action is called as a tool and its answer is checked against `ACTION-SERVED.md`.
