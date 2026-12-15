#!/usr/bin/env python3 -I
"""Move a crate's tests/*.rs integration programs into modules of one program.

usage: convert.py <repo-root> <package-name> [--mode lib|integ] [--dry]

lib   : tests become `#[cfg(test)] mod tests;` of the library (src/tests/*.rs)
integ : tests become modules of one external program, tests/integration/main.rs

Only location and imports change. Anything the script can't move faithfully is
printed as MANUAL and left alone.
"""
import json, os, re, subprocess, sys, shutil

KEYWORDS = set("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while abstract become box do final macro override priv typeof unsized virtual yield try gen".split())


def sh(*a, cwd=None):
    return subprocess.run(a, cwd=cwd, check=True, capture_output=True, text=True).stdout


def ident(name):
    n = re.sub(r"\W", "_", name)
    if n[0].isdigit():
        n = "t" + n
    if n in KEYWORDS:
        n += "_"
    return n


def in_string(line, pos):
    return line[:pos].replace('\\"', "").count('"') % 2 == 1


def sub_paths(src, pattern, repl):
    """regex-substitute on code only: skips comment lines and matches after an odd number of quotes."""
    out = []
    for line in src.split("\n"):
        if line.lstrip().startswith("//"):
            out.append(line)
            continue
        def r(m):
            return m.group(0) if in_string(line, m.start()) else repl(m)
        out.append(re.sub(pattern, r, line))
    return "\n".join(out)


MOD_RE = re.compile(r"^(?P<indent>[ \t]*)(?P<attrs>(?:(?:[ \t]*///[^\n]*|#\[[^\]\n]*\])[ \t]*\n?[ \t]*)*)(?P<vis>pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+(?P<name>\w+)[ \t]*;", re.M)


TMPDIR_HELPER = """
/// What `env!("CARGO_TARGET_TMPDIR")` is to an integration test (cargo defines it for those only): `target/tmp`.
#[allow(dead_code, reason = "some of the tests that use it are behind features")]
fn target_tmpdir() -> &'static str {
    let exe = std::env::current_exe().expect("the test program's own path");
    let target = exe.ancestors().nth(3).expect("target/<profile>/deps/<test program>");
    Box::leak(target.join("tmp").to_string_lossy().into_owned().into_boxed_str())
}
"""


