# jobs

Long work done in the background (rendering, reading waveforms, opening or saving a file): how far along each is, and stopping one that can stop. `JobBoard` holds the rules; `Jobs` is the engine's service; `jobs-conformance` its promises; `jobs-fake::BoardJobs` keeps them in memory.

## Wiring

The engine's own, not the document's: not saved, not synced. One `Jobs` in `studio-engine`, wrapped in `architect::Traced`, handed to whatever does long work. The action table gets `jobs` (list_jobs Reads, cancel_job Changes; needs nothing), run with `jobs::run`. Full detail: `features/project/WIRING-remaining.md`.
