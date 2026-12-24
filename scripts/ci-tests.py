#!/usr/bin/env python3
"""`cargo test`, with the failures we know named, so a new one is red.

    scripts/ci-tests.py --fast         the fast set: what a pull request runs
    scripts/ci-tests.py --fast --also a,b   the fast set and packages a and b (`just pr-verify`: the affected ones)
    scripts/ci-tests.py --workspace    every test of every package: what main runs
    scripts/ci-tests.py --from LOG     judge a saved `cargo test` log (the tests use this)
    --failures-json FILE               also write what failed, for `just pr-verify`'s re-run on the base
    --binary-timeout SECONDS           how long one test binary may run (default 600, or $CI_TEST_BINARY_TIMEOUT)
    scripts/ci-tests.py --rerun 'ARGS' [--in DIR] -- NAME...   run those tests alone (`pr-verify` runs them on the
                                       PR's base, with ARGS cargo's own `-p crate --test file`); prints cargo's lines

Every test still runs. A test that fails is looked up in scripts/known-failures.txt:
named there, it is reported and doesn't fail the run; anywhere else (or a test
binary that crashes, or a compile error), the run is red. A known failure that
passes now is reported too, so the list shrinks: delete its line.

A test binary that runs longer than the time limit (a hang: a test waiting for something that
never comes) is killed, named, and red; the run goes on with the next binary. The tests of it
that had been running over 60 seconds are listed, so the hang can be found.

`--workspace` runs what `cargo test --workspace` runs, in three steps: the
libraries', binaries' and integration tests' tests; the examples built (what
`cargo test` does with them); and the doc-tests, of only the packages whose
sources hold one (`doc_test_packages`). `cargo test` runs rustdoc on every
library one after another, and about 500 of the 556 have no doc-test: that
pass was most of the run's last hour.

A test is named `<binary>::<test>`: the binary is the test binary's file name
without its hash (a package's unit tests are the crate's name, `studio_mcp`;
an integration test is its file's, `lighting`), the test is libtest's path.
"""

from __future__ import annotations

import json
import os
import re
import shlex
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KNOWN = ROOT / "scripts" / "known-failures.txt"

# What a pull request tests: the packages whose tests are quick and whose
# crates the pull request's usual edits land in (the launcher's model and
# screens, Ignition's engine, library and link, and Studio's MCP server).
# `--workspace` on main covers the rest.
FAST_SET = [
    "launcher-model",
    "launcher-view",
    "ignition-engine",
    "ignition-library",
    "ignition-link",
    "studio-mcp",
]

RUNNING = re.compile(r"^\s+Running (?:unittests )?\S+ \((?:[^)]*/)?([^/)]+)\)\s*$")
DOC_TESTS = re.compile(r"^\s+Doc-tests (\S+)")
FAILED = re.compile(r"^test (.+) \.\.\. FAILED\s*$")
BINARY_FAILED = re.compile(r"^error: test failed, to rerun pass `([^`]*)`")
COMPILE_ERROR = re.compile(r"^error: could not compile")
FINISHED = re.compile(r"^test result: ")
# A test with nothing to run on here passes, and says so on its program's own stderr (not
# `eprintln!`, which libtest keeps): `skipped: <test>: <why>`, maybe after a `test … ...` being printed.
SKIPPED = re.compile(r"^(?:test .* \.\.\. )?skipped: (\S+::\S+): (.+)$")
LONG_RUNNING = re.compile(r"^test (.+) has been running for over \d+ seconds")
TEST_DONE = re.compile(r"^test (.+?) \.\.\. (?:ok|FAILED|ignored)")
TIMED_OUT = re.compile(r"^ci-tests: TIMED OUT (\S+) after (\d+)s")

# One test binary's time limit. The slowest binaries of the workspace take about 90 seconds.
BINARY_TIMEOUT = 600

# Binaries that need longer than the limit and aren't stuck. studio_engine's 513
# tests ran past 600 s on main run 50673369509 with renders still finishing; its
# allocation sweep over every built-in alone took 643 s at idle priority
# (2026-12-20, battleship). The job's own limit is 120 minutes.
SLOW_BINARIES = {"studio_engine": 2400}


