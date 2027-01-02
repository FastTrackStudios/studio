# Merging a pull request: `just pr-merge <n>`

Hosted CI is too slow to wait on, so our own pull requests are checked on the
machine that built them (battleship, airlock) and merged at once. This is how
that leaves the evidence on the pull request instead of nowhere.

```sh
just pr-verify 1260       # the fast checks, posted to the PR; merge nothing
just pr-merge 1260        # the same, then merge it if every step passed
just pr-verify-full 1260  # every step, the tests and rt-check too: before a release (add --merge to merge)
```

The fast checks are what a pull request needs: the compile is the check (`cargo check --workspace
--all-targets`), plus fmt on the touched files, clippy on the affected packages, the layout
gate, `Cargo.lock`'s budget and the gates' own tests (seconds, no build). The apps' tests and
rt-check are not run on a pull request: run `just pr-verify-full` between
releases (a release tag's run on GitHub is the full suite; nothing runs after a merge).

Run it from the devenv shell of any worktree, on any host. The PR must be ready
(not a draft), into `main`, from this repository (a fork's code isn't run here).

## What it does

1. **Takes the PR's head commit.** This worktree when its HEAD is that commit
   (it must be clean); otherwise a scratch worktree beside it
   (`../.pr-verify/pr-<n>`, kept for the next run's warm `target/`, removed
   after a merge).
2. **Runs the steps**, each whatever the one before did, in the devenv shell
   (`CARGO_INCREMENTAL=0`; the first six are `pr-merge`'s, the rest `pr-verify-full`'s):

   | Status | What | Red when |
   |---|---|---|
   | `local/fmt` | rustfmt on the `.rs` files the PR touches | a file that was clean (or is new) isn't |
   | `local/check` | `cargo check --workspace --all-targets --locked` | it fails |
   | `local/clippy` | `cargo clippy -- --no-deps -D warnings` on the packages `cargo rail plan` names | compilation fails or a finding is in a file the PR touches |
   | `local/layout` | `scripts/layout-gate.py` | the layout is worse than `layout-baseline.txt`. To see only what the PR itself adds: `just layout-new` |
   | `local/lockfile` | `scripts/lockfile-budget.py` | `Cargo.lock` has more outside packages, or more of them in several versions, than `lockfile-budget.txt` |
   | `local/scripts` | the gates' own tests | one fails |
   | `local/tests` | `scripts/ci-tests.py`: the fast set plus the affected packages | a failure not in `scripts/known-failures.txt` that passes on the PR's merge base (see "A test that fails on main too"), or a test binary that hangs |
   | `local/rt-check` | `scripts/rt-check.py` | a real-time path allocates |

   A docs-only PR (Markdown no Rust source names) runs none of them and posts
   `local/docs`. If `check` fails, the steps after it say "not run".
3. **Posts a commit status per step** on the head commit (pending when it starts;
   then the result, the time and the host), and `local/ci-pr`, green only when
   every step is.
4. **Posts one comment** on the PR (the same one, updated, on every run): the
   table, the host, the commit, the packages, and each failing step's output in
   a collapsed block. The full logs stay on the host (the path is printed).
5. **`pr-merge` only:** if every step passed and the statuses and comment were
   posted, `gh pr merge --squash --admin --match-head-commit <sha>` (so a push
   after the check is never merged unchecked), then it cancels the PR's
   in-flight GitHub CI runs. Anything red: nothing merges, the failures are printed.

## A test that fails on main too (`pr-verify-full`)

`main` is sometimes red in a test no PR touched. A PR that merely sits on it must still merge, so
when `local/tests` finds failures that are not in `known-failures.txt`, `pr-verify` runs *those
tests alone* on the PR's merge base (a throwaway worktree of that commit, using cargo's own
`-p crate --test file` hint from the failure) and sorts them:

- **fails on the base too:** not this PR's. Reported in the comment ("Tests failing on the merge base
  … too") and in the status ("all also failing on main"), and **not red**: the PR merges.
