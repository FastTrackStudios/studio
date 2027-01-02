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
    scripts/layout-gate.py --since [REF]   only what this branch adds: see below
    scripts/layout-gate.py --record        write the baseline (refuses a worse one)
    scripts/layout-gate.py --record --allow-worse

`--since` leaves the baseline alone and asks another question: what is a problem
here that isn't one where this branch left REF (`origin/main`, when none is
named)? The same rules, this script's, read both trees. Inputs and hooks are
told apart by their file and the function they are in, not by their line, so
code that only moved isn't new, and a renamed file is the file it was. It prints
what is new and is 1 if anything is, 0 if not. The gate itself can be red for
what was there before; this shows what you brought.

Baseline format, one problem per line, sorted: `<recompile count or 0><TAB><key>`.
The key is the tool's line with the volatile parts cut out: source line numbers
and the "recompiles N crates, was M: a, b, c" detail (the count is kept apart).
Only the integrator records (AGENTS.md: `layout-budget.txt` and its
recording); a PR that raises the baseline says why in its message.
"""

from __future__ import annotations

import io
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from collections import Counter, defaultdict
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
# The rule goes by what a handler does, never by its file or its name:
#   * a press or move that only stops there, or keeps the focus (`e.stop_propagation()`,
#     `e.prevent_default()`, nothing else), decides nothing and isn't counted;
#   * `.key()` and `.code()` are also what a table's row and an error are asked:
#     compared, they count when it's a keyboard event, or a key, on either side;
#   * a key compared as text (`e.key().to_string() == "Escape"`) counts as one.
# A key handed on as text to a function is not followed there.
POINTER_EVENT = re.compile(r"on(?:mouse|pointer)(?:down|up|move)$|onwheel$")
KEY_EVENT = re.compile(r"onkey(?:down|up|press)$")
CODE_NAME = re.compile(r"(?:Key|Digit|Arrow|Escape|Enter|Delete|Backspace|Comma|Space|Tab)\w*$")
KEY_TYPES = {"Key", "NamedKey", "Code"}
KEY_TEXT = re.compile(r'"(?:Escape|Enter|Tab|Backspace|Delete|Arrow(?:Up|Down|Left|Right)|Home|End|Page(?:Up|Down)|Space|.)"$')
SETTLES = {"stop_propagation", "prevent_default"}
# What a key's text is still a key's text after.
STILL_TEXT = {"to_string", "as_str", "to_lowercase", "to_uppercase", "to_ascii_lowercase", "to_ascii_uppercase"}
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
    return len(inputs_of(path, text))


def inputs_of(path: str, text: str) -> list[tuple[str, str, int]]:
    """(function, what it reads, line) of each of those places, in order."""
    if not path.endswith(".rs") or not path.startswith(("apps/", "features/")) or INPUT_EXEMPT.search(path):
        return []
    return Inputs(text).found if re.search(r"on(?:mouse|pointer|wheel)|\.(?:key|code)\(|NamedKey|Code::", text) else []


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
        found = [match for match in RUST_TOKEN.finditer(text) if not match.group().startswith(("//", "/*"))]
        self.tokens = [match.group() for match in found]
        self.places = [match.start() for match in found]
        self.end: dict[int, int] = {}
        opened: list[int] = []
        for i, token in enumerate(self.tokens):
            if token in OPENS:
                opened.append(i)
            elif token in CLOSES and opened:
                self.end[opened.pop()] = i

    def line(self, i: int) -> int:
        return self.text.count("\n", 0, self.places[i]) + 1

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


class Inputs(Rust):
    """Each place a file reads a key or the pointer itself."""

    def __init__(self, text: str) -> None:
        super().__init__(text)
        self.start = {close: opened for opened, close in self.end.items()}
        self.events = self.keyboard_events()
        places: list[tuple[int, str]] = []
        for i, token in enumerate(self.tokens):
            if POINTER_EVENT.match(token) and self.at(i + 1) == ":" and not self.only_settles(i + 2):
                places.append((i, token))
            elif token == "NamedKey" and self.at(i + 1) == "::" or token == "Code" and self.at(i + 1) == "::" and CODE_NAME.match(self.at(i + 2)):
                places.append((i, f"{token}::{self.at(i + 2)}"))
            elif token == "." and self.at(i + 1) in {"key", "code"} and self.tokens[i + 2 : i + 4] == ["(", ")"]:
                places += self.key_read(i)
        tests = self.test_modules()
        bodies = self.functions()
        self.found = [
            (self.around(i, bodies), what, self.line(i)) for i, what in sorted(places) if not any(a < i < b for a, b in tests)
        ]

    def at(self, i: int) -> str:
        return self.tokens[i] if 0 <= i < len(self.tokens) else ""

    @staticmethod
    def around(i: int, bodies: list[tuple[str, int, int, bool]]) -> str:
        """The innermost function `i` is in."""
        return max(((start, name) for name, start, end, _ in bodies if start < i < end), default=(0, ""))[1]

    def test_modules(self) -> list[tuple[int, int]]:
        """From where to where each `#[cfg(test)] mod … { }` is: tests press keys too."""
        found = []
        for i, token in enumerate(self.tokens):
            if token == "mod" and self.at(i + 2) == "{" and self.tokens[max(0, i - 7) : i] == ["#", "[", "cfg", "(", "test", ")", "]"]:
                found.append((i, self.end.get(i + 2, i)))
        return found

    def keyboard_events(self) -> set[str]:
        """The names a keyboard event has anywhere in the file: what `onkeydown`'s closure takes, or what is typed as one."""
        names = set()
        for i, token in enumerate(self.tokens):
            if KEY_EVENT.match(token) and self.at(i + 1) == ":":
                j = i + 2 + (self.at(i + 2) == "move")
                if self.at(j) == "|":
                    names.add(self.at(j + 1 + (self.at(j + 1) == "mut")))
            elif token == ":" and self.at(i - 1).isidentifier():
                for j in range(i + 1, i + 8):
                    if self.at(j) in {",", ")", "|", "=", "{", ";", ""}:
                        break
                    if "Keyboard" in self.at(j):
                        names.add(self.at(i - 1))
        return names - {"_"}

    def only_settles(self, i: int) -> bool:
        """Whether the closure at `i` does nothing but stop its own event: one call or more, and not a thing besides."""
        i += self.at(i) == "move"
        if self.at(i) != "|":
            return False
        event = self.at(i + 1 + (self.at(i + 1) == "mut"))
        body = self.until(i + 1, {"|"}) + 1
        end = self.end.get(body, body) if self.at(body) == "{" else self.until(body, {",", ";"} | CLOSES)
        body += self.at(body) == "{"
        did = 0
        while body < end:
            if self.tokens[body : body + 2] != [event, "."] or self.at(body + 2) not in SETTLES or self.tokens[body + 3 : body + 5] != ["(", ")"]:
                return False
            did, body = did + 1, body + 5
            if body < end and self.at(body) != ";":
                return False
            body += 1
        return did > 0

    def root(self, dot: int) -> int:
        """Where what the `.` at `dot` is asked of begins: `event` of `event.data().key()`."""
        i = dot - 1
        while True:
            if self.at(i) in CLOSES and i in self.start:
                i = self.start[i] - 1
            elif self.at(i - 1) in {".", "::"}:
                i -= 2
            else:
                return i

    def key_read(self, dot: int) -> list[tuple[int, str]]:
        """What is read of the key that the `.` at `dot` asks for: compared, or matched as text."""
        root, method = self.root(dot), self.at(dot + 1)
        known = self.at(root) in self.events
        after = self.past_text(dot + 4)
        text = after > dot + 4
        if self.at(after) == "." and self.at(after + 1) in {"eq", "eq_ignore_ascii_case"}:
            return [(dot, f"{method}() as text")] if known or KEY_TEXT.match(self.at(after + 3 + (self.at(after + 3) == "&"))) else []
        if self.at(after) in {"==", "!="}:
            other = self.tokens[after + 1 : self.until(after + 1, {"&&", "||", ",", ";", "{", "=>"} | CLOSES)]
            is_key = bool(other) and (not KEY_TYPES.isdisjoint(other) or KEY_TEXT.match(other[0]))
            return [(dot, f"{method}() compared")] if known or is_key else []
        if not text:
            return []
        before = root - 1
        while self.at(before) in {"&", "*"}:
            before -= 1
        if self.at(after) == ";" and self.at(before) == "=" and self.at(before - 1).isidentifier():
            return self.named_text(self.at(before - 1), after, known)
        return self.text_matched(before, after, known)

    def past_text(self, i: int) -> int:
        """Past `.to_string()`, `.as_str()` and what else leaves a text a text."""
        while self.at(i) == "." and self.at(i + 1) in STILL_TEXT and self.tokens[i + 2 : i + 4] == ["(", ")"]:
            i += 4
        return i

    def named_text(self, name: str, i: int, known: bool) -> list[tuple[int, str]]:
        """Where `name`, a key's text from `i` on, is compared or matched before its block ends."""
        found: list[tuple[int, str]] = []
        depth = 0
        while i < len(self.tokens) and depth >= 0:
            token = self.tokens[i]
            depth += (token in OPENS) - (token in CLOSES)
            if token == name and self.at(i - 1) != ".":
                after = self.past_text(i + 1)
                if self.at(after) == "." and self.at(after + 1) in {"eq", "eq_ignore_ascii_case"} and known:
                    found.append((i, "a key's text compared"))
                elif self.at(after) in {"==", "!="} and (known or KEY_TEXT.match(self.at(after + 1))):
                    found.append((i, "a key's text compared"))
                else:
                    before = i - 1
                    while self.at(before) in {"&", "*"}:
                        before -= 1
                    found += self.text_matched(before, after, known)
            i += 1
        return found

    def text_matched(self, before: int, after: int, known: bool) -> list[tuple[int, str]]:
        """Each text a `match` or a `matches!` (its word just before, at `before`) holds the key's text to."""
        if self.at(before) == "match" and self.at(after) == "{":
            inside, end, ends = after + 1, self.end.get(after, after), {"=>", "|", "if"}
        elif self.tokens[max(0, before - 2) : before + 1] == ["matches", "!", "("] and self.at(after) == ",":
            inside, end, ends = after + 1, self.end.get(before, after), {"|", "if", ",", ")"}
        else:
            return []
        found, i = [], inside
        while i < end:
            token = self.tokens[i]
            if token.startswith('"') and self.at(i + 1) in ends and (known or KEY_TEXT.match(token)):
                found.append((i, f"the key {token}"))
            i = self.end.get(i, i) + 1
        return found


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