def binary_stem(deps_file: str) -> str:
    return deps_file.rsplit("-", 1)[0]


def started_binary(line: str) -> str | None:
    """The name `<binary>` of the test binary a `Running …` or `Doc-tests …` line starts, else none."""
    if m := RUNNING.match(line):
        return binary_stem(m.group(1))
    if m := DOC_TESTS.match(line):
        return f"doc-{m.group(1)}"
    return None


# The platform names a known failure's line may start with (`macos: <test>`):
# such a line counts only on that platform, and isn't reported as passing
# anywhere else. A line without one counts everywhere.
PLATFORMS = {"darwin": "macos", "linux": "linux", "win32": "windows"}


def read_known(path: Path, platform: str = sys.platform) -> set[str]:
    if not path.exists():
        return set()
    here = PLATFORMS.get(platform, platform)
    known = set()
    for line in path.read_text().splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        only, colon, rest = line.partition(": ")
        if colon and only in PLATFORMS.values():
            if only != here:
                continue
            line = rest.strip()
        known.add(line)
    return known


class Verdict:
    def __init__(self) -> None:
        self.failed: list[str] = []  # `<binary>::<test>`
        self.crashed: list[str] = []  # a binary that failed and named no test
        self.compile_errors = 0
        self.ran: set[str] = set()  # binaries that ran
        self.timed_out: list[tuple[str, int]] = []  # (binary, seconds): killed for running too long
        self.unfinished: dict[str, list[str]] = {}  # binary -> its tests that ran over 60 s and never finished
        self.skipped: list[str] = []  # `<binary>::<test>: <why>`: passed, having tested nothing here
        self.rerun: dict[str, str] = {}  # binary -> cargo's own arguments to run it again (`-p crate --test file`)

    def feed(self, lines) -> None:
        binary = ""
        failed_in_binary = 0
        for line in lines:
            if name := started_binary(line):
                binary, failed_in_binary = name, 0
                self.ran.add(binary)
            elif m := FAILED.match(line):
                self.failed.append(f"{binary}::{m.group(1)}")
                failed_in_binary += 1
            elif m := BINARY_FAILED.match(line):
                if failed_in_binary == 0 and binary:
                    self.crashed.append(binary)
                if binary:
                    self.rerun[binary] = m.group(1)
            elif COMPILE_ERROR.match(line):
                self.compile_errors += 1
            elif m := SKIPPED.match(line):
                self.skipped.append(f"{binary}::{m.group(1)}: {m.group(2)}")
            elif m := TIMED_OUT.match(line):
                self.timed_out.append((m.group(1), int(m.group(2))))
            elif m := LONG_RUNNING.match(line):
                self.unfinished.setdefault(binary, []).append(m.group(1))
            if m := TEST_DONE.match(line):
                if m.group(1) in self.unfinished.get(binary, []):
                    self.unfinished[binary].remove(m.group(1))


def judge(verdict: Verdict, known: set[str], exit_code: int) -> tuple[int, list[str]]:
    """(the run's exit code, the report's lines)."""
    unknown = [name for name in verdict.failed if name not in known]
    tolerated = [name for name in verdict.failed if name in known]
    now_passing = sorted(k for k in known if k.split("::", 1)[0] in verdict.ran and k not in verdict.failed)
    report = [f"ci-tests: {len(verdict.failed)} failed: {len(tolerated)} known, {len(unknown)} not"]
    if tolerated:
        report += ["known failures (scripts/known-failures.txt), not red:"] + [f"  {n}" for n in tolerated]
    if now_passing:
        report += ["known failures that pass now, delete them from scripts/known-failures.txt:"]
        report += [f"  {n}" for n in now_passing]
    if verdict.skipped:
        report += ["skipped themselves, nothing to run on here:"] + [f"  {n}" for n in sorted(verdict.skipped)]
    red = False
    if unknown:
        red = True
        report += ["NEW FAILURES:"] + [f"  {n}" for n in unknown]
    hung = {name for name, _ in verdict.timed_out}
    if verdict.timed_out:
        red = True
        report += ["TEST BINARIES KILLED FOR RUNNING TOO LONG (a hang, not a slow test):"]
        for name, seconds in verdict.timed_out:
            report.append(f"  {name}: killed after {seconds}s")
            report += [f"    still running when killed: {t}" for t in sorted(verdict.unfinished.get(name, []))]
    crashed = [n for n in verdict.crashed if n not in hung]
    if crashed:
        red = True
        report += ["test binaries that failed without naming a test (a crash or abort):"]
        report += [f"  {n}" for n in crashed]
    if verdict.compile_errors:
        red = True
        report += [f"{verdict.compile_errors} target(s) did not compile"]
    if exit_code != 0 and not (verdict.failed or verdict.crashed or verdict.compile_errors or verdict.timed_out):
        red = True
        report += [f"cargo test exited {exit_code} and named no failing test"]
    return (1 if red else 0), report


