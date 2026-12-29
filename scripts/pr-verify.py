#!/usr/bin/env python3
"""`just pr-verify <n>`, `just pr-merge <n>` and `just pr-verify-full <n>`: run a pull request's checks here, and put the result on it.

    scripts/pr-verify.py <n>            run the fast checks (fmt, check, clippy, layout, lockfile, scripts), post them to the PR's head commit and comment
    scripts/pr-verify.py --full <n>     every step, the tests and rt-check too (before a release; `--full --merge` merges)
    scripts/pr-verify.py --merge <n>    the same, then, only if every step passed, squash-merge it
                                        (admin, pinned to the head commit) and cancel its GitHub CI runs
    --only fmt,check    run just those steps (nothing is posted, nothing merges): for trying a step
    --no-post           run everything, print the result, post nothing (and so never merge)
    --keep              keep the scratch worktree after a merge

What it does, for PR <n> (the first six steps are what `pr-merge` runs; the rest only with `--full`):

  1. Takes the PR's head commit: this worktree when its HEAD is that commit (it must be clean),
     otherwise a scratch worktree next to it (`../.pr-verify/pr-<n>`, kept for the next run's warm
     target/, removed after a merge). A fork's PR is refused: its code would run here.
  2. Runs, in the devenv shell, each step, whatever an earlier one did (CI does the same):
        fmt       the .rs files the PR touches are rustfmt-clean (the tree isn't: a file that was
                  already unformatted is reported, not red)
        check     cargo check --workspace --all-targets --locked
        clippy    cargo clippy on the packages `cargo rail plan` names, excluding dependencies.
                  A failed build or a finding in a file the PR touches is red.
        layout    scripts/layout-gate.py
        lockfile  scripts/lockfile-budget.py: Cargo.lock has no more outside packages than lockfile-budget.txt
        scripts   the gates' own tests
        tests     scripts/ci-tests.py: the fast set plus the affected packages (known failures are
                  reported, not red). A failure not on that list is run again on the PR's merge base:
                  if it fails there too it is not this PR's, so it is reported, not red; one that passes
                  there (or isn't there) is red. A test binary running over 10 minutes is killed and red.
        rt-check  scripts/rt-check.py
     A docs-only PR runs none of them and posts `local/docs`.
  3. Posts each step as a commit status on the head commit (`local/fmt` … `local/scripts`, pending when it
     starts), then `local/ci-pr`, which is green only when every step is. CI's first step reads it
     (scripts/local-gate.py) and ends the run.
  4. Posts one comment on the PR (found again by its marker and updated on every run): the table, the
     host, the commit, the packages, and each failing step's output in a collapsed block.

`cargo rail plan` has no recorded evidence in this repository, so it answers "the whole workspace" for
every diff. Then the affected packages are the changed ones and their dependents, read from
`cargo metadata`; the comment says which it used.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import shutil
import socket
import subprocess
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Iterable, Mapping

ROOT = Path(__file__).resolve().parent.parent
REPO = os.environ.get("FTS_REPO", "FastTrackStudios/studio")
BASE_BRANCH = "main"

MARKER = "<!-- pr-verify -->"
SUMMARY = "local/ci-pr"
COMMENT_LIMIT = 60_000  # GitHub refuses a comment over 65,536 characters
DESCRIPTION_LIMIT = 140  # the Statuses API's limit
MIN_FREE_GB = 50  # rust-build-efficiency: stop below this

# Steps in the order they run; the cargo-heavy ones can't say anything when `check` failed.
STEPS = ["fmt", "check", "clippy", "layout", "lockfile", "scripts", "tests", "rt-check"]  # `--full`: before a release
FAST_STEPS = ["fmt", "check", "clippy", "layout", "lockfile", "scripts"]  # what `just pr-merge` runs: the compile is the check
NEEDS_CHECK = {"clippy", "tests", "rt-check"}


def steps_to_run(is_docs: bool, only: list[str] | None, full: bool) -> list[str]:
    if is_docs:
        return ["docs"]
    return only or (STEPS if full else FAST_STEPS)

# A change to one of these can change every package: no narrowing by package.
GLOBAL_FILES = {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "rustfmt.toml", "clippy.toml"}

# Set in the environment, these replace the repository's flags and change every kache key.
FORBIDDEN_ENV = ("RUSTFLAGS", "CARGO_TARGET_DIR")

GIT_AUTH = ["-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential"]


# ---- pure: what the checks' outputs mean -------------------------------------------------------


def docs_only(files: list[str], mentioned: Callable[[str], bool]) -> bool:
    """Every changed file is Markdown, and no Rust source names it (a test may read it)."""
    if not files:
        return False
    for path in files:
        if not path.endswith(".md"):
            return False
        if not path.startswith(".changes/") and mentioned(path):
            return False
    return True


def rail_selection(plan: dict, work: str) -> tuple[str, list[str]]:
    """What `cargo rail plan --json` says `work` covers: ("packages", names), ("workspace", []) or ("none", [])."""
    item = plan.get("work", {}).get(work)
    if not item or item.get("state") == "skipped":
        return "none", []
    selection = item.get("scope", {}).get("selection", {})
    if selection.get("kind") == "packages":
        return "packages", sorted(p["name"] for p in selection.get("packages", []))
    return "workspace", []


@dataclass
class Affected:
    changed: list[str] = field(default_factory=list)  # packages that own a changed file
    dependents: list[str] = field(default_factory=list)  # the changed ones and everything that depends on them
    everything: bool = False  # a changed file can change every package


def affected_packages(metadata: dict, files: list[str]) -> Affected:
    """The workspace packages `files` belong to, and the ones that depend on them (what rail would say with evidence)."""
    root = Path(metadata["workspace_root"])
    members = set(metadata["workspace_members"])
    directory: dict[str, str] = {}  # relative directory -> package id
    names: dict[str, str] = {}
    for package in metadata["packages"]:
        if package["id"] in members:
            relative = str(Path(package["manifest_path"]).parent.relative_to(root))
            directory[relative] = package["id"]
            names[package["id"]] = package["name"]
    owners: set[str] = set()
    result = Affected()
    for path in files:
        if path in GLOBAL_FILES:
            result.everything = True
        best = ""
        for relative in directory:
            inside = relative == "." or path == relative or path.startswith(relative + "/")
            if inside and (not best or len(relative) > len(best)):
                best = relative
        if best and best != ".":
            owners.add(directory[best])
    reverse: dict[str, set[str]] = {}
    for node in metadata.get("resolve", {}).get("nodes", []):
        for dep in node.get("deps", []):
            reverse.setdefault(dep["pkg"], set()).add(node["id"])
    seen, todo = set(owners), list(owners)
    while todo:
        for user in reverse.get(todo.pop(), ()):
            if user in members and user not in seen:
                seen.add(user)
                todo.append(user)
    result.changed = sorted(names[i] for i in owners)
    result.dependents = sorted(names[i] for i in seen)
    return result


@dataclass
class FmtFile:
    path: str
    head_clean: bool
    base_clean: bool | None  # None: the file is new


def rustfmt_clean(source: str, rustfmt: str, edition: str, cwd: Path) -> bool:
    """Whether rustfmt would leave `source` as it is. Judged by what it prints: given a file on stdin,
    `rustfmt --check` prints the difference and still exits 0 (1.99.1), so its exit code says nothing."""
    done = subprocess.run([rustfmt, "--check", "--edition", edition], cwd=cwd, input=source, capture_output=True, text=True)
    return done.returncode == 0 and not done.stdout.strip()


def judge_fmt(files: list[FmtFile]) -> tuple[str, str, str]:
    """(state, description, detail): a changed file that was clean must stay clean; a new file must be clean."""
    newly = [f for f in files if not f.head_clean and f.base_clean is not False]
    debt = [f for f in files if not f.head_clean and f.base_clean is False]
    description = f"{len(files)} .rs file(s) touched, {len(newly)} newly unformatted, {len(debt)} already unformatted (not red)"
    detail = ""
    if newly:
        detail = "newly unformatted (run `cargo fmt` on them):\n" + "\n".join(f"  {f.path}" for f in newly)
    if debt:
        detail += ("\n" if detail else "") + "already unformatted at the base, not red:\n" + "\n".join(f"  {f.path}" for f in debt)
    return ("failure" if newly else "success"), description, detail


def judge_clippy(messages: list[dict], exit_code: int, changed: set[str], strict: bool = False) -> tuple[str, str, str]:
    """A failed compilation can hide later findings, even in an untouched crate."""
    mine, elsewhere = [], 0
    failed = []
    for message in messages:
        body = message.get("message", {})
        if body.get("level") == "error" and "could not compile" in body.get("message", ""):
            failed.append(body["message"])
            continue
        spans = [s for s in body.get("spans", []) if s.get("is_primary")]
        if body.get("level") not in ("warning", "error") or not spans:
            continue
        if strict or any(s.get("file_name") in changed for s in spans):
            mine.append(body.get("rendered") or body.get("message", ""))
        else:
            elsewhere += 1
    if failed or any(m.get("reason") == "build-finished" and m.get("success") is False for m in messages):
        return "failure", "Clippy could not finish compiling the selected packages", "\n".join(failed + mine)
    if mine:
        return "failure", f"{len(mine)} finding(s) in the files this PR touches, {elsewhere} elsewhere (not red)", "\n".join(mine)
    if exit_code != 0 and elsewhere == 0:
        return "failure", f"cargo clippy exited {exit_code} and named no finding", ""
    return "success", f"no findings in the files this PR touches, {elsewhere} elsewhere (not red)", ""


TEST_RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored")


def count_tests(lines: Iterable[str]) -> tuple[int, int, int]:
    """(passed, failed, ignored) summed over every `test result:` line of a cargo test log."""
    total = [0, 0, 0]
    for line in lines:
        if m := TEST_RESULT.match(line):
            for i in range(3):
                total[i] += int(m.group(i + 1))
    return total[0], total[1], total[2]


TEST_OUTCOME = re.compile(r"^test (.+?) \.\.\. (ok|FAILED|ignored)")


def test_outcomes(lines: Iterable[str]) -> dict[str, str]:
    """libtest's `test <path> ... ok|FAILED|ignored` lines of a log: path -> outcome."""
    return {m.group(1): m.group(2) for line in lines if (m := TEST_OUTCOME.match(line))}


