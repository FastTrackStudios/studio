#!/usr/bin/env python3
"""One integration test binary per crate.

Every crate with more than one file in `tests/` gets them as modules of one
binary, `tests/it/main.rs`: `tests/<name>.rs` moves to `tests/it/<name>.rs`
and is `mod <name>;` there, so

    cargo nextest run -p <crate> -E 'test(/^<name>::/)'

selects what `cargo test -p <crate> --test <name>` did. Run it again after
adding test files to `tests/`: they move in, and `main.rs` is written again.

    python3 scripts/one-test-binary.py            # every crate in the workspace
    python3 scripts/one-test-binary.py <dir>...   # those crates
    python3 scripts/one-test-binary.py --check    # fail if a crate needs it run
    python3 scripts/one-test-binary.py --again    # write every main.rs again

What stays its own target, on purpose:

- a file declared in a `[[test]]` entry: it needs a feature (`required-features`),
  and `just test-gated` runs it on its own with that feature;
- the tests that write a generated document the docs name, run by name:
  `actions`' `coverage`, `studio-engine`'s `served` and `reference`,
  `studio`'s `showcase`, `chart-apply`'s `charts` (KEEP below).

What it changes in a moved file, so it means what it did as its own crate:

- `mod <support>;` (a folder of shared helpers, `tests/common/`) becomes
  `use crate::<support>;`, the folder moving to `tests/it/<support>/` and
  declared once in `main.rs`;
- `#[path = "x"]`, `include_str!("x")`, `include_bytes!("x")`, `include!("x")`
  with a relative path are written again relative to the file's new place
  (the same file found: a fixture is a folder further up, a helper that
  moved alongside is where it was beside it), in test files and helpers;
- `crate::<item>` naming one of the file's own top-level items becomes
  `crate::<module>::<item>` (the crate root is `main.rs` now).

A test binary that's a folder (`tests/<x>/main.rs`) becomes the module
folder `tests/it/<x>/` (its `main.rs` its `mod.rs`, every `crate::` in it
`crate::<x>::`).

A counting allocator (`architect::rt::count_allocations!();`,
`dsp_core::install_counting_allocator!();`) may be installed once per
binary: the script takes it out of the files and puts it once in
`main.rs`. Both kinds in one crate, or either beside an allocator of the
tests' own (`#[global_allocator]`), are left for a person to make one
(have the own one also count for the others: `studio-engine`'s
`no_allocation`, `signal-dsp`'s `offline`, `eq-dsp`'s `support/allocator.rs`):
the script says so and stops.

A file whose name isn't a Rust identifier (`030_compound_meter.rs`) is
`#[path = "030_compound_meter.rs"] mod _030_compound_meter;`: its tests are
still selected by `test(/030_compound_meter::/)`.
"""

import json
import keyword
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Test targets kept as their own binaries: the tests that write a generated
# document, run by name (`--test coverage`, `--test served`, `--test
# reference`, `--test showcase`, `just charts`'s `--test charts`).
KEEP = {
    "actions": {"coverage"},
    "chart-apply": {"charts"},
    "studio-engine": {"served", "reference"},
    "studio": {"showcase"},
}

RUST_KEYWORDS = {
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
    "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box",
    "do", "final", "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
}

# The macros that install a counting allocator: once per binary.
INSTALLERS = {
    "architect::rt::count_allocations!();": re.compile(r"^[ \t]*architect::rt::count_allocations!\(\);[ \t]*\n", re.M),
    "dsp_core::install_counting_allocator!();": re.compile(r"^[ \t]*dsp_core::install_counting_allocator!\(\);[ \t]*\n", re.M),
}


def strip_installers(text):
    for pattern in INSTALLERS.values():
        text = pattern.sub("", text)
    return text
MOD_DECL = re.compile(r"^(\s*)((?:pub(?:\([^)]*\))?\s+)?)mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;", re.M)
TOP_ITEM = re.compile(r"^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|enum|const|static|type|mod|trait|union)\s+([A-Za-z_][A-Za-z0-9_]*)", re.M)
RELATIVE = re.compile(r'((?:#\[path\s*=\s*|include_str!\(\s*|include_bytes!\(\s*|include!\(\s*))"((?!/)[^"]+)"')


def packages(only):
    meta = json.loads(subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    members = set(meta["workspace_members"])
    found = []
    for package in meta["packages"]:
        if package["id"] not in members:
            continue
        folder = Path(package["manifest_path"]).parent
        if only and not any(folder.resolve() == Path(o).resolve() for o in only):
            continue
        declared = set()
        for target in package["targets"]:
            if "test" in target["kind"] and target.get("required-features"):
                declared.add(Path(target["src_path"]).resolve())
        found.append((package["name"], folder, declared))
    return found


def module_name(stem):
    if stem.isidentifier() and not keyword.iskeyword(stem):
        return (f"r#{stem}" if stem in RUST_KEYWORDS else stem), None
    name = "_" + re.sub(r"[^A-Za-z0-9_]", "_", stem)
    return name, f"{stem}.rs"


def absolute(path):
    return Path(os.path.normpath(os.path.abspath(path)))


def git_mv(source, target):
    target.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["git", "mv", str(source), str(target)], cwd=ROOT, check=True)


def support_of(files, tests):
    """Shared helper modules the test files declare (`mod common;`): folders in `tests/`."""
    names = set()
    for file in files:
        for _, _, name in MOD_DECL.findall(file.read_text()):
            if (tests / name / "mod.rs").exists() or (tests / "it" / name / "mod.rs").exists():
                names.add(name)
    return names


