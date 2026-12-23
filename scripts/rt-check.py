#!/usr/bin/env python3
"""`just rt-check`: every test that proves a real-time path never allocates, in a debug build.

    scripts/rt-check.py            run them, and fail if any did not run or any failed
    scripts/rt-check.py --list     name them and the cargo commands, run nothing
    scripts/rt-check.py --check    only the naming rule below (what the unit tests run)

A test proves "never allocates" by counting the allocator while the real-time side
runs: `architect::rt::assert_no_alloc` / `allocator_calls`, or a counting
`#[global_allocator]` of its own. The rule that lets one command find them all:

    A test that guards a real-time path has `alloc` in its name:
    `…_allocates_nothing_while_…`, `…_never_allocate…`, `no_parameter_allocates_…`.

The files that hold such a guard are found by reading the sources (never a list
kept by hand, which would drift). Each file's test target is then run, filtered by
`alloc`, so the allocation tests of every real-time entry point run and the rest of
a mixed file (the sound it makes, the latency it reports) does not. A test that
should have run and did not is red: it can't be skipped by being renamed away.

A guard that finds an allocation fails with `this thread allocated or freed N
time(s) where it must not` at the line of the guard, in the thread named for the
test; the run sets RUST_BACKTRACE so the failure carries the backtrace of that
assertion. A path that allocates today and can't be fixed yet is `#[ignore = "allocates:
<why>"]`: it is listed in the run's report, never silently dropped.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# The word every guard test's name holds, and cargo test's filter for it.
NAME = "alloc"

# Not ours: the processor-graph spike is its own workspace, vendored code is not tested here.
SKIP = ("spikes/", "vendor/", "target/", "reference/")

# What makes a file a guard: the architect helpers, or a counting allocator of its own.
GUARD = re.compile(r"\b(?:assert_no_alloc|allocator_calls)\s*\(|#\[global_allocator\]|\bCountingAlloc\b|count_allocations!")
FN = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)")
TEST_ATTRIBUTE = re.compile(r"^\s*#\[(?:\w+::)*test\b")
IGNORED = re.compile(r"^\s*#\[ignore\b")
# `deterministic::test! { iterations = 16; fn name(seed) { … } }`: a #[test] the macro writes.
TEST_MACRO = re.compile(r"\bdeterministic::test!\s*\{")
DIRECT = re.compile(r"\b(?:assert_no_alloc|allocator_calls)\s*\(")


@dataclass
class Guard:
    """A source file that guards a real-time path."""

    path: Path  # relative to the repository
    package: str
    target: str | None  # `--test <target>`; None: the library's own unit tests
    tests: list[str] = field(default_factory=list)  # every #[test] in the file
    ignored: list[str] = field(default_factory=list)  # the #[test]s marked #[ignore]
    direct: list[str] = field(default_factory=list)  # #[test]s that call the guard themselves
    # #[test]s under a `cfg` (the whole file's, or their own): they run where it holds
    # (an Audio Unit test on a Mac), so a platform without it is not red for lacking them.
    conditional: list[str] = field(default_factory=list)

    def named(self) -> list[str]:
        """The tests `cargo test -- alloc` picks in this file."""
        return [name for name in self.tests if NAME in name]

    def required(self) -> list[str]:
        """Those of them that must have run on every platform."""
        return [name for name in self.named() if name not in self.conditional]


def tracked_sources(root: Path) -> list[Path]:
    out = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.rs"],
        cwd=root,
        stdout=subprocess.PIPE,
        check=True,
    ).stdout.decode()
    return [Path(p) for p in out.split("\0") if p and not p.startswith(SKIP)]


def manifest_of(root: Path, path: Path) -> Path | None:
    """The nearest `Cargo.toml` above `path` that names a package."""
    for folder in path.parents:
        manifest = root / folder / "Cargo.toml"
        if manifest.is_file() and "[package]" in manifest.read_text():
            return manifest
    return None


def target_of(root: Path, crate: Path, path: Path, manifest: dict) -> tuple[bool, str | None]:
    """(is it a test target of its own, its name). `--lib` is (True, None)."""
    inside = path.relative_to(crate)
    for custom in manifest.get("test", []):
        if custom.get("path") == inside.as_posix():
            return True, custom["name"]
    parts = inside.parts
    if parts[0] == "tests":
        if len(parts) == 2:
            return True, Path(parts[1]).stem
        # tests/<name>/main.rs is a target, and so is tests/<name>.rs with its modules
        # in tests/<name>/: the folder's files are its modules. Any other folder
        # (support, fixtures) belongs to the targets that include it.
        tests = root / crate / "tests"
        if len(parts) > 2 and ((tests / parts[1] / "main.rs").is_file() or (tests / f"{parts[1]}.rs").is_file()):
            return True, parts[1]
        return False, None
    if parts[0] == "src":
        return True, None
    return False, None


def read_tests(text: str) -> tuple[list[str], list[str], list[str], list[str]]:
    """(the #[test] fns, those #[ignore]d, those that call the guard directly, those under a cfg)."""
    tests: list[str] = []
    ignored: list[str] = []
    direct: list[str] = []
    conditional: list[str] = []
    whole_file = any(line.startswith("#![cfg(") for line in text.splitlines())
    attributes: list[str] = []
    current = ""
    seeded = False  # inside `deterministic::test! {`, before its fn
    for line in text.splitlines():
        stripped = line.strip()
        if TEST_MACRO.search(line):
            seeded = True
        if stripped.startswith("#["):
            attributes.append(stripped)
            continue
        if m := FN.match(line):
            current = m.group(1)
            if seeded or any(TEST_ATTRIBUTE.match(a) for a in attributes):
                tests.append(current)
                if any(IGNORED.match(a) for a in attributes):
                    ignored.append(current)
                if whole_file or any(a.startswith("#[cfg(") for a in attributes):
                    conditional.append(current)
            seeded = False
        if stripped and not stripped.startswith("//"):
            attributes = []
        if current in tests and not stripped.startswith("//") and DIRECT.search(line) and current not in direct:
            direct.append(current)
    return tests, ignored, direct, conditional


def find_guards(root: Path = ROOT, sources: list[Path] | None = None) -> list[Guard]:
    guards: list[Guard] = []
    for path in sources if sources is not None else tracked_sources(root):
        text = (root / path).read_text(errors="replace")
        if not GUARD.search(text):
            continue
        manifest_path = manifest_of(root, path)
        if manifest_path is None:
            continue
        manifest = tomllib.loads(manifest_path.read_text())
        crate = manifest_path.parent.relative_to(root)
        is_target, target = target_of(root, crate, path, manifest)
        tests, ignored, direct, conditional = read_tests(text)
        if not is_target or not tests:
            # A helper another file includes, or a library's code with no unit test.
            continue
        guards.append(Guard(path, manifest["package"]["name"], target, tests, ignored, direct, conditional))
    return guards


def problems(guards: list[Guard]) -> list[str]:
    """What breaks the naming rule: a guard `just rt-check` would not find."""
    found: list[str] = []
    for guard in guards:
        if not guard.named():
            found.append(f"{guard.path}: guards the allocator, but no test in it has `{NAME}` in its name")
        for name in guard.direct:
            if NAME not in name:
                found.append(f"{guard.path}: `{name}` calls the allocation guard; `{NAME}` belongs in its name")
    return found


def commands(guards: list[Guard]) -> list[list[str]]:
    """The cargo runs: the integration targets together, then the libraries' unit tests."""
    base = ["cargo", "test", "--locked", "--no-fail-fast"]
    targets = sorted({g.target for g in guards if g.target})
    packages = sorted({g.package for g in guards if g.target})
    libraries = sorted({g.package for g in guards if g.target is None})
    runs: list[list[str]] = []
    if targets:
        # Only the packages that hold a guard: `--workspace --test <name>` would also build any
        # other package's target of that name, one of which needs features this run doesn't set.
        selected = [arg for p in packages for arg in ("-p", p)]
        runs.append(base + selected + [arg for t in targets for arg in ("--test", t)] + ["--", NAME])
    if libraries:
        runs.append(base + [arg for p in libraries for arg in ("-p", p)] + ["--lib", "--", NAME])
    return runs


RUNNING = re.compile(r"^\s+Running (?:unittests )?\S+ \((?:[^)]*/)?([^/)]+)\)\s*$")
RESULT = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)(?:, (.*))?$")


