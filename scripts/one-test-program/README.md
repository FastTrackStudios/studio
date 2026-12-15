# Moving a crate's tests into one test program

The tools PR #1391 was made with; the next batches use them.

- `convert.py --only <crate>[,<crate>…] [--mode lib|integ] [--ignore <test files>]`: moves `tests/*.rs` into `src/tests/` (modules of the library), fixes `crate::` paths, `tests/common/` → `src/tests/common.rs`, `CARGO_TARGET_TMPDIR`, one `#[global_allocator]`, and puts tests that cross processes into an ignored `tests/integration/` program. Reads `/tmp/studio-meta.json` (`cargo metadata --format-version 1 --no-deps`).
- `fixrefs.py`: rewrites `--test <name>` commands and `tests/<name>.rs` paths in docs and scripts. Check its diff; it also touches strings that quote cargo's output.
- `count.sh <worktree> <log> <pkg…>`: tests per package (`cargo test -- --list`); compare against `origin/main`.
- `capped.sh <worktree> <log> <cargo args…>`: a run under `systemd-run -p MemoryMax=24G -p MemorySwapMax=0` and a 15 minute timeout. Start it with `setsid nohup … &` (a plain `&` is killed when the tool call ends); under a load average in the hundreds a build needs a longer timeout.

Gotchas met: the prek hooks need `PREK_ALLOW_NO_CONFIG=1` in a worktree; tests that read the crate's own sources must skip `src/tests*`; `examples`/`benches` that include `tests/<helper>/mod.rs` by `#[path]` keep those folders in place; main's other integration programs use `tests/integration.rs` + `#[path]`, ours `tests/integration/main.rs`, both binaries are `integration`.
