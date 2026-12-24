#!/usr/bin/env python3
"""How many outside packages `Cargo.lock` holds, held to a committed budget: it may shrink, never grow unnoticed.

Every outside package is compiled on every machine that builds from cold, and a
package in several versions is compiled once for each. `lockfile-budget.txt`
records two numbers, and this fails when either is higher:

  * the packages that aren't ours (a crate of this workspace costs nothing here), and
  * the names among them that are there more than once: two versions, or one
    version from two sources.

It also records those names with how many copies each has. They are not a limit:
they are there so that a red run can say which ones are new.

    python3 scripts/lockfile-budget.py                          check (`just lockfile-budget`); compiles nothing
    python3 scripts/lockfile-budget.py --record                 write the budget (refuses a higher one)
    python3 scripts/lockfile-budget.py --record --allow-worse   raise it: say why in the pull request

`--lock FILE` and `--budget FILE` read others (the tests use them). The budget
is one entry a line, `<count><TAB><name>`, the two numbers first.
"""

from __future__ import annotations

import argparse
import sys
import tomllib
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOCK = ROOT / "Cargo.lock"
BUDGET = ROOT / "lockfile-budget.txt"

# The two numbers' names in the file: a package can't be called these (it has no spaces).
PACKAGES = "outside packages"
REPEATED = "names there more than once"
HEADER = (
    "# What Cargo.lock may hold: scripts/lockfile-budget.py fails when either of the first two numbers is higher.\n"
    "# It only goes down: `just lockfile-budget --record` after removing some. The names under them say which are\n"
    "# there more than once, and how often. Format: count<TAB>name.\n"
)


@dataclass(frozen=True)
class Count:
    packages: int
    copies: dict[str, int]  # each name that's there more than once, and how often

    @property
    def repeated(self) -> int:
        return len(self.copies)


def outside(lock: str) -> dict[str, list[tuple[str, str]]]:
    """Name -> (version, source) of each package in a lockfile that isn't the workspace's own."""
    found: dict[str, list[tuple[str, str]]] = defaultdict(list)
    for package in tomllib.loads(lock).get("package", []):
        if "source" in package:
            found[package["name"]].append((package["version"], package["source"]))
    return dict(found)


def count(packages: dict[str, list[tuple[str, str]]]) -> Count:
    return Count(sum(map(len, packages.values())), {name: len(copies) for name, copies in packages.items() if len(copies) > 1})


def render(now: Count) -> str:
    rows = [(now.packages, PACKAGES), (now.repeated, REPEATED), *((copies, name) for name, copies in sorted(now.copies.items()))]
    return HEADER + "".join(f"{number}\t{name}\n" for number, name in rows)


def read(text: str) -> Count:
    rows = {name: int(number) for number, _, name in (line.partition("\t") for line in text.splitlines() if line and not line.startswith("#"))}
    packages, repeated = rows.pop(PACKAGES), rows.pop(REPEATED)
    if repeated != len(rows):
        raise ValueError(f"it says {repeated} names and lists {len(rows)}: record it again rather than edit it")
    return Count(packages, rows)


def described(name: str, copies: list[tuple[str, str]]) -> str:
    """`syn: 1.0.1, 2.0.4`, with where each comes from when a version is there twice."""
    versions = [version for version, _ in copies]
    twice = len(set(versions)) < len(versions)
    return f"{name}: " + ", ".join(f"{version} ({source.split('#')[0]})" if twice else version for version, source in sorted(copies))


def grown(now: Count, budget: Count) -> list[str]:
    """What is over the budget, a line for each number."""
    return [
        f"{have} {what}, the budget is {may}"
        for what, have, may in ((PACKAGES, now.packages, budget.packages), (REPEATED, now.repeated, budget.repeated))
        if have > may
    ]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Cargo.lock's outside packages, held to a committed budget.")
    parser.add_argument("--record", action="store_true", help="write the budget (refuses a higher one)")
    parser.add_argument("--allow-worse", action="store_true", help="with --record: let it go up")
    parser.add_argument("--lock", type=Path, default=LOCK)
    parser.add_argument("--budget", type=Path, default=BUDGET)
    args = parser.parse_args(argv[1:])

    packages = outside(args.lock.read_text())
    now = count(packages)
    if not args.budget.exists() and not args.record:
        print(f"lockfile-budget: no {args.budget.name}; run with --record", file=sys.stderr)
        return 2
    try:
        budget = read(args.budget.read_text()) if args.budget.exists() else now
    except (KeyError, ValueError) as why:
        if not args.record:
            print(f"lockfile-budget: {args.budget.name} doesn't read: {why}", file=sys.stderr)
            return 2
        if not args.allow_worse:
            print(f"lockfile-budget: {args.budget.name} doesn't read ({why}), so it can't be compared: --record --allow-worse writes it anew", file=sys.stderr)
            return 2
        budget = now
    over = grown(now, budget)

    if over and not (args.record and args.allow_worse):
        print("lockfile-budget: " + ("refusing to record a higher budget" if args.record else "OVER the budget") + ":", file=sys.stderr)
        for line in over:
            print(f"  {line}", file=sys.stderr)
        more = [name for name, copies in now.copies.items() if copies > budget.copies.get(name, 1)]
        if more:
            print("There more often than before:", file=sys.stderr)
            print("\n".join(f"  {described(name, packages[name])}" for name in sorted(more)), file=sys.stderr)
        print("`git diff origin/main -- Cargo.lock` shows what came in, `cargo tree -i <name>@<version>` who asks for it.", file=sys.stderr)
        print("If it's needed: `just lockfile-budget --record --allow-worse`, and say why in the pull request.", file=sys.stderr)
        return 1

    said = f"{now.packages} {PACKAGES}, {now.repeated} {REPEATED}"
    if args.record:
        args.budget.write_text(render(now))
        print(f"lockfile-budget: recorded {said}")
        return 0
    print(f"lockfile-budget: ok, {said}")
    if now.packages < budget.packages or now.repeated < budget.repeated:
        print(f"Under the budget ({budget.packages} and {budget.repeated}): lower it with `just lockfile-budget --record`.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
