#!/usr/bin/env python3
"""The crates with a lot of code and no test: `just test-gaps`.

    python3 scripts/test-gaps.py              # crates of 300 lines or more with no test
    python3 scripts/test-gaps.py --lines 1000
    python3 scripts/test-gaps.py --json

A report, never red: it says where a change can break something with nothing to
notice. It reads the tracked files and compiles nothing. AGENTS.md ("Tests each
kind owes") says what a crate of each kind should have.

What counts as a test: a `#[test]` (or `#[tokio::test]` and the like), or a
conformance suite run by its macro (`carrier_conformance::suite!`). Ones in a
comment don't, and `#[ignore]`d ones don't: nothing runs them. Nor do examples
in documentation: cargo runs them, but they show how a thing is called. A crate
that has only such tests is listed, with that said beside it, and so is one
whose tests are switched off (`test = false` in its manifest).

Lines are every line of the crate's own `.rs` files, its tests and generated
code included, and not those of a crate in a folder below it. `spikes/` and
`vendor/` are left out, and so are the fakes and conformance suites: they are
test code themselves.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tomllib
from collections import Counter
from collections.abc import Iterable
from dataclasses import asdict, dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINES = 300

LEFT_OUT = re.compile(r"^(spikes|vendor)/")
TEST_CODE = {"fake", "conformance"}
# A run of attributes, so an `#[ignore]` on either side of a `#[test]` is seen with it.
ATTRIBUTES = re.compile(r"(?:^[ \t]*#\[(?:[^\]\"]|\"(?:[^\"\\]|\\.)*\")*\][ \t]*\n?)+", re.M)
IS_TEST = re.compile(r"#\[(?:\w+::)*test(?:\([^)]*\))?\]")
IS_IGNORED = re.compile(r"#\[ignore\b")
SUITE = re.compile(r"^[ \t]*(?:\w+::)*\w+_conformance::\w+!", re.M)
COMMENT = re.compile(r"^[ \t]*//.*$", re.M)
# A code block in a documentation comment, by what follows its opening fence.
DOC_BLOCK = re.compile(r"^[ \t]*//[/!] ?```([^\n`]*)\n(?:[ \t]*//[/!](?! ?```).*\n)*[ \t]*//[/!] ?```[ \t]*$", re.M)
# The words that leave a block a test cargo runs.
DOC_RUNS = {"", "rust", "should_panic", "edition2021", "edition2024"}


@dataclass(frozen=True)
class Crate:
    name: str
    folder: str
    kind: str
    lines: int
    tests: int
    ignored: int
    doc_examples: int
    off: bool

    @property
    def runs(self) -> int:
        """The tests `just test` runs, documentation examples aside."""
        return 0 if self.off else self.tests

    @property
    def note(self) -> str:
        said = [f"{self.tests} switched off in its manifest"] if self.off and self.tests else []
        said += [f"{self.ignored} ignored"] if self.ignored else []
        said += [f"{self.doc_examples} in its documentation"] if self.doc_examples else []
        return ", ".join(said)


def count_tests(source: str) -> Counter[str]:
    """How many `tests`, `ignored` tests and `doc_examples` one file's text holds."""
    found = Counter(doc_examples=sum(set(re.split(r"[,\s]+", tag.strip())) <= DOC_RUNS for tag in DOC_BLOCK.findall(source)))
    source = COMMENT.sub("", source)
    found["tests"] = len(SUITE.findall(source))
    for block in ATTRIBUTES.findall(source):
        found["ignored" if IS_IGNORED.search(block) else "tests"] += len(IS_TEST.findall(block))
    return found


def owner(path: str, folders: Iterable[str]) -> str | None:
    """The folder of the crate `path` belongs to: the deepest one that holds it."""
    held = [folder for folder in folders if not folder or path.startswith(folder + "/")]
    return max(held, key=len, default=None)


def crates(files: dict[str, str]) -> list[Crate]:
    """Every crate in `files` (path -> text of each `Cargo.toml` and `.rs` file), by folder."""
    manifests = {}
    for path, text in files.items():
        if path.rpartition("/")[2] == "Cargo.toml" and "package" in (manifest := tomllib.loads(text)):
            manifests[path.rpartition("/")[0]] = manifest
    counts: dict[str, Counter[str]] = {folder: Counter() for folder in manifests}
    for path, text in files.items():
        if path.endswith(".rs") and (folder := owner(path, manifests)) is not None:
            counts[folder] += count_tests(text)
            counts[folder]["lines"] += len(text.splitlines())
    found = []
    for folder, manifest in sorted(manifests.items()):
        package, lib, count = manifest["package"], manifest.get("lib", {}), counts[folder]
        found.append(
            Crate(
                name=package["name"],
                folder=folder,
                kind=package.get("metadata", {}).get("style", {}).get("kind", "?"),
                lines=count["lines"],
                tests=count["tests"],
                ignored=count["ignored"],
                doc_examples=0 if lib.get("doctest") is False else count["doc_examples"],
                off=lib.get("test") is False,
            )
        )
    return found


def gaps(found: list[Crate], at_least: int) -> list[Crate]:
    """The crates of `at_least` lines with no test that runs, the largest first."""
    bare = [crate for crate in found if crate.kind not in TEST_CODE and crate.lines >= at_least and not crate.runs]
    return sorted(bare, key=lambda crate: (-crate.lines, crate.name))


def report(bare: list[Crate], checked: int, at_least: int) -> str:
    total = f"{len(bare)} of {checked} crates have {at_least} lines or more and no test that runs."
    if not bare:
        return total
    wide = max(len(crate.name) for crate in bare)
    rows = [f"  {crate.lines:>6}  {crate.kind:<9} {crate.name:<{wide}}  {crate.folder}" + (f"  (tests: {crate.note})" if crate.note else "") for crate in bare]
    return "\n".join([total, "", f"  {'lines':>6}  {'kind':<9} {'crate':<{wide}}  folder", *rows])


def tracked() -> dict[str, str]:
    done = subprocess.run(["git", "ls-files", "*.rs", "Cargo.toml", "*/Cargo.toml"], cwd=ROOT, capture_output=True, text=True, check=True)
    paths = [path for path in done.stdout.splitlines() if not LEFT_OUT.match(path) and (ROOT / path).is_file()]
    return {path: (ROOT / path).read_text(errors="replace") for path in paths}


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="The crates with a lot of code and no test.")
    parser.add_argument("--lines", type=int, default=LINES, help=f"list crates of this many lines or more (default {LINES})")
    parser.add_argument("--json", action="store_true", help="the same as JSON")
    args = parser.parse_args(argv[1:])
    found = [crate for crate in crates(tracked()) if crate.kind not in TEST_CODE]
    bare = gaps(found, args.lines)
    print(json.dumps([asdict(crate) for crate in bare], indent=2) if args.json else report(bare, len(found), args.lines))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
