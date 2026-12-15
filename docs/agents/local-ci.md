# Merging a pull request: `just pr-merge <n>`

Hosted CI is too slow to wait on, so our own pull requests are checked on the
machine that built them (battleship, airlock) and merged at once. This is how
that leaves the evidence on the pull request instead of nowhere.

```sh
just pr-verify 1260     # run the checks, post them to the PR; merge nothing
just pr-merge 1260      # the same, then merge it if every step passed
```

Run it from the devenv shell of any worktree, on any host. The PR must be ready
(not a draft), into `main`, from this repository (a fork's code isn't run here).

## What it does

1. **Takes the PR's head commit.** This worktree when its HEAD is that commit
   (it must be clean); otherwise a scratch worktree beside it
   (`../.pr-verify/pr-<n>`, kept for the next run's warm `target/`, removed
   after a merge).
2. **Runs the steps of `just ci-pr`**, each whatever the one before did, in the
   devenv shell:

   | Status | What | Red when |
   |---|---|---|
   | `local/fmt` | rustfmt on the `.rs` files the PR touches | a file that was clean (or is new) isn't |
   | `local/check` | `cargo check --workspace --all-targets --locked` | it fails |
   | `local/clippy` | `cargo clippy -D warnings` on the packages `cargo rail plan` names | a finding is in a file the PR touches |
   | `local/layout` | `scripts/layout-gate.py` | the layout is worse than `layout-baseline.txt` |
   | `local/tests` | `scripts/ci-tests.py`: the fast set plus the affected packages | a failure not in `scripts/known-failures.txt` |
   | `local/rt-check` | `scripts/rt-check.py` | a real-time path allocates |
   | `local/scripts` | the gates' own tests | one fails |

   A docs-only PR (Markdown no Rust source names) runs none of them and posts
   `local/docs`. If `check` fails, clippy, tests and rt-check say "not run".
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
fast set only: the whole suite is `main`'s). The comment says which it used.
Recording evidence on `main`'s full run (`cargo rail plan evidence`) would let
rail narrow by itself.

## What CI does with it

`PR checks` (`.github/workflows/ci.yml`) starts with `scripts/local-gate.py`: it reads the
statuses on the PR's head commit and, when `local/ci-pr` and every other `local/*` status is
green and each was posted by `fts-forge[bot]` or the owner, sets `LOCAL_CI_SKIP` and every later
step does nothing. The job still reports `PR checks`, green, in seconds, so the required status
and the ruleset are untouched and no hosted minutes go on our own PRs. Anything else runs the
checks as before: a fork's PR, no statuses, one red or pending, a status from another account,
the API failing. `main`'s run after the merge (the full suite) is unchanged: the safety net.

## Rules

- Builds are battleship's (Linux). Airlock is Ignition's: use it for macOS checks only.
- No `RUSTFLAGS` or `CARGO_TARGET_DIR`, and no `RUSTC_WRAPPER` other than kache (the
  devenv shell sets that one): it refuses to run. It stops below 50 GB free on the disk
  `target/` really lives on, a symlink followed (`PR_VERIFY_IGNORE_DISK=1` goes on), and
  before each step below 20 GB: that step says "not run" and nothing merges, instead of cargo
  dying with ENOSPC mid-build when other agents' builds fill the drive.
- `--only fmt,check` runs just those steps and posts nothing; `--no-post` runs
  everything and posts nothing. Neither can merge.
- `PR_VERIFY_IN=` (empty) runs the commands without `devenv shell --`, for a host without it.