def failures_for_rerun(verdict: Verdict, known: set[str]) -> dict:
    """What `just pr-verify` needs to run the new failures again on the PR's base."""
    return {
        "unknown": [{"name": n, "rerun": verdict.rerun.get(n.split("::", 1)[0], "")} for n in verdict.failed if n not in known],
        "crashed": [n for n in verdict.crashed if n not in {b for b, _ in verdict.timed_out}],
        "timed_out": [b for b, _ in verdict.timed_out],
        "compile_errors": verdict.compile_errors,
    }


def descendants(pid: int) -> list[int]:
    """Every process below `pid` (`ps` is on Linux and macOS alike)."""
    listing = subprocess.run(["ps", "-A", "-o", "pid=,ppid="], capture_output=True, text=True).stdout
    children: dict[int, list[int]] = {}
    for row in listing.splitlines():
        parts = row.split()
        if len(parts) == 2 and parts[0].isdigit() and parts[1].isdigit():
            children.setdefault(int(parts[1]), []).append(int(parts[0]))
    found, queue = [], [pid]
    while queue:
        for child in children.get(queue.pop(), []):
            found.append(child)
            queue.append(child)
    return found


def kill_below(pid: int) -> None:
    """Kill what `pid` started (the test binary), not `pid` itself (cargo, which goes on to the next binary)."""
    for child in reversed(descendants(pid)):
        try:
            os.kill(child, signal.SIGKILL)
        except ProcessLookupError:
            pass


def run_watched(command: list[str], cwd: Path, timeout: float, poll: float = 1.0) -> tuple[int, list[str]]:
    """Run `command` (cargo test), printing its output; kill whatever a test binary has run past `timeout`.

    The clock of a binary starts at cargo's `Running …` line and stops at its `test result:` line. The
    kill leaves cargo alive: with `--no-fail-fast` it reports the binary failed and runs the next. A
    line `ci-tests: TIMED OUT <binary> after <n>s` is added to the output for `Verdict`."""
    print("+", " ".join(command), flush=True)
    lines: list[str] = []
    running: list[tuple[str, float] | None] = [None]  # one slot: the binary and when it started
    killed: list[tuple[str, int]] = []
    done = threading.Event()
    with subprocess.Popen(
        command, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace"
    ) as process:
        assert process.stdout is not None

        def watch() -> None:
            while not done.wait(poll):
                current = running[0]
                if current and time.monotonic() - current[1] > max(timeout, SLOW_BINARIES.get(current[0], 0)):
                    running[0] = None
                    killed.append((current[0], int(time.monotonic() - current[1])))
                    kill_below(process.pid)

        watcher = threading.Thread(target=watch, daemon=True)
        watcher.start()
        for line in process.stdout:
            sys.stdout.write(line)
            sys.stdout.flush()  # a log being watched shows where the run is
            text = line.rstrip("\n")
            lines.append(text)
            if name := started_binary(text):
                running[0] = (name, time.monotonic())
            elif FINISHED.match(text):
                running[0] = None
        done.set()
        watcher.join()
        code = process.wait()
    for name, seconds in killed:
        limit = max(timeout, SLOW_BINARIES.get(name, 0))
        note = f"ci-tests: TIMED OUT {name} after {seconds}s (killed; its limit is {limit:g}s)"
        print(note, flush=True)
        lines.append(note)
    return code, lines