def judge(guards: list[Guard], lines: list[str], exit_code: int) -> tuple[int, list[str]]:
    """(the exit code, the report) for a run's output."""
    expected = {name for g in guards for name in g.required()}
    ran: dict[str, str] = {}
    reasons: dict[str, str] = {}
    for line in lines:
        if m := RESULT.match(line):
            name = m.group(1).rsplit("::", 1)[-1]
            ran[name] = m.group(2)
            if m.group(3):
                reasons[name] = m.group(3)
    missing = sorted(expected - ran.keys())
    failed = sorted(name for name, status in ran.items() if status == "FAILED")
    ignored = sorted(name for name, status in ran.items() if status == "ignored" and name in expected)
    passed = sum(1 for name, status in ran.items() if status == "ok" and name in expected)
    report = [f"rt-check: {passed} allocation tests passed, {len(ignored)} ignored, {len(failed)} failed, {len(expected)} expected"]
    if ignored:
        report += ["ignored (a path that allocates today):"] + [f"  {n}: {reasons.get(n, '')}" for n in ignored]
    red = bool(failed) or bool(missing) or exit_code != 0
    if failed:
        report += ["FAILED (allocated, or broke another way):"] + [f"  {n}" for n in failed]
    if missing:
        report += ["did not run (renamed away, or its target did not build):"] + [f"  {n}" for n in missing]
    if exit_code != 0 and not (failed or missing):
        report += [f"cargo test exited {exit_code} and named no failing test"]
    return (1 if red else 0), report