def baseline_groups(unknown: list[dict]) -> tuple[list[tuple[str, dict[str, str]]], list[str]]:
    """What to run again on the base for the failures ci-tests called new (`{"name": "binary::path", "rerun": "-p crate --test file"}`).

    (the runs: cargo's arguments with {test path: full name} of each, the failures that cannot be run
    again for want of cargo's hint, which stay red)."""
    groups: dict[str, dict[str, str]] = {}
    unverifiable = []
    for failure in unknown:
        if not failure.get("rerun"):
            unverifiable.append(failure["name"])
            continue
        groups.setdefault(failure["rerun"], {})[failure["name"].split("::", 1)[1]] = failure["name"]
    return list(groups.items()), unverifiable


def judge_baseline(names: list[str], on_base: dict[str, str]) -> tuple[list[str], list[str]]:
    """(failing on the base too, the others) of the failures `names`; `on_base` is full name -> outcome there.

    One that passes on the base, or isn't there (the PR's own test), is the PR's: red."""
    return [n for n in names if on_base.get(n) == "FAILED"], [n for n in names if on_base.get(n) != "FAILED"]


def clip(text: str, limit: int = DESCRIPTION_LIMIT) -> str:
    return text if len(text) <= limit else text[: limit - 1] + "…"


def duration(seconds: float) -> str:
    seconds = int(round(seconds))
    return f"{seconds // 60}m{seconds % 60:02d}s" if seconds >= 60 else f"{seconds}s"


