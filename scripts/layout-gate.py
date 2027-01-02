#!/usr/bin/env python3
"""`cargo xtask layout`, held to a committed baseline: it may get better, never worse.

The tree has layout problems that are known and being worked down (each is a
line `cargo xtask layout` prints). Failing on all of them would block every PR;
ignoring them would let new ones in. So `layout-baseline.txt` records them, and
this gate fails on:

  * a problem the baseline doesn't have (a new violation), or
  * a recompile count above the baseline's for the same problem (an
    implementation or crate that now rebuilds more of the graph).

Fewer problems, or smaller counts, pass and print how to lower the baseline.

The gate adds one rule of its own to the tool's: a crate's tests are unit
tests (`src/tests/`), one program per crate. A test program in `tests/` is a
problem, except `tests/integration.rs` (or `tests/integration/main.rs`), for
tests that need the built binary or the main thread. `spikes/` is not checked.

And one about manifests: a git dependency that follows a `branch` changes under
us whenever someone pushes there, so it is a problem unless a comment on its
line, or just above it, says why it follows a branch (the comment must hold the
word "branch"). A `rev` or a `tag` needs none.

And one about hooks: a hook (`use_…`) runs at every render, in one order, or the
window is replaced by an error. So one called in a closure (a `use_hook`'s, an
`unwrap_or_else`'s, a `filter`'s), or in an `if`, a `match` or a loop with other
hooks after it, is a problem. Those in the baseline were read: what they depend
on can't change while the component is there.

    scripts/layout-gate.py                 run `cargo xtask layout` and check it
    scripts/layout-gate.py --from FILE     check a saved output (the tests use this)
    scripts/layout-gate.py --record        write the baseline (refuses a worse one)
    scripts/layout-gate.py --record --allow-worse

Baseline format, one problem per line, sorted: `<recompile count or 0><TAB><key>`.
The key is the tool's line with the volatile parts cut out: source line numbers
and the "recompiles N crates, was M: a, b, c" detail (the count is kept apart).
Only the integrator records (AGENTS.md: `layout-budget.txt` and its
recording); a PR that raises the baseline says why in its message.
"""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "layout-baseline.txt"

PROBLEM = re.compile(r"^layout: (?!\d+ problem)(.+)$")
# `recompiles 6 crates, more than impl-recompile-limit (3): a, b.`
# `now recompiles 12 crates, was 10: a, b.`   `(it recompiles 5)`
RECOMPILES = re.compile(
    r"recompiles (\d+)( crates)?(, was \d+)?(, more than [\w-]+ \(\d+\))?(: [\w, -]+)?"
)
SOURCE_LINE = re.compile(r"(\.rs):\d+")
# `handles 3 inputs itself`: the count of an input-gate problem.
HANDLES = re.compile(r"handles (\d+) inputs? itself")
# What reads a key or the pointer itself (the Action List: docs/proposals/
# action-list.md): a key's identity compared, or a raw press, move or wheel
# handler. Text fields' typing is counted too; their files are in the
# baseline, and a new one says why in its message.
KEY_READ = re.compile(
    r"\.(?:code|key)\(\)\s*(?:==|!=)|\.(?:code|key)\(\)\.to_string\(\)\.eq|\bCode::(?:Key|Digit|Arrow|Escape|Enter|Delete|Backspace|Comma|Space|Tab)\w*|\bNamedKey::\w+"
)
POINTER_READ = re.compile(r"\bon(?:mouse|pointer)(?:down|up|move)\s*:|\bonwheel\s*:")
# Where input is the code's whole job, or isn't the app's: not counted.
INPUT_EXEMPT = re.compile(r"(^|/)(tests?|benches|examples|spikes|vendor|target)(/|\.rs$)|(^|/)tests\.rs$|^xtask/")
# `<crate>/tests/<name>.rs` or `<crate>/tests/<name>/main.rs`, outside any `src/`.
TEST_PROGRAM = re.compile(r"^(?!spikes/)((?:(?!/src/).)+)/tests/([\w-]+)(?:\.rs|/main\.rs)$")
# A manifest line cut into its code and its comment: a `#` inside a string isn't one.
MANIFEST_LINE = re.compile(r"""^((?:[^"'#]|"(?:[^"\\]|\\.)*"|'[^']*')*)(#.*)?$""")
# What Rust is made of, as far as the hook rule needs it: comments and strings whole, so their braces don't count.
RUST_TOKEN = re.compile(
    r"""//[^\n]*|/\*.*?\*/|b?r(\#*)".*?"\1|b?"(?:\\.|[^"\\])*"|b?'(?:\\.[^']*|[^'\\])'|'[a-z_]\w*"""
    r"""|[A-Za-z_]\w*|\d[\w.]*|=>|->|::|&&|\|\||[<>=!]=|\S""",
    re.DOTALL,
)
HOOK = re.compile(r"(?:try_)?use_[a-z]\w*$")
OPENS, CLOSES = {"(", "[", "{"}, {")", "]", "}"}
BRANCHES = {"if", "else", "match", "for", "while", "loop"}
# What a closure's `|` comes after (after anything else it is an "or").
BEFORE_CLOSURE = {"(", ",", "=", "move", "{", "=>", ";", "return", "&", "[", ":", "else"}
# Whose manifests aren't ours to hold to a rule: throwaway trials, and other people's crates.
MANIFEST_EXEMPT = re.compile(r"^(spikes|vendor)/")


