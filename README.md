# Studio, rebuilt

This branch (`rewrite`) is Studio rebuilt on the FastTrackStudios Rust style guide:
the same functionality, far fewer lines, and a crate graph where an edit recompiles
what it touches. It started empty and shares no history with `main`.

- The plan: `proposals/studio/README.md` in `Codys-Wright/rust-best-practices`.
- The state of the work: `proposals/studio/REPORT.md` there (branch `studio-rewrite`).
- Work lands here from `rw/<task>` branches, only after their checks pass.

Nothing here replaces `main` until every item of the gate in the plan's
`ORCHESTRATION.md` is met.
