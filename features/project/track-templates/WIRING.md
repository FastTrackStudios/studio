# Wiring the golden template (for the owner of `features/control/actions`)

`golden-template` prepares a project with old Studio's golden template
(`golden_template::prepare`, served by `Engine::prepare` in
`apps/studio/engine-assembly`). It is reachable today from the command line
(`engine open <file> --prepare`), HTTP (`POST /open {"path": …, "prepare":
true}`) and the engine's MCP `open` tool (`"prepare": true`). What it lacks is
a name in the named dispatch, because every name is a line in
`features/control/actions` (another worker's file). The lines it needs:

## The action

| name | value | what it does | served by |
|---|---|---|---|
| `session.prepare` | `{}` (no fields) | Prepare the project open now with the golden template: its tracks filed into the template's group folders and buses, the chains, the kit's and vocals' returns, the gates keyed by the triggers, the levels found by listening; one undo step; none when the project is prepared already | `Engine::prepare()` |

It is not a document action of a contract (the document only sees the
ordinary track, mixer, routing, fx and item actions it expands to, run as
one step), so in `actions` it belongs beside the other engine commands, a
unit variant, for example:

```rust
// features/control/actions/src/lib.rs, Action
/// Prepare the project with the golden template (old Studio's prepare on open).
Prepare,
```

```rust
// apps/studio/engine-assembly/src/lib.rs, Engine::run
Action::Prepare => self.prepare().map(|report| answer(serde_json::to_value(report))).map_err(|why| Refusal::from(EngineError::from(why))),
```

`Engine::prepare` gives `PrepareReport { actions, chart, notes }`
(serializable; `chart` is a `ChartNote`: what became of the song's
chart); `EngineError: From<PrepareFailed>` is already there. A
`session.prepare` that lays the chart beside the session calls
`prepare_with(PrepareOptions::beside(folder))`, as `open` with
`prepare: true` does.

## Coverage (`reference/6985ad98f/coverage.tsv`)

Old Studio had no action for its prepare: it ran on `SESSION_OPEN` (unless
`FTS_SESSION_PREPARE=0`). These rows can name `session.prepare` beside what
they already say, once it exists:

| old | now |
|---|---|
| `SESSION_OPEN` (prepare on) | `open` with `prepare: true`, or `session.prepare` after `open` |
| `DRUMS_TRIGGERS` | covered also by `session.prepare` (its trigger step) |
| `DRUMS_VERBS` | covered also by `session.prepare` (the drum returns' reverbs and faders) |
| `SESSION_MARK_KINDS` | not by prepare: the kinds aren't written on tracks yet (see golden-template's README, "Not ported") |
| `TRACK_ADD_INSTRUMENT` | stays "not carried" (the owner dropped it); `track_template::insert` with the golden template's group would do it |