def normalise(line: str) -> tuple[str, int]:
    """The problem's stable key, and its recompile count (0 when it has none)."""
    count = 0

    def take(match: re.Match[str]) -> str:
        nonlocal count
        count = int(match.group(1))
        return "recompiles"

    key = RECOMPILES.sub(take, line, count=1)
    if key == line:
        key = HANDLES.sub(lambda match: (take(match), "handles inputs itself")[1], line, count=1)
    return SOURCE_LINE.sub(r"\1", key), count


def problems(output: str) -> dict[str, list[int]]:
    """Key -> the counts of every line with that key, largest first."""
    found: dict[str, list[int]] = defaultdict(list)
    for line in output.splitlines():
        match = PROBLEM.match(line.rstrip())
        if match:
            key, count = normalise(match.group(1))
            found[key].append(count)
    return {key: sorted(counts, reverse=True) for key, counts in found.items()}


def read_baseline(path: Path) -> dict[str, list[int]]:
    found: dict[str, list[int]] = defaultdict(list)
    for line in path.read_text().splitlines():
        if line and not line.startswith("#"):
            count, key = line.split("\t", 1)
            found[key].append(int(count))
    return {key: sorted(counts, reverse=True) for key, counts in found.items()}


def render(found: dict[str, list[int]]) -> str:
    rows = sorted((key, count) for key, counts in found.items() for count in counts)
    header = (
        "# `cargo xtask layout` problems that are known: scripts/layout-gate.py fails on any\n"
        "# problem not listed here, or a recompile count above its number. It only goes down:\n"
        "# `scripts/layout-gate.py --record` after fixing some. Format: count<TAB>problem.\n"
    )
    return header + "".join(f"{count}\t{key}\n" for key, count in rows)


def compare(found: dict[str, list[int]], known: dict[str, list[int]]) -> tuple[list[str], list[str]]:
    """(worse, better): what the tree added or raised, and what it fixed or lowered."""
    worse: list[str] = []
    better: list[str] = []
    for key, counts in found.items():
        base = known.get(key, [])
        for i, count in enumerate(counts):
            if i >= len(base):
                worse.append(f"new: {key}" + (f" (recompiles {count})" if count else ""))
            elif count > base[i]:
                worse.append(f"{key}: {count}, baseline {base[i]}")
            elif count < base[i]:
                better.append(f"{key}: {count}, baseline {base[i]}")
    for key, base in known.items():
        for _ in range(len(base) - len(found.get(key, []))):
            better.append(f"fixed: {key}")
    return worse, better


def stray_test_programs(paths: list[str]) -> list[str]:
    """A `layout:` line for each test program that isn't the crate's one integration test."""
    return [
        f"layout: {path}: a test program of its own; a crate's tests are unit tests "
        "(src/tests/), or one tests/integration.rs"
        for path in sorted(paths)
        if (match := TEST_PROGRAM.match(path)) and match.group(2) != "integration"
    ]


def direct_inputs(path: str, text: str) -> int:
    """How many places in `path`'s `text` read a key or the pointer themselves."""
    if not path.endswith(".rs") or not path.startswith(("apps/", "features/")) or INPUT_EXEMPT.search(path):
        return 0
    return sum(len(KEY_READ.findall(line)) + len(POINTER_READ.findall(line)) for line in text.splitlines() if not line.lstrip().startswith("//"))


def input_problems(sources: dict[str, str]) -> list[str]:
    """A `layout:` line for each file that reads input itself, with how many places."""
    return [
        f"layout: {path}: handles {count} inputs itself (a key or the pointer read outside the "
        "Action List: bind it in the keymap, or take it through the tool host)"
        for path, count in sorted((path, direct_inputs(path, text)) for path, text in sources.items())
        if count
    ]