def tracked_manifests(paths: list[str], root: Path = ROOT) -> dict[str, str]:
    return {path: (root / path).read_text(errors="replace") for path in paths if Path(path).name == "Cargo.toml" and (root / path).is_file()}


def tracked_sources(paths: list[str], root: Path = ROOT) -> dict[str, str]:
    return {path: (root / path).read_text(errors="replace") for path in paths if path.endswith(".rs") and (root / path).is_file()}


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout


def tracked_files() -> list[str]:
    return git("ls-files").splitlines()


def run_layout(root: Path = ROOT) -> tuple[int, str]:
    """This tree's tool, on `root`: it checks the workspace it is started in."""
    command = ["cargo", "xtask", "layout"] if root == ROOT else ["cargo", "run", "-q", "-p", "xtask", "--manifest-path", str(ROOT / "Cargo.toml"), "--", "layout"]
    done = subprocess.run(command, cwd=root, capture_output=True, text=True, check=False)
    return done.returncode, done.stdout + done.stderr


Place = tuple[str, str, str]  # a file, the function, and what is read or called there


def places(sources: dict[str, str]) -> dict[Place, list[int]]:
    """Each input and each loose hook in `sources`, with the lines it is at (a hook's isn't known: 0)."""
    found: dict[Place, list[int]] = defaultdict(list)
    for path, text in sources.items():
        for name, what, line in inputs_of(path, text):
            found[path, name, f"reads {what}"].append(line)
        if path.startswith(("apps/", "features/")) and not INPUT_EXEMPT.search(path):
            for name, hook, where in loose_hooks(text):
                found[path, name, f"calls {hook} in {where}"].append(0)
    return found