def relocate(text, old_dir, new_dir, moved):
    """Relative paths in `text`, written for a file in `old_dir`, for one now in
    `new_dir`; `moved` maps each folder that moved to where it went."""

    def again(match):
        # Not `resolve()`: a fixture may be a link (`just assets`), and the
        # path must stay the one written, a folder further up.
        target = Path(os.path.normpath(old_dir / match.group(2)))
        for before, after in moved.items():
            if target == before or before in target.parents:
                target = after / target.relative_to(before)
                break
        return f'{match.group(1)}"{os.path.relpath(target, new_dir)}"'

    return RELATIVE.sub(again, text)


def rewrite(text, module, support, old_dir, new_dir, moved):
    def mod_line(match):
        indent, visibility, name = match.groups()
        if name in support:
            return f"{indent}{visibility}use crate::{name};"
        return match.group(0)

    text = MOD_DECL.sub(mod_line, text)
    text = relocate(text, old_dir, new_dir, moved)
    own = set(TOP_ITEM.findall(text)) - support
    if own:
        text = re.sub(r"\bcrate::([A-Za-z_][A-Za-z0-9_]*)", lambda m: f"crate::{module}::{m.group(1)}" if m.group(1) in own else m.group(0), text)
    return text


def main_rs(name, modules, support, installers):
    lines = [
        f"//! `{name}`'s integration tests, one binary (`cargo nextest run -p {name}`).",
        "//! Each module is the test file of its name: `cargo nextest run",
        f"//! -p {name} -E 'test(/^<file>::/)'` runs one file's tests.",
        "//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.",
        "",
    ]
    if installers:
        lines += ["// The counting allocator the tests' `assert_no_alloc` reads: once per", "// binary, counting only on the thread that asks."]
        lines += sorted(installers)
        lines.append("")
    for helper in sorted(support):
        lines.append(f"mod {helper};")
    if support:
        lines.append("")
    for module, path in modules:
        if path:
            lines.append(f'#[path = "{path}"]')
        lines.append(f"mod {module};")
    return "\n".join(lines) + "\n"


def convert(name, folder, declared, check):
    tests = folder / "tests"
    if not tests.is_dir():
        return False
    keep = KEEP.get(name, set())
    loose = sorted(p for p in tests.glob("*.rs") if p.resolve() not in declared and p.stem not in keep)
    folders = sorted(d for d in tests.iterdir() if d.is_dir() and d.name != "it" and (d / "main.rs").exists() and d.name not in keep)
    merged = sorted(p for p in (tests / "it").glob("*.rs") if p.name != "main.rs") if (tests / "it").is_dir() else []
    if not (loose or folders or (merged and "--again" in sys.argv)) or len(loose) + len(folders) + len(merged) < 2:
        return False
    if check:
        if loose or folders:
            print(f"{folder.relative_to(ROOT)}: {len(loose)} test file(s) outside tests/it/: run scripts/one-test-binary.py")
            return True
        return False
    sources = loose + [p for p in (tests / "it").rglob("*.rs") if p.name != "main.rs"] + [p for d in folders for p in d.rglob("*.rs")] if (tests / "it").is_dir() else loose + [p for d in folders for p in d.rglob("*.rs")]
    custom = [f for f in sources if "#[global_allocator]" in f.read_text()]
    main = tests / "it" / "main.rs"
    installers = {line for line, pattern in INSTALLERS.items() if any(pattern.search(f.read_text()) for f in sources) or (main.exists() and line in main.read_text())}
    if len(installers) > 1 or (installers and custom):
        mine = ", ".join(sorted(installers) + [str(f.relative_to(folder)) for f in custom])
        print(f"{folder.relative_to(ROOT)}: more than one allocator ({mine}): make them one by hand, then run again")
        sys.exit(1)
    support = support_of(loose + merged, tests)
    moved = {absolute(tests / helper): absolute(tests / "it" / helper) for helper in support if (tests / helper).is_dir()}
    for before, after in moved.items():
        git_mv(before, after)
        for helper in after.rglob("*.rs"):
            old_dir = before / helper.parent.relative_to(after)
            helper.write_text(relocate(helper.read_text(), old_dir, helper.parent, moved))
    for file in loose:
        target = tests / "it" / file.name
        git_mv(file, target)
        module, _ = module_name(file.stem)
        text = rewrite(target.read_text(), module.removeprefix("r#"), support, absolute(tests), absolute(target.parent), moved)
        target.write_text(strip_installers(text))
    for binary in folders:
        target = tests / "it" / binary.name
        git_mv(binary, target)
        git_mv(target / "main.rs", target / "mod.rs")
        for file in target.rglob("*.rs"):
            text = relocate(file.read_text(), absolute(binary / file.parent.relative_to(target)), absolute(file.parent), {absolute(binary): absolute(target)})
            text = re.sub(r"\bcrate::", f"crate::{binary.name}::", text)
            file.write_text(strip_installers(text))
    modules = [module_name(p.stem) for p in sorted((tests / "it").glob("*.rs")) if p.name != "main.rs"]
    modules += [(d.name, None) for d in sorted((tests / "it").iterdir()) if d.is_dir() and (d / "mod.rs").exists() and d.name not in support]
    modules.sort()
    for file in (tests / "it").rglob("*.rs"):
        if file.name != "main.rs" and installers:
            file.write_text(strip_installers(file.read_text()))
    (tests / "it" / "main.rs").write_text(main_rs(name, modules, support, installers))
    # Stage what was written too, not only the moves: a commit of the moves
    # alone has the files' old text and doesn't build.
    subprocess.run(["git", "add", "--", str(tests / "it")], cwd=ROOT, check=True)
    print(f"{folder.relative_to(ROOT)}: {len(modules)} files in one binary")
    return True


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    check = "--check" in sys.argv
    changed = [convert(name, folder, declared, check) for name, folder, declared in packages(args)]
    if check and any(changed):
        sys.exit(1)


if __name__ == "__main__":
    main()