class Rust:
    """A file's tokens, with where each bracket closes."""

    def __init__(self, text: str) -> None:
        self.text = text
        self.tokens = [match.group() for match in RUST_TOKEN.finditer(text) if not match.group().startswith(("//", "/*"))]
        self.end: dict[int, int] = {}
        opened: list[int] = []
        for i, token in enumerate(self.tokens):
            if token in OPENS:
                opened.append(i)
            elif token in CLOSES and opened:
                self.end[opened.pop()] = i

    def until(self, i: int, stops: set[str]) -> int:
        """The next of `stops` from `i` on, brackets skipped whole."""
        while i < len(self.tokens) and self.tokens[i] not in stops:
            i = self.end.get(i, i) + 1
        return i

    def functions(self) -> list[tuple[str, int, int, bool]]:
        """Each function with a body: its name, where the body opens and closes, whether it draws."""
        found = []
        for i, token in enumerate(self.tokens[:-1]):
            if token == "fn" and self.tokens[i + 1].isidentifier():
                body = self.until(i + 2, {"{", ";"})
                if body in self.end and self.tokens[body] == "{":
                    found.append((self.tokens[i + 1], body, self.end[body], "Element" in self.tokens[i:body]))
        return found

    def is_hook(self, i: int) -> bool:
        called = self.tokens[i + 1 : i + 3]
        return bool(HOOK.match(self.tokens[i])) and self.tokens[i - 1] not in {"fn", "."} and (called[:1] == ["("] or called == ["::", "<"])


def loose_hooks(text: str) -> list[tuple[str, str, str]]:
    """(function, hook, where) of each hook that may not run at every render, in order."""
    if "use_" not in text:
        return []
    rust, found = Rust(text), []
    functions = rust.functions()
    for name, start, end, draws in functions:
        if not draws and not HOOK.match(name):
            continue
        skip = {a: b for _, a, b, _ in functions if start < a and b < end}  # functions inside it
        around: list[tuple[int, int, str]] = []  # (from, to, what) of the closures and branches
        hooks: list[int] = []
        i = start + 1
        while i < end:
            if i in skip:
                i = skip[i] + 1
                continue
            token, before = rust.tokens[i], rust.tokens[i - 1]
            if token in BRANCHES and before != "." and (body := rust.until(i + 1, {"{"})) in rust.end:
                around.append((body, rust.end[body], token))
            elif token in {"|", "||"} and before in BEFORE_CLOSURE:
                body = i + 1 if token == "||" else rust.until(i + 1, {"|"}) + 1
                around.append((body - 1, rust.until(body, {",", ";"} | CLOSES), "closure"))
            elif rust.is_hook(i):
                hooks.append(i)
            i += 1
        for hook in hooks:
            inside = [(a, b, what) for a, b, what in around if a < hook < b]
            if any(what == "closure" for *_, what in inside):
                found.append((name, rust.tokens[hook], "a closure"))
            elif inside and (HOOK.match(name) or hooks[-1] > max(b for _, b, _ in inside)):
                found.append((name, rust.tokens[hook], f"`{inside[-1][2]}`"))
    return found


def hook_problems(sources: dict[str, str]) -> list[str]:
    """A `layout:` line for each hook that may not run at every render."""
    return [
        f"layout: {path}: `{name}` calls `{hook}` in {where}: a hook runs at every render, in one order, or the window "
        "goes empty (call it above, and use what it gave)"
        for path, text in sorted(sources.items())
        if path.startswith(("apps/", "features/")) and not INPUT_EXEMPT.search(path)
        for name, hook, where in loose_hooks(text)
    ]


def branches(table: dict[str, object], at: tuple[str, ...] = ()) -> Iterator[tuple[tuple[str, ...], dict[str, object]]]:
    """Each table under `table` that sets a `branch`, by its whole path (`target`, `cfg(unix)`, `dependencies`, `kit`)."""
    if isinstance(table.get("branch"), str):
        yield at, table
    for name, value in table.items():
        if isinstance(value, dict):
            yield from branches(value, (*at, name))


def parsed(code: str) -> dict[str, object]:
    """One line of a manifest on its own, or nothing when it isn't whole (part of a list, of a long string)."""
    try:
        return tomllib.loads(code)
    except tomllib.TOMLDecodeError:
        return {}


def opened_table(code: str) -> tuple[str, ...]:
    """The path of the table a `[…]` line opens."""
    path: tuple[str, ...] = ()
    inside: object = parsed(code)
    while isinstance(inside, dict) and inside:
        name, inside = next(iter(inside.items()))
        path = (*path, name)
    return path