def run(command: list[str]) -> tuple[int, list[str]]:
    print("+", " ".join(command), flush=True)
    lines: list[str] = []
    env = {**os.environ, "RUST_BACKTRACE": os.environ.get("RUST_BACKTRACE", "1")}
    with subprocess.Popen(
        command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace"
    ) as process:
        assert process.stdout is not None
        for line in process.stdout:
            sys.stdout.write(line)
            lines.append(line.rstrip("\n"))
        return process.wait(), lines


def main(argv: list[str]) -> int:
    args = argv[1:]
    unknown = [a for a in args if a not in ("--list", "--check")]
    if unknown:
        print(__doc__, file=sys.stderr)
        return 2
    guards = find_guards()
    broken = problems(guards)
    if broken:
        print("rt-check: the naming rule is broken:\n" + "\n".join(f"  {b}" for b in broken), file=sys.stderr)
        return 1
    if "--check" in args:
        print(f"rt-check: {sum(len(g.named()) for g in guards)} allocation tests in {len(guards)} files, all found by `{NAME}`")
        return 0
    if "--list" in args:
        for g in sorted(guards, key=lambda g: (g.package, g.path)):
            where = f"--test {g.target}" if g.target else "--lib"
            for name in g.named():
                print(f"{g.package} {where} {name}{' (ignored)' if name in g.ignored else ''}")
        for command in commands(guards):
            print("+", " ".join(command))
        return 0
    code, lines = 0, []
    for command in commands(guards):
        exit_code, output = run(command)
        code, lines = code or exit_code, lines + output
    verdict, report = judge(guards, lines, code)
    text = "\n".join(report)
    print("\n" + text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as out:
            out.write("```\n" + text + "\n```\n")
    return verdict


if __name__ == "__main__":
    sys.exit(main(sys.argv))