- **passes on the base, or isn't there:** this PR's, so red, named in the comment.
- **never sent to the base** (so red as before): a test binary that crashed, hung or did not
  compile, and a failure cargo gave no way to run again.

A flaky test that failed here and passes there is red: run `just pr-verify <n>` again. This is
not `known-failures.txt`, which stays the owner's list.

**A failure only airlock shows** (an `rt-check` allocation test, a timing race, a macOS-only
difference) is judged on Linux: run `just pr-merge <n>` on battleship, whose result decides. If it is
green there, the PR merges; the macOS-only failure belongs to the Ignition thread's own work.

## A test binary that hangs (`pr-verify-full`, `just ci-pr`, a release's run)

`ci-tests.py` gives each test binary 10 minutes (`--binary-timeout SECONDS` or
`CI_TEST_BINARY_TIMEOUT`; the slowest binaries take about 90 seconds). Past that it kills the test
binary (not cargo), prints `ci-tests: TIMED OUT <binary> after <n>s`, and goes on with the next one:
the run is red and the report names the binary and the tests that had been running over 60 seconds
and never finished (the suspects). This applies to `just pr-verify`, `just ci-pr` and a release's
`--workspace` run alike, so a hang costs 10 minutes and a red status, not hours of a runner.

## Why fmt and clippy look only at the files you touched

The tree isn't rustfmt-clean (about 21,000 diffs) and clippy has findings on
`main`, so a whole-tree check would be red for every PR. A step is red for what
the PR made worse: a `.rs` file that was clean and isn't, a clippy finding in a
file the PR changed. What it didn't cause is counted in the status. `--strict-clippy`
makes every finding red.

## Which packages

`cargo rail plan --json` is asked first. The repository records no rail
evidence, so it answers "the whole workspace" for every diff; then the affected
packages are the changed ones and their dependents, read from `cargo metadata`
(a change to `Cargo.lock`, a root `Cargo.toml` or the toolchain file runs the
fast set only: the whole suite is a release's). The comment says which it used.
Recording evidence on a full run (`cargo rail plan evidence`) would let
rail narrow by itself.

## What CI does with it

It is off unless the pull request carries the `ci` label. With it, `PR checks`
(`.github/workflows/ci.yml`) starts with `scripts/local-gate.py`: it reads the
statuses on the PR's head commit and, when `local/ci-pr` and every other `local/*` status is
green and each was posted by `fts-forge[bot]` or the owner, sets `LOCAL_CI_SKIP` and every later
step does nothing. The job still reports `PR checks`, green, in seconds, so the required status
and the ruleset are untouched and no hosted minutes go on our own PRs. Anything else runs the
checks as before: a fork's PR, no statuses, one red or pending, a status from another account,
the API failing. The safety net is the full suite on a release tag.

## Rules

- No incremental builds: the devenv shell sets `CARGO_INCREMENTAL=0` (about 19 GB of incremental
  state a worktree otherwise). Only the owner's main checkout turns it on (`devenv.local.nix`:
  `env.CARGO_INCREMENTAL = lib.mkForce "1";`), or one command with `CARGO_INCREMENTAL=1`.
- Builds are battleship's (Linux). Airlock is Ignition's: use it for macOS checks only.
- No `RUSTFLAGS` or `CARGO_TARGET_DIR`, and no `RUSTC_WRAPPER` other than kache (the
  devenv shell sets that one): it refuses to run. It stops below 50 GB free on the disk
  `target/` really lives on, a symlink followed (`PR_VERIFY_IGNORE_DISK=1` goes on), and
  before each step below 20 GB: that step says "not run" and nothing merges, instead of cargo
  dying with ENOSPC mid-build when other agents' builds fill the drive.
- `--only fmt,check` runs just those steps and posts nothing; `--no-post` runs
  everything and posts nothing. Neither can merge.
- `PR_VERIFY_IN=` (empty) runs the commands without `devenv shell --`, for a host without it.