def explained_branches(text: str) -> set[tuple[str, ...]]:
    """The path of each `branch` a manifest sets with a comment that says why, on its line or just above.

    A path, not a name: one table's comment says nothing about the same dependency in another table. A comment above
    covers the run of lines right under it that all follow a branch; one on a line covers that line.
    """
    found: set[tuple[str, ...]] = set()
    above = ""  # the comment lines just above
    table, above_table = (), ""  # the open table's path, and the comment on it
    for line in text.splitlines():
        code, comment = match.groups(default="") if (match := MANIFEST_LINE.match(line)) else (line, "")
        if not code.strip():
            above = f"{above} {comment}" if comment else ""  # a blank line ends the comment
        elif code.lstrip().startswith("["):
            table, above_table, above = opened_table(code), f"{above} {comment}", ""
        elif sets := [path for path, _ in branches(parsed(code))]:
            # `x = { git = "…", branch = "…" }` is a table under the open one; a bare `branch = "…"` is the open one's.
            said = f"{above} {comment}" if sets[0] else f"{above_table} {above} {comment}"
            if re.search(r"\bbranch", said, re.IGNORECASE):
                found.update((*table, *path) for path in sets)
        else:
            above = ""
    return found


def branch_problems(manifests: dict[str, str]) -> list[str]:
    """A `layout:` line for each git dependency that follows a branch with no comment saying why."""
    problems: list[str] = []
    for path, text in sorted(manifests.items()):
        if MANIFEST_EXEMPT.match(path):
            continue
        try:
            manifest = tomllib.loads(text)
        except tomllib.TOMLDecodeError:
            continue  # cargo says so itself
        explained = explained_branches(text)
        problems += [
            f"layout: {path}: `{at[-1]}` follows the branch `{dependency['branch']}` and no comment says why "
            "(pin a rev or a tag, or say on its line or just above why it follows a branch)"
            for at, dependency in branches(manifest)
            if "git" in dependency and at not in explained
        ]
    return problems


def tracked_manifests(paths: list[str]) -> dict[str, str]:
    return {path: (ROOT / path).read_text(errors="replace") for path in paths if Path(path).name == "Cargo.toml" and (ROOT / path).is_file()}


def tracked_sources(paths: list[str]) -> dict[str, str]:
    return {path: (ROOT / path).read_text(errors="replace") for path in paths if path.endswith(".rs") and (ROOT / path).is_file()}


def tracked_files() -> list[str]:
    done = subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True, check=True)
    return done.stdout.splitlines()


def run_layout() -> tuple[int, str]:
    done = subprocess.run(
        ["cargo", "xtask", "layout"], cwd=ROOT, capture_output=True, text=True, check=False
    )
    return done.returncode, done.stdout + done.stderr


def main(argv: list[str]) -> int:
    args = argv[1:]
    record = "--record" in args
    allow_worse = "--allow-worse" in args
    if "--from" in args:
        output = Path(args[args.index("--from") + 1]).read_text()
        status = 0
    else:
        status, output = run_layout()
        files = tracked_files()
        output += "\n" + "\n".join(stray_test_programs(files))
        sources = tracked_sources(files)
        output += "\n" + "\n".join(input_problems(sources))
        output += "\n" + "\n".join(hook_problems(sources))
        output += "\n" + "\n".join(branch_problems(tracked_manifests(files)))
    found = problems(output)
    if status != 0 and not found:
        # The tool didn't run (a build error, no workspace): not "no problems".
        sys.stderr.write(output[-4000:])
        print("layout-gate: `cargo xtask layout` failed without naming any problem", file=sys.stderr)
        return 2
    total = sum(len(counts) for counts in found.values())

    if BASELINE.exists():
        worse, better = compare(found, read_baseline(BASELINE))
    else:
        worse, better = [], []
        if not record:
            print(f"layout-gate: no {BASELINE.name}; run with --record", file=sys.stderr)
            return 2

    if record:
        if worse and not allow_worse:
            print("layout-gate: refusing to record a worse baseline (--allow-worse to force):", file=sys.stderr)
            print("\n".join(f"  {line}" for line in worse), file=sys.stderr)
            return 1
        BASELINE.write_text(render(found))
        print(f"layout-gate: recorded {total} problems in {BASELINE.name}")
        return 0

    if better:
        print(f"layout-gate: better than the baseline ({len(better)}); lower it with scripts/layout-gate.py --record:")
        print("\n".join(f"  {line}" for line in better[:20]))
    if worse:
        print(f"layout-gate: WORSE than the baseline ({len(worse)}):", file=sys.stderr)
        print("\n".join(f"  {line}" for line in worse), file=sys.stderr)
        return 1
    print(f"layout-gate: ok, {total} known problems, none new, none above their baseline")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