def added(now: dict[str, str], before: dict[str, str], renamed: dict[str, str]) -> list[str]:
    """What `now`'s files read or call that `before`'s didn't, a line for each; `renamed` is new path -> old path."""
    was = Counter({place: len(lines) for place, lines in places(before).items()})
    found = []
    for (path, name, what), lines in sorted(places(now).items()):
        more = len(lines) - was[renamed.get(path, path), name, what]
        if more > 0:
            at = ", ".join(str(line) for line in lines if line)
            found.append(f"{path}{f':{at}' if at else ''}: `{name}` {what}" + (f" ({more} more than before)" if more < len(lines) else ""))
    return found


def changed_files(base: str) -> tuple[list[str], list[str], dict[str, str]]:
    """(files here, files there, new path -> old path) of what differs from `base`, uncommitted and untracked files too."""
    here, there, renamed = git("ls-files", "--others", "--exclude-standard").splitlines(), [], {}
    for line in git("diff", "--name-status", "-M", base).splitlines():
        kind, *paths = line.split("\t")
        if kind[0] != "A":
            there.append(paths[0])
        if kind[0] != "D":
            here.append(paths[-1])
        if kind[0] == "R":
            renamed[paths[1]] = paths[0]
    return here, there, renamed


def since(ref: str) -> int:
    """Print what is a problem here and wasn't where this branch left `ref`; 1 if anything is."""
    base = git("merge-base", "HEAD", ref).strip()
    here, there, renamed = changed_files(base)
    with tempfile.TemporaryDirectory() as folder:
        tree = Path(folder)
        packed = subprocess.run(["git", "archive", base], cwd=ROOT, capture_output=True, check=True).stdout
        with tarfile.open(fileobj=io.BytesIO(packed)) as archive:
            archive.extractall(tree, filter="tar")
        outputs = []
        for root, files in ((ROOT, sorted({*tracked_files(), *here})), (tree, git("ls-tree", "-r", "--name-only", base).splitlines())):
            status, output = run_layout(root)
            if status != 0 and not problems(output):
                sys.stderr.write(output[-4000:])
                print(f"layout-gate: `cargo xtask layout` failed without naming any problem, in {root}", file=sys.stderr)
                return 2
            present = [path for path in files if (root / path).is_file()]
            output += "\n" + "\n".join(stray_test_programs(present) + branch_problems(tracked_manifests(present, root)))
            outputs.append(problems(output))
        worse = [line.replace(", baseline ", ", was ") for line in compare(*outputs)[0]]
        worse += added(tracked_sources(here), tracked_sources(there, tree), renamed)
    if worse:
        print(f"layout-gate: NEW since {base[:10]}, where this branch left {ref} ({len(worse)}):", file=sys.stderr)
        print("\n".join(f"  {line}" for line in worse), file=sys.stderr)
        return 1
    print(f"layout-gate: nothing new since {base[:10]}, where this branch left {ref}")
    return 0


def main(argv: list[str]) -> int:
    args = argv[1:]
    if "--since" in args:
        return since((args[args.index("--since") + 1 :] or ["origin/main"])[0])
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