def runs_to_cancel(runs: list[dict], sha: str) -> list[int]:
    """The ids of the runs on `sha` that haven't finished."""
    return [r["id"] for r in runs if r.get("head_sha") == sha and r.get("status") != "completed"]


def can_merge(steps: list["Step"], posted_summary: bool) -> tuple[bool, str]:
    if not steps:
        return False, "not merging: no step ran"
    failed = [s.name for s in steps if s.state != "success"]
    if failed:
        return False, "not merging, these did not pass: " + ", ".join(failed)
    if not posted_summary:
        return False, f"not merging: {SUMMARY} was not posted, so the PR would carry no evidence"
    return True, ""


# ---- the result, and what the PR shows of it ---------------------------------------------------


@dataclass
class Step:
    name: str
    state: str = "pending"  # pending, success, failure or error (the commit status states)
    description: str = ""
    seconds: float = 0.0
    output: str = ""  # shown in the comment when the step is red

    @property
    def context(self) -> str:
        return f"local/{self.name}"


@dataclass
class Run:
    pr: int
    sha: str
    base: str
    host: str
    mode: str  # "verify" or "merge"
    steps: list[Step] = field(default_factory=list)
    note: str = ""  # which packages, and why
    started: float = field(default_factory=time.time)
    finished: float | None = None
    merged: str = ""  # how the merge ended, once it has
    notes: list[str] = field(default_factory=list)

    @property
    def green(self) -> bool:
        return bool(self.steps) and all(s.state == "success" for s in self.steps)

    @property
    def done(self) -> bool:
        return all(s.state != "pending" for s in self.steps)


def failure_excerpt(lines: list[str], first: int = 150, last: int = 25) -> str:
    """What to show of a red step's output: from cargo's first `error` line on, then the end. Progress lines hide the cause."""
    start = next((i for i, line in enumerate(lines) if line.startswith("error")), None)
    if start is None or start + first + last >= len(lines):
        return "\n".join(lines[max(0, start - 1) :] if start is not None else lines)
    return "\n".join([*lines[max(0, start - 1) : start + first], f"… ({len(lines) - start - first - last} lines left out)", *lines[-last:]])


def fence(text: str) -> str:
    ticks = "```"
    while ticks in text:
        ticks += "`"
    return f"{ticks}\n{text.rstrip()}\n{ticks}"


def tail(text: str, limit: int) -> str:
    if len(text) <= limit:
        return text
    cut = text[-limit:]
    return "… (earlier output left out, the full log is on the host)\n" + cut[cut.find("\n") + 1 :]


