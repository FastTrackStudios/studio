#!/usr/bin/env python3
"""Run every test in the workspace and write TESTS.md at the repository root.

    python3 scripts/tests-md.py              # run the workspace's tests, write TESTS.md
    python3 scripts/tests-md.py --only a,b   # rerun packages a and b, keep the rest
    python3 scripts/tests-md.py --from-logs  # write TESTS.md from the last run's results
    python3 scripts/tests-md.py --each-alone # check every package on its own (`just each-alone`)
    python3 scripts/tests-md.py --gated      # run only the tests behind features (`just test-gated`)

Run it in the dev shell (`just tests-md`). It runs the tests the plain cargo
way, `cargo test --workspace --no-fail-fast` (libraries, binaries, integration
tests, examples and doc tests, each as its manifest says: a target with
`test = false` or `doctest = false` is left out, and TESTS.md lists those),
then `cargo test --workspace --bench '*' --no-fail-fast` (the bench targets
in test mode, each compiled and run once; `--benches` would also run every
library's unit tests again, as a library is a bench target by default, and
past its manifest's `test = false`). Features are unified as in any
workspace build. Each test binary is put to its package by the path
cargo built it at (`--no-run --message-format=json`), each doc-test section
by its library's name. The logs and the results are kept in
target/tests-md/, so `--only` reruns a few packages and keeps the rest.

`--each-alone` (it needs room: about 75 GiB of new build output for the
whole workspace, and it stops under 40 GiB free) checks every package on its own,
`cargo check -p <package> --all-targets`, one at a time: a package that only
builds because another package in the workspace switches a feature of a
shared dependency on fails here (its manifest must name the feature itself).
Its results go in target/tests-md/each-alone.json and TESTS.md.

A test target that names `required-features` in its manifest (the effects'
`-view` crates: their parameter round trips need the plug-in shell, which
the views' default build doesn't carry) is skipped by a plain `cargo test`.
So after the workspace run, each package that has such targets is run once
more on its own, `cargo test -p <package> --features <theirs> --test <each>`
(on its own, so the features don't spread to the rest of the workspace),
and its results are added to the package's counts. The list is read from
the manifests every time: a target gated later is run without anyone
adding it anywhere. A package keeps one out, with why, in its manifest:
`[package.metadata.tests-md.not-run] <test> = "<why>"` (a library mount, a
feature not carried); TESTS.md lists those.

TESTS.md says, per package, how many tests passed, failed and were ignored;
then every failure with its first error line; then every `#[ignore]` in the
sources with its reason, grouped by what it waits on.
"""

import json
import tomllib
import os
import re
import shutil
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOGS = ROOT / "target" / "tests-md"

TIMEOUT = 4 * 60 * 60  # seconds the whole run may take
# Free space `--each-alone` keeps on the drive: checking 308 packages alone
# grew this worktree's target by about 75 GiB and filled a shared drive.
FREE_FLOOR = 40 * 2**30

def packages():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    out = []
    for p in meta["packages"]:
        libs = [t["name"].replace("-", "_") for t in p["targets"] if set(t["kind"]) & {"lib", "rlib", "proc-macro"}]
        rel = str(Path(p["manifest_path"]).parent.relative_to(ROOT))
        out.append({"name": p["name"], "dir": rel, "libs": libs})
    return sorted(out, key=lambda p: p["dir"])

def run(cmd):
    try:
        # One stream, in order: cargo says which binary runs on stderr and
        # the binary's results go to stdout.
        r = subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=TIMEOUT)
        return r.stdout
    except subprocess.TimeoutExpired as e:
        out = e.stdout.decode(errors="replace") if isinstance(e.stdout, bytes) else (e.stdout or "")
        return out + f"\n[tests-md] TIMED OUT after {TIMEOUT} s\n"

