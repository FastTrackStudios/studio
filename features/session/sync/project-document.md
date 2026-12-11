# `project-document` against `sync-conformance`

Run on 2026-11-30 (rewrite `3005f72`) with a thin adapter in a scratch test
(not committed: `project-document` belongs to another worker). The adapter
only renames: `version()` → `ProjectDocument::version`, `updates_since(v)` →
`Some(missing_from(&v.0))`, `receive(u)` → `import_all(&u)`, an edit is
`MarkerAction::AddMarker` with id `n`.

| Promise | Result | What `ProjectDocument` lacks |
|---|---|---|
| copies_that_took_in_the_same_updates_agree | pass | |
| many_copies_converge_over_a_lossy_network (40 copies, 240 edits, 1 in 5 lost) | pass (0.4 s) | |
| updates_since_sends_what_is_missing_then_nothing | fail | `missing_from` always returns bytes (an empty Loro export is not empty), so it never says "nothing": it needs `Option<Vec<u8>>`, `None` when their version already includes ours (`VersionVector` `>=`) |
| a_newcomer_gets_everything_from_nothing | fail | the same: an empty copy answers with bytes |
| bytes_that_are_not_updates_are_refused_and_change_nothing | fail (panic) | `import_all` returns nothing and `debug_assert!(false)`s on bytes Loro refuses (`src/lib.rs:150`): it needs to return `Result`, naming the first update Loro refused, and import the rest one by one |
| bytes_that_are_not_a_version_are_refused | fail | `missing_from` reads bytes that aren't a version as the empty version (`unwrap_or_default`) and sends everything: it needs to refuse them |

The adapter, once `ProjectDocument` has those three, is the test file to add
beside `tests/conformance.rs`: `impl sync::SharedDocument for ProjectDocument`
and `sync_conformance::suite!`.
