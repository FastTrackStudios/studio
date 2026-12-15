#!/usr/bin/env python3
"""`cargo test`, with the failures we know named, so a new one is red.

    scripts/ci-tests.py --fast         the fast set: what a pull request runs
    scripts/ci-tests.py --fast --also a,b   the fast set and packages a and b (`just pr-verify`: the affected ones)
    scripts/ci-tests.py --workspace    every test of every package: what main runs
    scripts/ci-tests.py --from LOG     judge a saved `cargo test` log (the tests use this)

Every test still runs. A test that fails is looked up in scripts/known-failures.txt:
named there, it is reported and doesn't fail the run; anywhere else (or a test
binary that crashes, or a compile error), the run is red. A known failure that
passes now is reported too, so the list shrinks: delete its line.

A test is named `<binary>::<test>`: the binary is the test binary's file name
without its hash (a package's unit tests are the crate's name, `studio_mcp`;
an integration test is its file's, `lighting`), the test is libtest's path.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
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
BINARY_FAILED = re.compile(r"^error: test failed, to rerun pass")
COMPILE_ERROR = re.compile(r"^error: could not compile")


def binary_stem(deps_file: str) -> str:
    return deps_file.rsplit("-", 1)[0]


def read_known(path: Path) -> set[str]:
    if not path.exists():
        return set()
    lines = (line.split("#", 1)[0].strip() for line in path.read_text().splitlines())
    return {line for line in lines if line}


class Verdict:
    def __init__(self) -> None:
        self.failed: list[str] = []  # `<binary>::<test>`
        self.crashed: list[str] = []  # a binary that failed and named no test
        self.compile_errors = 0
        self.ran: set[str] = set()  # binaries that ran

    def feed(self, lines) -> None:
        binary = ""
        failed_in_binary = 0
        for line in lines:
            if m := RUNNING.match(line):
                binary, failed_in_binary = binary_stem(m.group(1)), 0
                self.ran.add(binary)
            elif m := DOC_TESTS.match(line):
                binary, failed_in_binary = f"doc-{m.group(1)}", 0
                self.ran.add(binary)
            elif m := FAILED.match(line):
                self.failed.append(f"{binary}::{m.group(1)}")
                failed_in_binary += 1
            elif BINARY_FAILED.match(line):
                if failed_in_binary == 0 and binary:
                    self.crashed.append(binary)
            elif COMPILE_ERROR.match(line):
                self.compile_errors += 1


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
    red = False
    if unknown:
        red = True
        report += ["NEW FAILURES:"] + [f"  {n}" for n in unknown]
    if verdict.crashed:
        red = True
        report += ["test binaries that failed without naming a test (a crash or abort):"]
        report += [f"  {n}" for n in verdict.crashed]
    if verdict.compile_errors:
        red = True
        report += [f"{verdict.compile_errors} target(s) did not compile"]
    if exit_code != 0 and not (verdict.failed or verdict.crashed or verdict.compile_errors):
        red = True
        report += [f"cargo test exited {exit_code} and named no failing test"]
    return (1 if red else 0), report


def run_cargo(packages: list[str]) -> tuple[int, list[str]]:
    command = ["cargo", "test", "--locked", "--no-fail-fast"]
    command += [arg for package in packages for arg in ("-p", package)] or ["--workspace"]
    print("+", " ".join(command), flush=True)
    lines: list[str] = []
    with subprocess.Popen(
        command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace"
    ) as process:
        assert process.stdout is not None
        for line in process.stdout:
            sys.stdout.write(line)
            lines.append(line.rstrip("\n"))
        return process.wait(), lines


def packages_to_test(args: list[str]) -> list[str]:
    """The fast set, plus the packages `--also a,b` names (what `just pr-verify` adds: the PR's affected ones)."""
    extra = args[args.index("--also") + 1].split(",") if "--also" in args else []
    return FAST_SET + [package for package in extra if package and package not in FAST_SET]


def main(argv: list[str]) -> int:
    args = argv[1:]
    if "--from" in args:
        exit_code, lines = 0, Path(args[args.index("--from") + 1]).read_text().splitlines()
        exit_code = 1 if any(FAILED.match(line) for line in lines) else 0
    elif "--fast" in args:
        exit_code, lines = run_cargo(packages_to_test(args))
    elif "--workspace" in args:
        exit_code, lines = run_cargo([])
    else:
        print(__doc__, file=sys.stderr)
        return 2
    verdict = Verdict()
    verdict.feed(lines)
    code, report = judge(verdict, read_known(KNOWN), exit_code)
    text = "\n".join(report)
    print("\n" + text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as out:
            out.write("```\n" + text + "\n```\n")
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv))