def executables(selection):
    """Each test binary's path, to the package it's of."""
    out = subprocess.run(["cargo", "test", *selection, "--all-targets", "--no-run", "--message-format=json"],
                         cwd=ROOT, capture_output=True, text=True).stdout
    owners = {}
    for line in out.splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") == "compiler-artifact" and msg.get("executable"):
            owners[os.path.basename(msg["executable"])] = msg["package_id"]
    return owners

SECTION = re.compile(r"^\s+(Running) .*\((.+?)\)\s*$|^\s+(Doc-tests) (\S+)\s*$", re.M)

def sections(log):
    """The log cut at each test binary's start: (kind, key, text)."""
    marks = list(SECTION.finditer(log))
    for i, m in enumerate(marks):
        end = marks[i + 1].start() if i + 1 < len(marks) else len(log)
        if m.group(1):
            yield "bin", os.path.basename(m.group(2)), log[m.start():end]
        else:
            yield "doc", m.group(4), log[m.start():end]

def package_of_id(package_id, pkgs):
    """`path+file:///…/dir#name@0.1.0` or `…/dir#0.1.0`: the package whose folder it is."""
    path = package_id.split("#")[0].removeprefix("path+file://")
    for p in pkgs:
        if str((ROOT / p["dir"]).resolve()) == path:
            return p["name"]
    return None

def not_run(manifest):
    """The gated targets a manifest keeps out of the run, with why."""
    return manifest.get("package", {}).get("metadata", {}).get("tests-md", {}).get("not-run", {})

def gated(pkgs, only=None):
    """Each package's test targets behind `required-features`: (package,
    the features they need, their names), less those it keeps out."""
    out = []
    for p in pkgs:
        if only is not None and p["name"] not in only:
            continue
        manifest = tomllib.loads((ROOT / p["dir"] / "Cargo.toml").read_text())
        kept_out = not_run(manifest)
        tests = [t for t in manifest.get("test", []) if t.get("required-features") and t["name"] not in kept_out]
        if tests:
            features = sorted({f for t in tests for f in t["required-features"]})
            out.append((p["name"], features, [t["name"] for t in tests]))
    return out

def run_gated(pkgs, only=None):
    """Run every gated target, a package at a time: its log, and per package."""
    log, per = "", defaultdict(str)
    for name, features, tests in gated(pkgs, only):
        cmd = ["cargo", "test", "-p", name, "--features", ",".join(features), "--no-fail-fast"]
        for test in tests:
            cmd += ["--test", test]
        out = "$ " + " ".join(cmd) + "\n" + run(cmd)
        log += out + "\n"
        per[name] += out
    return log, per

def run_tests(selection, pkgs):
    owners = executables(selection)
    log = "$ cargo test " + " ".join(selection) + " --no-fail-fast\n"
    log += run(["cargo", "test", *selection, "--no-fail-fast"])
    log += "\n$ cargo test " + " ".join(selection) + " --bench '*' --no-fail-fast\n"
    log += run(["cargo", "test", *selection, "--bench", "*", "--no-fail-fast"])
    by_lib = {lib: p["name"] for p in pkgs for lib in p["libs"]}
    per = defaultdict(str)
    for kind, key, text in sections(log):
        if kind == "bin":
            owner = owners.get(key)
            name = package_of_id(owner, pkgs) if owner else None
        else:
            name = by_lib.get(key)
        per[name or "(unknown)"] += text
    # A target that didn't build stops the run before its section: keep the
    # build errors under the packages they name.
    for m in re.finditer(r"^error: could not compile `([^`]+)`.*$", log, re.M):
        per[m.group(1)] += "\n" + m.group(0) + "\n"
    if "[tests-md] TIMED OUT" in log:
        per["(the run)"] += "\n[tests-md] TIMED OUT\n"
    return log, per