class Crate:
    def __init__(self, root, meta, pkg, mode):
        self.root, self.pkg, self.mode = root, pkg, mode
        self.dir = os.path.dirname(pkg["manifest_path"])
        self.tests = os.path.join(self.dir, "tests")
        self.name = pkg["name"]
        self.ident = self.name.replace("-", "_")
        self.lib = next((t for t in pkg["targets"] if any(k in ("lib", "rlib") for k in t["kind"])), None)
        self.is_bin_root = False
        if self.lib is None:
            # a binary-only crate: its tests are modules of the binary
            self.lib = next((t for t in pkg["targets"] if "bin" in t["kind"] and t["src_path"].endswith("src/main.rs")), None)
            self.is_bin_root = self.lib is not None
        self.targets = [t for t in pkg["targets"] if "test" in t["kind"]]
        self.manual = []
        self.needs_tmpdir = False
        self.needs_alloc = False
        self.helper_attrs = {}
        self.helper_users = {}
        self.helper_attr_path = {}
        self.parent_of = {}
        self.ignore = None
        self.moves = []  # (old, new, text)
        self.modules = []  # (cfgs, name)
        if mode == "lib":
            self.dest = os.path.join(self.dir, "src", "tests")
        else:
            self.dest = os.path.join(self.tests, "integration")

    def note(self, msg):
        self.manual.append(msg)
        print(f"MANUAL {self.name}: {msg}")

    # --- where a module lives -------------------------------------------------
    def crate_prefix(self, modname):
        # what `crate::` meant to a test file, in the new layout
        return f"crate::tests::{modname}::" if self.mode == "lib" else f"crate::{modname}::"

    def rewrite(self, text, modname, shared_prefix=None):
        """imports of the crate under test and `crate::` of the old test root."""
        marker = "\x00CRATE\x00"
        pre = self.crate_prefix(modname) if shared_prefix is None else shared_prefix
        text = sub_paths(text, r"(?<![\w:])crate::", lambda m: marker + pre.removeprefix("crate::"))
        if self.mode == "lib" and not self.is_bin_root:
            text = self.rewrite_crate_name(text)
        text = text.replace(marker, "crate::")
        return text

    def rewrite_crate_name(self, text):
        """`name::` -> `crate::`, but not the `name::` of a module of that name inside a `use name::{ .. name::x .. }` group."""
        pat = re.compile(r"(?<![\w:])%s::" % re.escape(self.ident))
        out, in_use = [], False
        for line in text.split("\n"):
            stripped = line.strip()
            if stripped.startswith("//"):
                out.append(line)
                continue
            if in_use:
                out.append(line)  # inside a multi-line `use`: a name here is a module of the crate
            else:
                starts_use = re.match(r"\s*(pub(\([^)]*\))?\s+)?use\s", line)
                if starts_use:
                    # only the path's head names the crate
                    head = re.search(r"use\s+(?=%s::)" % re.escape(self.ident), line)
                    out.append(line[: head.end()] + "crate::" + line[head.end() + len(self.ident) + 2:] if head else line)
                else:
                    out.append(sub_paths(line, pat.pattern, lambda m: "crate::"))
            opens = line.count("{") - line.count("}")
            if re.match(r"\s*(pub(\([^)]*\))?\s+)?use\s", line) and ";" not in line:
                in_use = True
            if in_use and ";" in line:
                in_use = False
        return "\n".join(out)

    # --- run ---------------------------------------------------------------
    def plan(self):
        tdir = self.tests
        helpers = {}  # modname -> (old file, new rel path under dest, is_dir_mod)
        mods = []  # target modules: (modname, old main file, new file rel, dir)
        ok = True
        gates = {}
        target_files = {}
        for t in self.targets:
            src = t["src_path"]
            rel = os.path.relpath(src, tdir)
            if rel.startswith(".."):
                self.note(f"target {t['name']} outside tests/: {src}")
                ok = False
                continue
            target_files[os.path.abspath(src)] = t
        # which files are used as helper modules by top-level targets
        helper_files = set()
        for t in self.targets:
            src = t["src_path"]
            if os.path.basename(src) == "main.rs" and os.path.dirname(src) != tdir:
                continue
            text = open(src).read()
            for m in MOD_RE.finditer(text):
                name = m.group("name")
                attrs = m.group("attrs") or ""
                if "macro_use" in attrs:
                    self.note(f"#[macro_use] mod {name} in {t['name']}")
                    ok = False
                    continue
                pm = re.search(r'#\[path\s*=\s*"([^"]+)"\]', attrs)
                if pm:
                    f = os.path.normpath(os.path.join(os.path.dirname(src), pm.group(1)))
                else:
                    f = os.path.join(tdir, name + ".rs")
                    if not os.path.exists(f):
                        f = os.path.join(tdir, name, "mod.rs")
                if not os.path.exists(f):
                    self.note(f"mod {name} in {t['name']} resolves to no file")
                    ok = False
                    continue
                helper_files.add((name, os.path.abspath(f), bool(pm)))
                self.helper_users.setdefault(os.path.abspath(f), set()).add(t["name"])
                if pm:
                    self.helper_attr_path[os.path.abspath(f)] = pm.group(1)
        for sub in ("examples", "benches", "src", "build.rs"):
            base = os.path.join(self.dir, sub)
            files = [base] if os.path.isfile(base) else [os.path.join(dp, f) for dp, _, fs in os.walk(base) for f in fs if f.endswith(".rs")]
            for f in files:
                if self.mode == "lib" and f.startswith(self.dest):
                    continue
                if re.search(r'(#\[path[^\]]*|include(_str|_bytes)?![^\n]*)\.\./tests/|CARGO_MANIFEST_DIR[^\n]*tests/[\w/]*\.rs', open(f).read()):
                    self.note(f"{os.path.relpath(f, self.dir)} includes a file of tests/")
                    ok = False
        self.helper_files = helper_files
        self.helper_by_file = {}
        for name, f, viapath in helper_files:
            if f in self.helper_by_file and self.helper_by_file[f][0] != name:
                self.note(f"file {f} is mod {name} and mod {self.helper_by_file[f][0]}")
                ok = False
            self.helper_by_file[f] = (name, viapath)
        self.helper_names = {}
        for f, (name, viapath) in self.helper_by_file.items():
            if name in self.helper_names and self.helper_names[name] != f:
                self.note(f"two different helper modules called {name}")
                ok = False
            self.helper_names[name] = f
        self.target_files = target_files
        return ok

    def build(self):
        tdir = self.tests
        rel_dest = lambda p: os.path.join(self.dest, p)
        mods = []
        used_names = set()
        # helpers first
        top_level = {os.path.abspath(t["src_path"]): t for t in self.targets if os.path.dirname(t["src_path"]) == tdir}
        by_name = {t["name"]: os.path.abspath(t["src_path"]) for t in self.targets}
        for name, f in sorted(self.helper_names.items()):
            viapath = self.helper_by_file[f][1]
            relp = os.path.relpath(f, tdir)
            users = self.helper_users.get(f, set())
            user = next(iter(users)) if len(users) == 1 else None
            if user and by_name.get(user) in top_level and by_name[user] != f and ".." not in self.helper_attr_path.get(f, ""):
                # used by one test file only: it stays that file's child, so `super::` still reaches the file's items
                self.parent_of[name] = ident(user)
                base = os.path.join(self.dest, ident(user))
                if viapath:
                    base = self.dest  # a `#[path]` is relative to the directory of the file that declares it
                    self.moves.append(("file", f, os.path.join(base, self.helper_attr_path[f]), name))
                elif os.path.basename(f) == "mod.rs":
                    self.moves.append(("modrs", f, os.path.join(base, name + ".rs"), name))
                else:
                    self.moves.append(("file", f, os.path.join(base, name + ".rs"), name))
                used_names.add(name)
                continue
            if os.path.basename(f) == "mod.rs" and not viapath:
                newrel = name + ".rs"  # tests/name/mod.rs -> name.rs, siblings -> name/
                self.moves.append(("modrs", f, rel_dest(newrel), name))
                self.modules.append(([], name, None))
            elif viapath:
                newrel = relp
                self.moves.append(("file", f, rel_dest(newrel), name))
                self.modules.append(([], name, relp))
            else:
                self.moves.append(("file", f, rel_dest(name + ".rs"), name))
                self.modules.append(([], name, None))
            used_names.add(name)
        for t in sorted(self.targets, key=lambda t: t["name"]):
            src = os.path.abspath(t["src_path"])
            if src in {f for f in self.helper_names.values()}:
                continue  # a helper (tests/common.rs is also an auto target)
            name = ident(t["name"])
            cfgs = []
            if t.get("required-features"):
                fs = t["required-features"]
                cfgs.append(" ".join(f'feature = "{f}"' for f in fs) if len(fs) == 1 else None)
                cfgs = [f'feature = "{fs[0]}"'] if len(fs) == 1 else ["all(" + ", ".join(f'feature = "{f}"' for f in fs) + ")"]
            if name in used_names:
                self.note(f"module name {name} used twice")
                return False
            used_names.add(name)
            if os.path.basename(src) == "main.rs" and os.path.dirname(src) != tdir:
                self.moves.append(("dirmain", src, rel_dest(name + ".rs"), name))
            else:
                self.moves.append(("file", src, rel_dest(name + ".rs"), name))
            self.modules.append((cfgs, name, None))
        return True

    def transform_file(self, kind, old, new, name):
        text = open(old).read()
        # inner cfg attrs become outer cfg on the mod line
        cfgs = []
        def take_cfg(m):
            cfgs.append(m.group(1))
            return ""
        text = re.sub(r"^#!\[cfg\((.*)\)\]\n", take_cfg, text, flags=re.M)
        # mod X; -> use super::X;
        top_level = kind in ("file", "dirmain") and (kind == "file")
        def modrepl(m):
            n = m.group("name")
            if n in self.parent_of:
                return m.group(0)
            if n in self.helper_names and kind != "dirmain":
                attrs = m.group("attrs") or ""
                attrs = re.sub(r'#\[path\s*=\s*"[^"]+"\]\s*', "", attrs).strip()
                if attrs:
                    self.helper_attrs.setdefault(n, [])
                    if attrs not in self.helper_attrs[n]:
                        self.helper_attrs[n].append(attrs)
                return f"{m.group('indent')}use super::{n};"
            return m.group(0)
        if kind in ("file", "modrs"):
            # only declarations at file level (indent 0) refer to tests/ siblings
            text = MOD_RE.sub(lambda m: modrepl(m) if m.group("indent") == "" else m.group(0), text)
        # a `use super::x;` nothing uses (the old `mod x;` was dead weight) goes
        for n in list(self.helper_names):
            line = f"use super::{n};\n"
            if line in text:
                rest = text.replace(line, "")
                if not re.search(r"(?<![\w:])%s\b" % re.escape(n), re.sub(r"//[^\n]*", "", rest)):
                    text = rest
        shared = self.crate_prefix(name)
        if name in self.parent_of:
            shared = self.crate_prefix(self.parent_of[name])
        elif kind == "modrs" or (kind == "file" and name in self.helper_names):
            shared = f"crate::tests::" if self.mode == "lib" else "crate::"
        text = self.rewrite(text, name, shared_prefix=shared)
        text = self.fix_includes(text, old, new)
        text = self.fix_tmpdir(text)
        text = self.mark_ignored(text)
        text, n = re.subn(r"^[ \t]*architect::rt::count_allocations!\(\);[ \t]*\n", "", text, flags=re.M)
        if n and self.mode == "lib":
            self.needs_alloc = True
        elif n:
            text = "architect::rt::count_allocations!();\n" + text
        return text, cfgs

    def mark_ignored(self, text):
        if not self.ignore:
            return text
        out, lines = [], text.split("\n")
        for i, l in enumerate(lines):
            out.append(l)
            if re.match(r"^\s*#\[(tokio::)?test(\(.*\))?\]\s*$", l):
                nxt = " ".join(lines[i + 1:i + 4])
                prev = " ".join(lines[max(0, i - 3):i])
                if "#[ignore" not in nxt and "#[ignore" not in prev:
                    out.append(re.match(r"^\s*", l).group(0) + f'#[ignore = "integration: {self.ignore}"]')
        return "\n".join(out)

    def fix_tmpdir(self, text):
        # CARGO_TARGET_TMPDIR is only defined for integration-test targets
        if self.mode == "lib" and 'env!("CARGO_TARGET_TMPDIR")' in text:
            self.needs_tmpdir = True
            text = text.replace('env!("CARGO_TARGET_TMPDIR")', "crate::tests::target_tmpdir()")
        return text

    def fix_includes(self, text, old, new):
        olddir, newdir = os.path.dirname(old), os.path.dirname(new)

        def r(m):
            lit = m.group(3)
            if lit.startswith("/") or "$" in lit:
                return m.group(0)
            absp = os.path.normpath(os.path.join(olddir, lit))
            return f'{m.group(1)}{m.group(2)}"{os.path.relpath(absp, newdir)}"'
        return sub_paths(text, r'\b(include_str!|include_bytes!|include!)(\(\s*)"([^"]+)"', lambda m: r(m))

    def apply(self, dry=False):
        # moves
        newmods = []
        order = []
        for kind, old, new, name in self.moves:
            text, cfgs = self.transform_file(kind, old, new, name)
            order.append((kind, old, new, name, text, cfgs))
        if dry:
            return
        os.makedirs(self.dest, exist_ok=True)
        cfg_of = {}
        for kind, old, new, name, text, cfgs in order:
            os.makedirs(os.path.dirname(new), exist_ok=True)
            sh("git", "mv", old, new, cwd=self.dir)
            open(new, "w").write(text)
            cfg_of[name] = cfgs
            base = os.path.splitext(old)[0] if kind != "modrs" else os.path.dirname(old)
            # siblings of tests/NAME/main.rs and tests/NAME/mod.rs: tests/NAME/** -> dest/NAME/**
            if kind in ("dirmain", "modrs"):
                sd = os.path.dirname(old)
                if os.path.isdir(sd):
                    for dp, dn, fn in os.walk(sd):
                        for f in sorted(fn):
                            if not f.endswith(".rs"):
                                continue
                            o = os.path.join(dp, f)
                            n = os.path.join(os.path.splitext(new)[0], os.path.relpath(o, sd))
                            os.makedirs(os.path.dirname(n), exist_ok=True)
                            sh("git", "mv", o, n, cwd=self.dir)
                            body = self.rewrite(open(n).read(), name, shared_prefix=(self.crate_prefix(name) if kind == "dirmain" else (self.crate_prefix(self.parent_of[name]) if name in self.parent_of else ("crate::tests::" if self.mode == "lib" else "crate::"))))
                            body = self.mark_ignored(self.fix_tmpdir(self.fix_includes(body, o, n)))
                            open(n, "w").write(body)
        # directory-main targets and helpers may leave other non-rs files; leave them.
        # path-based helpers' siblings (e.g. support/*.rs) move whole when declared by path
        for kind, old, new, name, text, cfgs in order:
            pass
        # module list
        lines = []
        for cfgs, name, pathattr in self.modules:
            allc = list(cfgs) + cfg_of.get(name, [])
            attr = ""
            if allc:
                attr += "#[cfg(" + (allc[0] if len(allc) == 1 else "all(" + ", ".join(allc) + ")") + ")]\n"
            if pathattr and self.mode == "lib":
                attr += f'#[path = "tests/{pathattr}"]\n'
            elif pathattr:
                attr += f'#[path = "{pathattr}"]\n'
            for a in self.helper_attrs.get(name, []):
                attr = a + "\n" + attr
            lines.append(f"{attr}mod {name};")
        self.module_lines = lines
        for dp, dn, fn in os.walk(self.tests, topdown=False):
            if not os.listdir(dp) and dp != self.tests:
                os.rmdir(dp)
        if os.path.isdir(self.tests) and not os.listdir(self.tests):
            os.rmdir(self.tests)
        self.write_root()
        self.fix_manifest()

    def write_root(self):
        decl = "\n".join(self.module_lines) + "\n"
        if self.needs_alloc:
            decl = "// One allocator for the program: counts each thread's calls, for `architect::rt::assert_no_alloc`.\narchitect::rt::count_allocations!();\n\n" + decl
        if self.needs_tmpdir:
            decl += TMPDIR_HELPER
        if self.mode == "integ":
            main = os.path.join(self.dest, "main.rs")
            # do not clobber an existing one
            if os.path.exists(main):
                open(main, "a").write(decl)
            else:
                open(main, "w").write(decl)
            return
        libp = self.lib["src_path"]
        lib = open(libp).read()
        srcdir = os.path.dirname(libp)
        tfile = os.path.join(srcdir, "tests.rs")
        tmod = os.path.join(srcdir, "tests", "mod.rs")
        if re.search(r"^\s*mod\s+tests\s*;", lib, re.M):
            f = tfile if os.path.exists(tfile) else tmod
            if not os.path.exists(f):
                self.note("lib.rs declares mod tests; but no file")
                return
            open(f, "a").write(("" if open(f).read().endswith("\n") else "\n") + decl)
        elif re.search(r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+tests\s*\{", lib, re.M):
            def ins(m):
                body = "".join("    " + l + "\n" for l in decl.splitlines())
                return m.group(0) + "\n" + body.rstrip("\n")
            lib = re.sub(r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+tests\s*\{", ins, lib, count=1, flags=re.M)
            open(libp, "w").write(lib)
        else:
            open(tfile, "w").write(decl)
            lib = lib.rstrip("\n") + "\n\n#[cfg(test)]\nmod tests;\n"
            open(libp, "w").write(lib)
        # no_std libs: the tests use std
        lib = open(libp).read()
        if re.search(r"^#!\[no_std\]\s*$", lib, re.M):
            lib = re.sub(r"^#!\[no_std\]\s*$", "#![cfg_attr(not(test), no_std)]", lib, count=1, flags=re.M)
            open(libp, "w").write(lib)

    def fix_manifest(self):
        mp = self.pkg["manifest_path"]
        s = open(mp).read()
        moved = {name for _, _, _, name in self.moves}
        tnames = {t["name"] for t in self.targets}
        out, i, lines = [], 0, s.split("\n")
        while i < len(lines):
            if lines[i].strip() == "[[test]]":
                j = i + 1
                while j < len(lines) and not lines[j].lstrip().startswith("["):
                    j += 1
                block = "\n".join(lines[i:j])
                nm = re.search(r'name\s*=\s*"([^"]+)"', block)
                if nm and nm.group(1) in tnames:
                    i = j
                    continue
            out.append(lines[i])
            i += 1
        new = "\n".join(out)
        new = re.sub(r"\n{3,}", "\n\n", new)
        if new != s:
            open(mp, "w").write(new)


def main():
    root = sys.argv[1]
    pkgname = sys.argv[2]
    mode = "lib"
    dry = "--dry" in sys.argv
    if "--mode" in sys.argv:
        mode = sys.argv[sys.argv.index("--mode") + 1]
    meta = json.load(open("/tmp/studio-meta.json"))
    pkg = next(p for p in meta["packages"] if p["name"] == pkgname and p["id"] in set(meta["workspace_members"]))
    c = Crate(root, meta, pkg, mode)
    if "--only" in sys.argv:
        keep = set(sys.argv[sys.argv.index("--only") + 1].split(","))
        c.targets = [t for t in c.targets if t["name"] in keep]
        c.pkg_all_targets = True
    if "--ignore" in sys.argv:
        c.ignore = sys.argv[sys.argv.index("--ignore") + 1]
    if mode == "lib" and not c.lib:
        c.note("no lib target")
        sys.exit(2)
    if not c.plan() or not c.build():
        sys.exit(2)
    if c.manual:
        sys.exit(2)
    c.apply(dry)
    print(f"ok {pkgname}: {len(c.moves)} files, {len(c.modules)} modules")


if __name__ == "__main__":
    main()
