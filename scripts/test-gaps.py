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
that has only such tests is listed, with that said beside it. So is one whose
tests are all in targets cargo doesn't run them in: one with `test = false` in
its manifest, or an example or a bench without `test = true`.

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
# The folders whose files (or folders) are each a target of their own, and the kind of target.
FOLDERS = {"tests": "test", "examples": "example", "benches": "bench"}
# One attribute: a `]` in a string, or closing brackets inside it, doesn't end it.
ATTRIBUTE = r"#\[(?:[^\[\]\"]|\"(?:[^\"\\]|\\.)*\"|\[[^\[\]]*\])*\]"
COMMENT = r"//[^\n]*|/\*[\s\S]*?\*/"
# Every attribute of one item, with the blank lines and comments between them, so an `#[ignore]` is seen with its `#[test]`.
ATTRIBUTES = re.compile(rf"^[ \t]*{ATTRIBUTE}(?:(?:\s|{COMMENT})*{ATTRIBUTE})*", re.M)
TOKEN = re.compile(rf"{COMMENT}|({ATTRIBUTE})")
IS_TEST = re.compile(r"#\[\s*(?:\w+::)*test\s*[\](]")
IS_IGNORED = re.compile(r"#\[\s*ignore\b")
SUITE = re.compile(r"^[ \t]*(?:\w+::)*\w+_conformance::\w+!", re.M)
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
    tests: int  # the ones that run
    switched_off: int
    ignored: int
    doc_examples: int

    @property
    def note(self) -> str:
        said = [f"{self.switched_off} in targets that don't run them"] if self.switched_off else []
        said += [f"{self.ignored} ignored"] if self.ignored else []
        said += [f"{self.doc_examples} in its documentation"] if self.doc_examples else []
        return ", ".join(said)


def count_tests(source: str) -> Counter[str]:
    """How many `tests`, `ignored` tests and `doc_examples` one file's text holds."""
    found = Counter(doc_examples=sum(set(re.split(r"[,\s]+", tag.strip())) <= DOC_RUNS for tag in DOC_BLOCK.findall(source)))
    found["tests"] = len(SUITE.findall(source))
    for item in ATTRIBUTES.finditer(source):
        attributes = [attribute for attribute in TOKEN.findall(item.group()) if attribute]
        ignored = any(IS_IGNORED.match(attribute) for attribute in attributes)
        found["ignored" if ignored else "tests"] += sum(bool(IS_TEST.match(attribute)) for attribute in attributes)
    return found


def target(manifest: dict[str, object], path: str, has_library: bool) -> tuple[str, dict[str, object]]:
    """The cargo target a file belongs to (`path` from its crate's folder): its kind, and its table in the manifest.

    The one it's the root of, or whose folder it's in. Any other file is the library's, or the main binary's when
    the crate has no library.
    """
    for kind in ("bin", *FOLDERS.values()):
        for table in manifest.get(kind, []):
            if table.get("path") == path:
                return kind, table
    parts = path.split("/")
    if parts[0] in FOLDERS and len(parts) > 1:
        kind, name = FOLDERS[parts[0]], parts[1].removesuffix(".rs")
    elif parts[:2] == ["src", "bin"]:
        kind, name = "bin", parts[2].removesuffix(".rs")
    elif has_library and path != "src/main.rs":
        return "lib", manifest.get("lib", {})
    else:
        main = [table for table in manifest.get("bin", []) if table.get("path") == "src/main.rs"]
        kind, name = "bin", main[0]["name"] if main else manifest["package"]["name"]
    return kind, next((table for table in manifest.get(kind, []) if table.get("name") == name), {})


def runs_tests(manifest: dict[str, object], path: str, has_library: bool) -> bool:
    """Whether `cargo test` runs the tests in a file: each target's table may say, and only examples and benches default to no."""
    kind, table = target(manifest, path, has_library)
    return bool(table.get("test", kind not in ("example", "bench")))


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
    libraries = {folder for folder, manifest in manifests.items() if "lib" in manifest or f"{folder}/src/lib.rs".lstrip("/") in files}
    counts: dict[str, Counter[str]] = {folder: Counter() for folder in manifests}
    for path, text in files.items():
        if path.endswith(".rs") and (folder := owner(path, manifests)) is not None:
            here = count_tests(text)
            if not runs_tests(manifests[folder], path[len(folder) :].lstrip("/"), folder in libraries):
                here["switched_off"] = here.pop("tests")
            counts[folder] += here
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
                switched_off=count["switched_off"],
                ignored=count["ignored"],
                doc_examples=0 if lib.get("doctest") is False else count["doc_examples"],
            )
        )
    return found


def gaps(found: list[Crate], at_least: int) -> list[Crate]:
    """The crates of `at_least` lines with no test that runs, the largest first."""
    bare = [crate for crate in found if crate.kind not in TEST_CODE and crate.lines >= at_least and not crate.tests]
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