RESULT = re.compile(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored")

def parse(log):
    passed = failed = ignored = 0
    for m in RESULT.finditer(log):
        passed += int(m.group(1)); failed += int(m.group(2)); ignored += int(m.group(3))
    failures = []
    # A test's own failure: its "---- name stdout ----" block's first panic line.
    for m in re.finditer(r"^---- (.+?) stdout ----\n(.*?)(?=^---- |^failures:|\Z)", log, re.S | re.M):
        name, body = m.group(1), m.group(2)
        first = ""
        lines = body.splitlines()
        for i, line in enumerate(lines):
            if "panicked at" in line:
                message = lines[i + 1].strip() if i + 1 < len(lines) else ""
                first = f"{line.split('panicked at', 1)[1].strip().rstrip(':')}: {message}"
                break
            if line.startswith("error") or "error[" in line:
                first = line.strip(); break
        if not first:
            first = next((l.strip() for l in lines if l.strip()), "")
        failures.append((name.strip(), first[:300]))
    # A target that didn't build, or a run that timed out.
    for m in re.finditer(r"^error: could not compile `[^`]+` \(([^)]+)\).*$", log, re.M):
        failures.append(("(build)", f"{m.group(1)} doesn't build: {m.group(0)[7:200]}"))
        failed += 1
    if "[tests-md] TIMED OUT" in log:
        failures.append(("(timeout)", f"the run took more than {TIMEOUT} s"))
        failed += 1
    return passed, failed, ignored, failures

# `#[ignore]` and `#[ignore = "..."]`, and the test it's on.
IGNORE = re.compile(r'#\[ignore(?:\s*=\s*"((?:[^"\\]|\\.)*)")?\s*\]')
FN = re.compile(r"\bfn\s+(\w+)")

GROUPS = [
    ("needs private or large data (a corpus, media, a library not in the repo)", r"corpus|media|private|commercial|not redistributable|library|samples? (on|in)|kontakt|\.nki|dataset|recording|fixture.*(missing|absent|not in)|local file|user's|home|~/|on disk|download|weights|model"),
    ("needs a device (audio, MIDI, display, a GPU)", r"device|hardware|sound ?card|audio (output|interface)|midi (port|device)|display|window|gpu|wayland|x11|screen"),
    ("needs the reference renders or the old engine", r"reference|old engine|6985ad98f|renders?"),
    ("needs the network or a server", r"network|server|http|internet|online|socket"),
    ("a speed, a benchmark or a long run: run on purpose", r"speed|bench|perf|baseline|slow|long|minutes|seconds|stress|soak|wall clock|timing|release"),
    ("waits on something not built yet", r"wait|until|not (yet )?(built|implemented|ported|served)|todo|later|pending|blocked|missing"),
]

def ignores():
    found = []
    for dirpath, dirnames, files in os.walk(ROOT):
        rel = Path(dirpath).relative_to(ROOT)
        if rel.parts and rel.parts[0] in ("target", ".git", "spikes", "node_modules", ".devenv", ".direnv"):
            dirnames[:] = []; continue
        for f in files:
            if not f.endswith(".rs"):
                continue
            path = Path(dirpath) / f
            text = path.read_text(errors="replace")
            for m in IGNORE.finditer(text):
                line_start = text.rfind("\n", 0, m.start()) + 1
                if text[line_start:m.start()].lstrip().startswith("//"):
                    continue  # the words in a comment, not the attribute
                line = text.count("\n", 0, m.start()) + 1
                after = FN.search(text, m.end())
                name = after.group(1) if after else "?"
                found.append((str(path.relative_to(ROOT)), line, name, (m.group(1) or "").replace('\\"', '"')))
    return found

def switched_off():
    """`test = false` / `doctest = false` in a workspace manifest, with the
    comment lines just above the table it's in, if any."""
    out = []
    for p in packages():
        manifest = ROOT / p["dir"] / "Cargo.toml"
        lines = manifest.read_text().splitlines()
        for i, line in enumerate(lines):
            m = re.match(r"\s*(test|doctest)\s*=\s*false", line)
            if not m:
                continue
            j = i
            while j > 0 and not lines[j].lstrip().startswith("["):
                j -= 1
            table = lines[j].strip() if lines[j].lstrip().startswith("[") else "[package]"
            notes = []
            k = j - 1
            while k >= 0 and lines[k].lstrip().startswith("#"):
                notes.insert(0, lines[k].lstrip("# ").strip()); k -= 1
            out.append((f"{p['dir']}/Cargo.toml", f"{table} {m.group(1)} = false", " ".join(notes)[:200]))
    return out

def group_of(reason):
    if not reason.strip():
        return "no reason given"
    low = reason.lower()
    for title, pattern in GROUPS:
        if re.search(pattern, low):
            return title
    return "other"

def write(results, pkgs):
    total = [0, 0, 0]
    lines = ["# Tests", "",
             "Generated by `scripts/tests-md.py` (`just tests-md`): `cargo test --workspace --no-fail-fast` "
             "(the same tests `just test-all` runs under nextest, one integration binary per crate, doc tests included) and `--bench '*'` (the bench targets in test mode), each test binary "
             "put to its package; then each package's test targets behind `required-features`, run with those features "
             "(`just test-gated`), added to its counts. Don't edit by hand.", ""]
    rows = []
    for p in pkgs:
        r = results.get(p["name"])
        if r is None:
            # No test binary at all: no tests, or all switched off (listed below).
            rows.append(f"| `{p['name']}` | `{p['dir']}` | 0 | 0 | 0 |")
            continue
        passed, failed, ignored, _ = r
        total[0] += passed; total[1] += failed; total[2] += ignored
        rows.append(f"| `{p['name']}` | `{p['dir']}` | {passed} | {failed} | {ignored} |")
    lines += [f"**{len(rows)} packages; {total[0]} passed, {total[1]} failed, {total[2]} ignored.**", "",
              "## By package", "", "| package | folder | passed | failed | ignored |", "|---|---|---|---|---|"] + rows
    kept_out = [(p["name"], test, why) for p in pkgs
                for test, why in not_run(tomllib.loads((ROOT / p["dir"] / "Cargo.toml").read_text())).items()]
    if kept_out:
        lines += ["", "## Gated tests not run", "",
                  "Test targets behind `required-features` that their package keeps out of this run "
                  "(`[package.metadata.tests-md.not-run]`), with why.", ""]
        lines += [f"- `{name}` `{test}`: {why}" for name, test, why in kept_out]
    lines += ["", "## Failures", ""]
    any_failure = False
    for p in pkgs:
        r = results.get(p["name"])
        if not r or not r[3]:
            continue
        any_failure = True
        lines.append(f"### `{p['name']}`")
        lines.append("")
        for name, first in r[3]:
            lines.append(f"- `{name}`: {first.replace('|', '/')}")
        lines.append("")
    if not any_failure:
        lines += ["None.", ""]
    alone_file = LOGS / "each-alone.json"
    if alone_file.exists():
        alone = json.loads(alone_file.read_text())
        bad = sorted((k, v) for k, v in alone.items() if v)
        lines += ["## Each package on its own", "",
                  f"`just each-alone` (`cargo check -p <package> --all-targets`, one at a time): {len(alone)} checked, "
                  f"{len(bad)} don't build alone.", ""]
        lines += [f"- `{k}`: {v[0].replace('|', '/')}" for k, v in bad] or ["Every one builds alone."]
        lines.append("")
    off = switched_off()
    lines += ["## Targets whose tests are switched off", "",
              "A target with `test = false` or `doctest = false` in its manifest isn't run by `cargo test`; each, with "
              "the comment above it.", ""]
    lines += [f"- `{path}`: {what}" + (f" ({why})" if why else "") for path, what, why in off] or ["None."]
    lines.append("")
    found = ignores()
    by_group = defaultdict(list)
    for item in found:
        by_group[group_of(item[3])].append(item)
    lines += ["## Ignored tests, by why", "", f"{len(found)} `#[ignore]`s in the sources.", ""]
    order = [g for g, _ in GROUPS] + ["other", "no reason given"]
    for group in order:
        items = by_group.get(group)
        if not items:
            continue
        lines += [f"### {group} ({len(items)})", ""]
        for path, line, name, reason in sorted(items):
            lines.append(f"- `{path}:{line}` `{name}`: {reason or '(no reason)'}")
        lines.append("")
    (ROOT / "TESTS.md").write_text("\n".join(lines).rstrip() + "\n")
    print(f"TESTS.md: {len(rows)} packages, {total[0]} passed, {total[1]} failed, {total[2]} ignored")

def each_alone(pkgs, only=None):
    """`cargo check -p <package> --all-targets` for each package, alone."""
    saved = LOGS / "each-alone.json"
    found = json.loads(saved.read_text()) if saved.exists() else {}
    for i, p in enumerate(pkgs, 1):
        if only and p["name"] not in only:
            continue
        # Each package alone builds its dependencies with its own features:
        # new artifacts every time. Stop before the drive fills (it's shared).
        free = shutil.disk_usage(ROOT).free
        if free < FREE_FLOOR:
            print(f"stopping: {free // 2**30} GiB free, under the {FREE_FLOOR // 2**30} GiB floor; "
                  f"rerun with --only for the rest after clearing target/ (cargo clean)", flush=True)
            break
        print(f"[{i}/{len(pkgs)}] {p['name']}", flush=True)
        out = run(["cargo", "check", "-p", p["name"], "--all-targets"])
        errors = [m.group(0)[:300] for m in re.finditer(r"^error(\[E\d+\])?: (?!could not compile|aborting).+$", out, re.M)]
        failed = bool(re.search(r"^error: could not compile", out, re.M)) or "[tests-md] TIMED OUT" in out
        found[p["name"]] = errors[:3] if failed else []
        (LOGS / f"alone-{p['name']}.log").write_text(out)
        saved.write_text(json.dumps(found))
    bad = {k: v for k, v in found.items() if v}
    print(f"each alone: {len(found)} checked, {len(bad)} don't build alone")
    for k, v in sorted(bad.items()):
        print(f"  {k}: {v[0] if v else ''}")

def main():
    args = sys.argv[1:]
    if "--gated" in args:
        log, per = run_gated(packages())
        bad = 0
        for name, text in sorted(per.items()):
            passed, failed, ignored, failures = parse(text)
            bad += failed + text.count("error: could not compile")
            print(f"{name}: {passed} passed, {failed} failed, {ignored} ignored")
            for test, first in failures:
                print(f"  FAILED {test}: {first}")
        (LOGS.mkdir(parents=True, exist_ok=True), (LOGS / "_gated.log").write_text(log))
        sys.exit(1 if bad else 0)
    if "--each-alone" in args:
        LOGS.mkdir(parents=True, exist_ok=True)
        only = set(args[args.index("--only") + 1].split(",")) if "--only" in args else None
        each_alone(packages(), only)
        return
    only = args[args.index("--only") + 1].split(",") if "--only" in args else None
    LOGS.mkdir(parents=True, exist_ok=True)
    pkgs = packages()
    saved = LOGS / "results.json"
    results = json.loads(saved.read_text()) if saved.exists() else {}
    if "--from-logs" not in args:
        selection = ["--workspace"] if only is None else [x for name in only for x in ("-p", name)]
        print("running", " ".join(selection), flush=True)
        log, per = run_tests(selection, pkgs)
        gated_log, gated_per = run_gated(pkgs, only)
        log += "\n" + gated_log
        for name, text in gated_per.items():
            per[name] += "\n" + text
        (LOGS / ("_run.log" if only is None else "_only.log")).write_text(log)
        if only is None:
            results = {}
        else:
            for name in only:
                results.pop(name, None)
        for name, text in per.items():
            (LOGS / f"pkg-{name}.log").write_text(text)
            results[name] = parse(text)
        saved.write_text(json.dumps(results))
    write({k: tuple(v) for k, v in results.items()}, pkgs)

if __name__ == "__main__":
    main()