def run_cargo(packages: list[str], timeout: float, extra: list[str] | None = None, cwd: Path = ROOT) -> tuple[int, list[str]]:
    command = ["cargo", "test", "--locked", "--no-fail-fast"]
    command += extra if extra is not None else [arg for package in packages for arg in ("-p", package)] or ["--workspace"]
    return run_watched(command, cwd, timeout)


# A doc comment holding a code block, or docs read from a file (a README's
# blocks are doc-tests too): what makes rustdoc find a doc-test.
DOC_TEST_HINT = re.compile(r"^\s*(///|//!).*```|#!?\[doc\s*=\s*include_str!|#!?\[doc\s*=\s*\".*```")


def has_doc_test_hint(source_dir: Path) -> bool:
    """Whether any `.rs` file under `source_dir` could hold a doc-test. It may say yes for one that
    holds none (a block marked `text`, or in a private item): that crate's doc-tests run, finding none."""
    for path in source_dir.rglob("*.rs"):
        try:
            with path.open(errors="replace") as source:
                if any(DOC_TEST_HINT.search(line) for line in source):
                    return True
        except OSError:
            continue
    return False


def doc_test_packages(metadata: dict) -> list[str]:
    """The workspace's packages whose library could hold a doc-test (`cargo metadata`'s packages)."""
    packages = []
    for package in metadata["packages"]:
        libraries = [target for target in package["targets"] if "lib" in target["kind"] or "proc-macro" in target["kind"] or "rlib" in target["kind"]]
        if libraries and libraries[0].get("doctest", True) and has_doc_test_hint(Path(libraries[0]["src_path"]).parent):
            packages.append(package["name"])
    return sorted(packages)


def run_workspace(timeout: float) -> tuple[int, list[str]]:
    """Every test of every package, as `cargo test --workspace` runs them (see the top)."""
    code, lines = run_cargo([], timeout, ["--workspace", "--lib", "--bins", "--tests"])
    examples_code, examples = run_watched(["cargo", "build", "--locked", "--workspace", "--examples"], ROOT, timeout)
    metadata = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"], cwd=ROOT, capture_output=True, text=True, check=True).stdout)
    packages = doc_test_packages(metadata)
    doc_code, docs = run_cargo([], timeout, ["--doc", *[arg for package in packages for arg in ("-p", package)]]) if packages else (0, [])
    return next((c for c in (code, examples_code, doc_code) if c), 0), lines + examples + docs


def option(args: list[str], name: str, default: str = "") -> str:
    return args[args.index(name) + 1] if name in args else default


def packages_to_test(args: list[str]) -> list[str]:
    """The fast set, plus the packages `--also a,b` names (what `just pr-verify` adds: the PR's affected ones)."""
    extra = args[args.index("--also") + 1].split(",") if "--also" in args else []
    return FAST_SET + [package for package in extra if package and package not in FAST_SET]


def main(argv: list[str]) -> int:
    args = argv[1:]
    timeout = float(option(args, "--binary-timeout", os.environ.get("CI_TEST_BINARY_TIMEOUT", str(BINARY_TIMEOUT))))
    if "--from" in args:
        exit_code, lines = 0, Path(args[args.index("--from") + 1]).read_text().splitlines()
        exit_code = 1 if any(FAILED.match(line) for line in lines) else 0
    elif "--rerun" in args:
        # Not judged: the caller reads the `test … ... ok|FAILED` lines.
        names = args[args.index("--") + 1 :] if "--" in args else []
        extra = [*shlex.split(args[args.index("--rerun") + 1]), "--", "--exact", *names]
        return run_cargo([], timeout, extra, Path(option(args, "--in", str(ROOT))))[0]
    elif "--fast" in args:
        exit_code, lines = run_cargo(packages_to_test(args), timeout)
    elif "--workspace" in args:
        exit_code, lines = run_workspace(timeout)
    else:
        print(__doc__, file=sys.stderr)
        return 2
    verdict = Verdict()
    verdict.feed(lines)
    known = read_known(KNOWN)
    code, report = judge(verdict, known, exit_code)
    if "--failures-json" in args:
        Path(option(args, "--failures-json")).write_text(json.dumps(failures_for_rerun(verdict, known)))
    text = "\n".join(report)
    print("\n" + text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as out:
            out.write("```\n" + text + "\n```\n")
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv))