def render_comment(run: Run) -> str:
    verdict = "running" if not run.done else ("passed" if run.green else "failed")
    icon = {"running": "⏳", "passed": "✅", "failed": "❌"}[verdict]
    lines = [MARKER, f"### {icon} Local checks {verdict}", "", "| Step | Result | Time | Detail |", "|---|---|---|---|"]
    mark = {"success": "✅ pass", "failure": "❌ fail", "error": "❌ not run", "pending": "⏳ running"}
    for s in run.steps:
        lines.append(f"| `{s.context}` | {mark[s.state]} | {duration(s.seconds) if s.state != 'pending' else ''} | {s.description.replace('|', '/')} |")
    elapsed = (run.finished or time.time()) - run.started
    lines += [
        "",
        f"**Host** `{run.host}` ({platform.system().lower()}/{platform.machine()}) · **Commit** `{run.sha[:10]}` (base `{run.base[:10]}`) · "
        f"**Total** {duration(elapsed)} · `just {'pr-merge' if run.mode == 'merge' else 'pr-verify'} {run.pr}`",
    ]
    if run.note:
        lines += ["", run.note]
    lines += [f"\n{n}" for n in run.notes]
    if run.merged:
        lines += ["", f"**{run.merged}**"]
    failing = [s for s in run.steps if s.state in ("failure", "error") and s.output.strip()]
    if failing:
        budget = max(2_000, (COMMENT_LIMIT - 4_000 - sum(len(l) for l in lines)) // len(failing))
        for s in failing:
            lines += ["", f"<details><summary><code>{s.context}</code>: the output</summary>", "", fence(tail(s.output, budget)), "", "</details>"]
    text = "\n".join(lines) + "\n"
    return text if len(text) <= COMMENT_LIMIT else text[:COMMENT_LIMIT] + "\n"


def summary_status(run: Run) -> tuple[str, str]:
    if not run.done:
        return "pending", clip(f"running on {run.host}")
    elapsed = duration((run.finished or time.time()) - run.started)
    if run.green:
        return "success", clip(f"{len(run.steps)}/{len(run.steps)} steps passed in {elapsed} on {run.host}")
    bad = [s.name for s in run.steps if s.state != "success"]
    return "failure", clip(f"failed: {', '.join(bad)} ({elapsed}, {run.host})")


# ---- GitHub ------------------------------------------------------------------------------------


class GhError(RuntimeError):
    pass


class Github:
    def __init__(self, repo: str = REPO, runner: Callable = subprocess.run) -> None:
        self.repo = repo
        self.runner = runner

    def gh(self, args: list[str], body: dict | None = None) -> str:
        done = self.runner(
            ["gh", *args],
            input=json.dumps(body) if body is not None else None,
            capture_output=True,
            text=True,
        )
        if done.returncode != 0:
            raise GhError(f"gh {' '.join(args[:3])}: {(done.stderr or done.stdout).strip()[:400]}")
        return done.stdout

    def pr(self, n: int) -> dict:
        fields = "number,state,isDraft,headRefOid,headRefName,baseRefName,title,isCrossRepository,mergeable"
        return json.loads(self.gh(["pr", "view", str(n), "-R", self.repo, "--json", fields]))

    def post_status(self, sha: str, context: str, state: str, description: str, url: str = "") -> None:
        body = {"state": state, "context": context, "description": clip(description)}
        if url:
            body["target_url"] = url
        self.gh(["api", "-X", "POST", f"repos/{self.repo}/statuses/{sha}", "--input", "-"], body)

    def find_comment(self, n: int) -> tuple[int, str] | None:
        """The newest PR comment carrying our marker: (id, url)."""
        jq = f'.[] | select(.body | contains("{MARKER}")) | [.id, .html_url] | @tsv'
        rows = self.gh(["api", "--paginate", f"repos/{self.repo}/issues/{n}/comments", "--jq", jq]).strip().splitlines()
        if not rows:
            return None
        ident, url = rows[-1].split("\t")
        return int(ident), url

    def upsert_comment(self, n: int, body: str, known: tuple[int, str] | None) -> tuple[int, str]:
        if known:
            try:
                self.gh(["api", "-X", "PATCH", f"repos/{self.repo}/issues/comments/{known[0]}", "--input", "-"], {"body": body})
                return known
            except GhError:
                pass  # someone else's comment, or gone: make our own
        made = json.loads(self.gh(["api", "-X", "POST", f"repos/{self.repo}/issues/{n}/comments", "--input", "-"], {"body": body}))
        return made["id"], made["html_url"]

    def merge(self, n: int, sha: str) -> None:
        self.gh(["pr", "merge", str(n), "-R", self.repo, "--squash", "--admin", "--match-head-commit", sha])

    def cancel_runs(self, sha: str) -> list[int]:
        listing = json.loads(self.gh(["api", f"repos/{self.repo}/actions/runs?head_sha={sha}&per_page=100"]))
        ids = runs_to_cancel(listing.get("workflow_runs", []), sha)
        for ident in ids:
            try:
                self.gh(["run", "cancel", str(ident), "-R", self.repo])
            except GhError as error:  # finished between the list and the cancel
                print(f"  {error}")
        return ids


# ---- the checkout and the commands -------------------------------------------------------------


def git(*args: str, cwd: Path = ROOT, check: bool = True) -> str:
    done = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
    if check and done.returncode != 0:
        raise RuntimeError(f"git {' '.join(args[:3])}: {done.stderr.strip()[:400]}")
    return done.stdout


def fetch(*refs: str) -> None:
    done = subprocess.run(["git", *GIT_AUTH, "fetch", "--quiet", "origin", *refs], cwd=ROOT, capture_output=True, text=True)
    if done.returncode != 0:
        raise RuntimeError(f"git fetch {' '.join(refs)}: {done.stderr.strip()[:400]}")


def prepare_checkout(n: int, sha: str) -> tuple[Path, bool]:
    """(the directory holding `sha`, whether it is a scratch worktree of ours)."""
    fetch(f"refs/pull/{n}/head", BASE_BRANCH)
    if git("rev-parse", "HEAD").strip() == sha:
        if git("status", "--porcelain").strip():
            raise RuntimeError("this worktree is at the PR's head but is dirty: commit or stash its changes first")
        return ROOT, False
    scratch = ROOT.parent / ".pr-verify" / f"pr-{n}"
    if scratch.exists():
        if git("status", "--porcelain", cwd=scratch).strip():
            raise RuntimeError(f"{scratch} has uncommitted changes: look at it, then remove it")
        git("checkout", "--quiet", "--detach", sha, cwd=scratch)
    else:
        scratch.parent.mkdir(parents=True, exist_ok=True)
        git("worktree", "add", "--quiet", "--detach", str(scratch), sha)
    return scratch, True


def shell_prefix() -> list[str]:
    """The devenv shell, as CI's `IN`; none when this host has no devenv."""
    override = os.environ.get("PR_VERIFY_IN")
    if override is not None:
        return override.split()
    return ["devenv", "shell", "--"] if shutil.which("devenv") else []


def stream(argv: list[str], cwd: Path, log: Path, on_line: Callable[[str], None] | None = None) -> int:
    log.parent.mkdir(parents=True, exist_ok=True)
    print("+", " ".join(argv), flush=True)
    with open(log, "w") as out, subprocess.Popen(
        argv, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace"
    ) as process:
        assert process.stdout is not None
        for line in process.stdout:
            out.write(line)
            if on_line:
                on_line(line.rstrip("\n"))
            else:
                sys.stdout.write(line)
        return process.wait()


class Checks:
    """The steps, run in one checkout."""

    def __init__(self, work: Path, run: Run, logs: Path, changed: list[str], strict_clippy: bool = False, keep: bool = False) -> None:
        self.work, self.run, self.logs, self.changed, self.strict_clippy, self.keep = work, run, logs, changed, strict_clippy, keep
        self.prefix = shell_prefix()
        self.rail: dict | None = None
        self.metadata: dict | None = None
        self.affected: Affected | None = None

    # -- what is affected

    def spec(self, name: str) -> str:
        """`name` as cargo takes it unambiguously: `name@version` for a workspace
        member (a member called `time` beside crates.io's `time` is otherwise
        refused as ambiguous), the name as it is for anything else."""
        metadata = self.cargo_metadata()
        members = set(metadata.get("workspace_members", []))
        for package in metadata.get("packages", []):
            if package.get("name") == name and package.get("id") in members:
                return f"{name}@{package['version']}"
        return name

    def cargo_metadata(self) -> dict:
        if self.metadata is not None:
            return self.metadata
        error = ""
        for extra in (["--offline"], []):
            done = subprocess.run(
                [*self.prefix, "cargo", "metadata", "--format-version", "1", "--locked", *extra],
                cwd=self.work, capture_output=True, text=True,
            )
            if done.returncode == 0:
                metadata: dict = json.loads(done.stdout)
                self.metadata = metadata
                return metadata
            error = done.stderr.strip()[-300:]
        raise RuntimeError("cargo metadata failed: " + error)

    def plan(self) -> dict | None:
        if self.rail is None:
            base = git("merge-base", f"origin/{BASE_BRANCH}", self.run.sha, cwd=self.work).strip()
            done = subprocess.run(
                [*self.prefix, "cargo", "rail", "plan", "--since", base, "--json"], cwd=self.work, capture_output=True, text=True
            )
            try:
                self.rail = json.loads(done.stdout)
            except ValueError:
                self.rail = {}
        return self.rail or None

    def scope(self, work: str) -> tuple[str, list[str], str]:
        """(kind, packages, why) for `cargo.test` or `cargo.clippy`: rail's answer, else the one from cargo metadata."""
        plan = self.plan()
        kind, names = rail_selection(plan, work) if plan else ("workspace", [])
        if kind == "packages":
            return "packages", names, "cargo rail plan narrowed it"
        if kind == "none":
            return "none", [], "cargo rail plan: nothing to run"
        if self.affected is None:
            self.affected = affected_packages(self.cargo_metadata(), self.changed)
        a = self.affected
        why = "cargo rail plan answers the whole workspace (no recorded evidence)" if plan else "cargo rail plan gave no plan"
        if a.everything:
            return "workspace", [], f"{why}; a global file changed"
        want = a.dependents if work == "cargo.test" else a.changed
        return ("packages" if want else "none"), want, f"{why}; the changed packages{' and their dependents' if work == 'cargo.test' else ''} from cargo metadata"

    # -- the steps

    def timed(self, name: str, body: Callable[[Step], None]) -> Step:
        step = Step(name)
        begun = time.time()
        try:
            body(step)
        except Exception as error:  # a step that can't run is red, not a crash of the whole run
            step.state, step.description, step.output = "error", clip(f"could not run: {error}", 100), str(error)
        step.seconds = time.time() - begun
        return step

    def command(self, step: Step, argv: list[str], log_name: str, describe: Callable[[int, list[str]], str] | None = None) -> list[str]:
        lines: list[str] = []
        code = stream([*self.prefix, *argv], self.work, self.logs / f"{log_name}.log", lambda l: (lines.append(l), print(l))[0])
        step.state = "success" if code == 0 else "failure"
        step.description = describe(code, lines) if describe else ("passed" if code == 0 else f"exited {code}")
        if code != 0:
            step.output = failure_excerpt(lines)
        return lines

    def fmt(self, step: Step) -> None:
        rustfmt = "rustfmt"
        if self.prefix:
            found = subprocess.run([*self.prefix, "sh", "-c", "command -v rustfmt"], cwd=self.work, capture_output=True, text=True)
            rustfmt = found.stdout.strip().splitlines()[-1] if found.returncode == 0 and found.stdout.strip() else rustfmt
        edition = re.search(r'^edition\s*=\s*"(\d+)"', (self.work / "Cargo.toml").read_text(), re.M)
        base = git("merge-base", f"origin/{BASE_BRANCH}", self.run.sha, cwd=self.work).strip()

        def clean(source: str) -> bool:
            return rustfmt_clean(source, rustfmt, edition.group(1) if edition else "2024", self.work)

        files = []
        for path in (p for p in self.changed if p.endswith(".rs") and (self.work / p).is_file()):
            head = (self.work / path).read_text(errors="replace")
            if clean(head):
                files.append(FmtFile(path, True, True))
                continue
            at_base = subprocess.run(["git", "show", f"{base}:{path}"], cwd=self.work, capture_output=True, text=True, errors="replace")
            files.append(FmtFile(path, False, clean(at_base.stdout) if at_base.returncode == 0 else None))
        step.state, step.description, step.output = judge_fmt(files)
        print(step.description)

    def check(self, step: Step) -> None:
        self.command(step, ["cargo", "check", "--workspace", "--all-targets", "--locked"], "check")

    def clippy(self, step: Step) -> None:
        kind, names, why = self.scope("cargo.clippy")
        if kind == "none":
            step.state, step.description = "success", "no Rust package touched"
            return
        selection = ["--workspace"] if kind == "workspace" else [arg for n in names for arg in ("-p", self.spec(n))]
        self.run.note += f"\n**Clippy** ran on {'the whole workspace' if kind == 'workspace' else f'{len(names)} package(s)'} ({why}), excluding dependencies. Failed builds and findings in changed files are red."
        argv = [*self.prefix, "cargo", "clippy", *selection, "--all-targets", "--locked", "--message-format=json", "--", "--no-deps", "-D", "warnings"]
        messages: list[dict] = []
        log = self.logs / "clippy.log"
        log.parent.mkdir(parents=True, exist_ok=True)
        print("+", " ".join(argv), flush=True)
        with open(log, "w") as out, subprocess.Popen(argv, cwd=self.work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace") as p:
            assert p.stdout is not None
            for line in p.stdout:
                try:
                    message = json.loads(line)
                except ValueError:
                    out.write(line)
                    sys.stdout.write(line)
                    # Cargo writes this summary on stderr outside its JSON stream.
                    if line.startswith("error: could not compile "):
                        messages.append({"message": {"level": "error", "message": line.strip()}})
                    continue
                if message.get("reason") == "build-finished":
                    messages.append(message)
                if message.get("reason") == "compiler-message":
                    messages.append(message)
                    rendered = message.get("message", {}).get("rendered") or ""
                    out.write(rendered)
            code = p.wait()
        step.state, step.description, step.output = judge_clippy(messages, code, set(self.changed), self.strict_clippy)
        step.description = clip(f"{len(names) if kind == 'packages' else 'every'} package(s): " + step.description)
        if not step.output and step.state == "failure":
            step.output = log.read_text()[-20_000:]

    def layout(self, step: Step) -> None:
        self.command(step, ["python3", "-I", "scripts/layout-gate.py"], "layout")

    def lockfile(self, step: Step) -> None:
        self.command(step, ["python3", "-I", "scripts/lockfile-budget.py"], "lockfile")

    def tests(self, step: Step) -> None:
        kind, names, why = self.scope("cargo.test")
        extra = [] if kind != "packages" else names
        failures = self.logs / "tests-failures.json"
        failures.unlink(missing_ok=True)
        argv = ["python3", "-I", "scripts/ci-tests.py", "--fast", "--failures-json", str(failures)] + (["--also", ",".join(extra)] if extra else [])

        def describe(code: int, lines: list[str]) -> str:
            passed, failed, ignored = count_tests(lines)
            verdict = next((l for l in lines if l.startswith("ci-tests:")), "")
            ending = f"; {verdict}" if failed else (f"; exited {code}" if code else "")
            return f"{passed} passed, {failed} failed, {ignored} ignored; fast set + {len(extra)} package(s)" + ending

        lines = self.command(step, argv, "tests", describe)
        self.run.note += f"\n**Tests** ran the fast set plus {len(extra)} affected package(s) ({why}): " + (", ".join(f"`{n}`" for n in extra) or "none")
        if step.state == "failure":
            self.against_base(step, failures, count_tests(lines))

    def base_checkout(self) -> Path:
        """The merge base, in a worktree of its own next to the PR's (its `target/` is the cost, so it goes after a run)."""
        tree = self.work.parent / ".pr-verify" / f"base-{self.run.base[:10]}"
        if tree.exists():
            git("checkout", "--quiet", "--detach", self.run.base, cwd=tree)
        else:
            tree.parent.mkdir(parents=True, exist_ok=True)
            git("worktree", "add", "--quiet", "--detach", str(tree), self.run.base, cwd=self.work)
        return tree

    def against_base(self, step: Step, failures: Path, counts: tuple[int, int, int]) -> None:
        """Failures that are new to ci-tests but fail on the PR's merge base too are not the PR's: report them, don't block.

        Only named tests are run again. A binary that crashed, hung or did not compile, or a test cargo gave no
        way to run again, stays red. A test that passes on the base, or doesn't exist there, is the PR's: red."""
        try:
            data = json.loads(failures.read_text())
        except (OSError, ValueError):
            return
        if not data["unknown"] or data["crashed"] or data["timed_out"] or data["compile_errors"]:
            return
        groups, unverifiable = baseline_groups(data["unknown"])
        names = [f["name"] for f in data["unknown"]]
        short = short_of_disk(shutil.disk_usage(build_disk(self.work)).free / 1e9, ignore=bool(os.environ.get("PR_VERIFY_IGNORE_DISK")))
        if unverifiable or short:
            step.output = f"Not run again on the base ({short or 'no way to run ' + ', '.join(unverifiable)}).\n\n" + step.output
            return
        base = self.run.base[:10]
        print(f"== {len(names)} failing test(s) are new to the list: running them on the merge base {base}", flush=True)
        tree = self.base_checkout()
        on_base: dict[str, str] = {}
        try:
            for i, (args, tests) in enumerate(groups):
                lines: list[str] = []
                argv = [*self.prefix, "python3", "-I", str(self.work / "scripts" / "ci-tests.py"), "--rerun", args, "--in", str(tree), "--", *tests]
                stream(argv, self.work, self.logs / f"tests-on-base-{i}.log", lambda l: (lines.append(l), print(l))[0])
                for path, outcome in test_outcomes(lines).items():
                    if path in tests:
                        on_base[tests[path]] = outcome
        finally:
            if not self.keep:
                subprocess.run(["git", "worktree", "remove", "--force", str(tree)], cwd=self.work, capture_output=True)
        also, new = judge_baseline(names, on_base)
        passed, failed, _ = counts
        if new:
            step.description = clip(f"{passed} passed, {failed} failed: {len(new)} new, {len(also)} also fail on main @{base}")
            step.output = f"These fail here and pass on the merge base {base} (or are not there), so they are this PR's:\n" + "\n".join(f"  {n}" for n in new) + "\n\n" + step.output
        else:
            step.state = "success"
            step.description = clip(f"{passed} passed; {failed} failed, all also failing on main @{base}: not this PR's, not red")
            step.output = ""
        if also:
            self.run.note += f"\n**Tests failing on the merge base `{base}` too** (run again there; reported, not red): " + ", ".join(f"`{n}`" for n in also)

    def rt_check(self, step: Step) -> None:
        self.command(step, ["python3", "-I", "scripts/rt-check.py"], "rt-check")

    def scripts(self, step: Step) -> None:
        self.command(step, ["python3", "-I", "-m", "unittest", "discover", "scripts", "-p", "test_*.py"], "scripts")

    def body(self, name: str) -> Callable[[Step], None]:
        return {"fmt": self.fmt, "check": self.check, "clippy": self.clippy, "layout": self.layout, "lockfile": self.lockfile,
                "scripts": self.scripts, "tests": self.tests, "rt-check": self.rt_check}[name]


# ---- the run -----------------------------------------------------------------------------------


def host_name() -> str:
    return socket.gethostname().split(".")[0].lower()


def bad_environment(env: Mapping[str, str]) -> list[str]:
    """The variables that change every kache key. The devenv shell sets RUSTC_WRAPPER to kache itself: that one is fine."""
    bad = [name for name in FORBIDDEN_ENV if env.get(name)]
    wrapper = env.get("RUSTC_WRAPPER")
    if wrapper and Path(wrapper).name != "kache":
        bad.append("RUSTC_WRAPPER")
    return bad


def refuse_environment() -> None:
    if bad := bad_environment(os.environ):
        raise SystemExit(f"pr-verify: {', '.join(bad)} is set: it changes every kache key. Unset it (AGENTS.md).")


def build_disk(work: Path) -> Path:
    """The directory whose disk the build fills: `target/` where it really lives (it may be a symlink to a bigger disk)."""
    target = work / "target"
    return target.resolve() if target.exists() else work


def refuse_full_disk(path: Path) -> None:
    free = shutil.disk_usage(path).free / 1e9
    if free < MIN_FREE_GB and not os.environ.get("PR_VERIFY_IGNORE_DISK"):
        raise SystemExit(f"pr-verify: only {free:.0f} GB free on {path}: below {MIN_FREE_GB} GB (PR_VERIFY_IGNORE_DISK=1 to go on)")


STEP_FLOOR_GB = 20  # before each step: lower than the start's 50, a run already begun needs room to finish


def short_of_disk(free_gb: float, floor: float = STEP_FLOOR_GB, ignore: bool = False) -> str:
    """Why a step may not start for want of disk; empty when it may. Other agents' builds fill the drive mid-run."""
    if ignore or free_gb >= floor:
        return ""
    return f"not run: only {free_gb:.0f} GB free on the build disk (below {floor} GB)"


class Poster:
    """Statuses and the comment; does nothing when told not to."""

    def __init__(self, gh: Github | None, run: Run) -> None:
        self.gh, self.run = gh, run
        self.comment: tuple[int, str] | None = None
        self.url = ""
        self.failures: list[str] = []

    def comment_now(self) -> None:
        if not self.gh:
            return
        try:
            self.comment = self.gh.upsert_comment(self.run.pr, render_comment(self.run), self.comment or self.gh.find_comment(self.run.pr))
            self.url = self.comment[1]
        except GhError as error:
            self.failures.append(str(error))
            print(f"  could not post the comment: {error}")

    def status(self, context: str, state: str, description: str) -> bool:
        if not self.gh:
            return True
        try:
            self.gh.post_status(self.run.sha, context, state, description, self.url)
            return True
        except GhError as error:
            self.failures.append(str(error))
            print(f"  could not post {context}: {error}")
            return False


def step_status(step: Step, host: str) -> str:
    return f"{step.description} ({duration(step.seconds)}, {host})" if step.state != "pending" else f"running on {host}"


def run_checks(n: int, merge: bool, only: list[str] | None, post: bool, keep: bool, strict_clippy: bool, full: bool = False) -> int:
    refuse_environment()
    os.environ.setdefault("CARGO_INCREMENTAL", "0")  # the devenv shell sets it; a host without devenv gets it here
    gh = Github()
    pr = gh.pr(n)
    if pr["state"] != "OPEN":
        raise SystemExit(f"pr-verify: PR #{n} is {pr['state']}")
    if pr["isCrossRepository"]:
        raise SystemExit(f"pr-verify: PR #{n} is from a fork: its code would run on this machine")
    if pr["baseRefName"] != BASE_BRANCH:
        raise SystemExit(f"pr-verify: PR #{n} is into {pr['baseRefName']}, not {BASE_BRANCH}")
    if merge and pr["isDraft"]:
        raise SystemExit(f"pr-verify: PR #{n} is a draft: mark it ready first")
    sha = pr["headRefOid"]
    work, scratch = prepare_checkout(n, sha)
    refuse_full_disk(build_disk(work))
    logs = work.parent / ".pr-verify" / "logs" / f"pr-{n}-{sha[:8]}" if scratch else work / "target" / "tmp" / "pr-verify" / f"pr-{n}-{sha[:8]}"
    base = git("merge-base", f"origin/{BASE_BRANCH}", sha, cwd=work).strip()
    changed = [l.split("\t", 1)[1] for l in git("diff", "--name-status", "--no-renames", base, sha, cwd=work).splitlines() if "\t" in l]

    run = Run(pr=n, sha=sha, base=base, host=host_name(), mode="merge" if merge else "verify")
    print(f"pr-verify: PR #{n} {pr['title']!r} at {sha[:10]} on {run.host}, {len(changed)} file(s) changed; logs in {logs}")

    def mentioned(path: str) -> bool:
        return subprocess.run(["git", "grep", "-q", "-F", path, "--", "*.rs"], cwd=work, capture_output=True).returncode == 0

    is_docs = docs_only(changed, mentioned)
    names = steps_to_run(is_docs, only, full)
    run.steps = [Step(name) for name in names]
    if not full and not is_docs and not only:
        run.note = "Fast checks: fmt, check, clippy and layout. Tests and rt-check are not run here; `just pr-verify-full` runs them before a release."
    poster = Poster(gh if post and not only else None, run)
    if not poster.gh:
        print("pr-verify: posting nothing" + (" (--only)" if only else ""))
    poster.comment_now()
    if poster.gh:
        poster.status(SUMMARY, "pending", f"running on {run.host}")

    checks = Checks(work, run, logs, changed, strict_clippy, keep)
    try:
        for step in run.steps:
            poster.status(step.context, "pending", f"running on {run.host}")
            if step.name == "docs":
                step.state, step.description = "success", f"docs only ({len(changed)} Markdown file(s)): no cargo work"
            elif step.name in NEEDS_CHECK and any(s.name == "check" and s.state != "success" for s in run.steps):
                step.state, step.description = "error", "not run: cargo check failed"
            elif why := short_of_disk(shutil.disk_usage(build_disk(work)).free / 1e9, ignore=bool(os.environ.get("PR_VERIFY_IGNORE_DISK"))):
                step.state, step.description = "error", why
            else:
                done = checks.timed(step.name, checks.body(step.name))
                step.state, step.description, step.seconds, step.output = done.state, done.description, done.seconds, done.output
            print(f"== {step.context}: {step.state}: {step.description}", flush=True)
            poster.status(step.context, step.state, step_status(step, run.host))
        if is_docs:
            run.note = "Only Markdown changed, and no Rust source names those files: no cargo work."
        run.finished = time.time()
        state, text = summary_status(run)
        poster.status(SUMMARY, state, text)
    except KeyboardInterrupt:
        for step in run.steps:
            if step.state == "pending":
                step.state, step.description = "error", "interrupted"
                poster.status(step.context, "error", "interrupted")
        poster.status(SUMMARY, "error", "interrupted")
        raise
    finally:
        poster.comment_now()

    print("\n" + "\n".join(f"{s.context:<18}{s.state:<9}{duration(s.seconds):>8}  {s.description}" for s in run.steps))
    if not merge:
        return 0 if run.green else 1

    ok, why = can_merge(run.steps, poster.gh is not None and not poster.failures)
    if not ok:
        print(f"pr-verify: {why}")
        return 1
    try:
        gh.merge(n, sha)
    except GhError as error:
        run.merged = f"Not merged: {error}"
        poster.comment_now()
        print(f"pr-verify: {error}")
        return 1
    cancelled = gh.cancel_runs(sha)
    run.merged = f"Merged (squash, admin, pinned to {sha[:10]}); cancelled {len(cancelled)} GitHub CI run(s)."
    poster.comment_now()
    print(f"pr-verify: PR #{n} merged; cancelled {len(cancelled)} run(s)")
    if scratch and not keep:
        subprocess.run(["git", "worktree", "remove", "--force", str(work)], cwd=ROOT, capture_output=True)
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="pr-verify", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("pr", type=int)
    parser.add_argument("--merge", action="store_true")
    parser.add_argument("--only", help="comma-separated steps (" + ", ".join(STEPS) + "): nothing is posted")
    parser.add_argument("--no-post", action="store_true")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--full", action="store_true", help="every step, tests and rt-check included (`just pr-verify-full`): before a release")
    parser.add_argument("--strict-clippy", action="store_true", help="red for any clippy finding, not only those in touched files")
    args = parser.parse_args(argv[1:])
    only = args.only.split(",") if args.only else None
    if only and (bad := [s for s in only if s not in STEPS]):
        parser.error(f"unknown step(s): {', '.join(bad)}")
    if args.merge and (only or args.no_post):
        parser.error("--merge needs every step and the posting")
    return run_checks(args.pr, args.merge, only, not args.no_post, args.keep, args.strict_clippy, args.full)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
