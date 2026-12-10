#!/usr/bin/env python3
"""Read the effect library's Luau headers: name, kind, weight, tags, song, alias target."""
import re, glob, os, json

LIB = "/run/media/Development/t3-worktrees/rewrite/ignition-default-actions/features/lighting/effects/light-effect-library/library"

def field(src, key):
    m = re.search(rf"\b{key}\s*=\s*\"([^\"]*)\"", src)
    return m[1] if m else None

def tags(src):
    m = re.search(r"\btags\s*=\s*\{([^}]*)\}", src)
    return re.findall(r"\"([^\"]+)\"", m[1]) if m else []

def main():
    out = {}
    bodies = {}
    for f in sorted(glob.glob(os.path.join(LIB, "*.luau"))):
        base = os.path.basename(f)[:-5]
        src = open(f).read()
        if base.startswith("_"):
            bodies[base[1:].replace("-", " ")] = src
            continue
        name = base.replace("-", " ")
        use = re.search(r'use\("([^"]+)"\)\(\{(.*)\}\)', src, re.S)
        e = {"file": base, "kind": field(src, "kind"), "weight": field(src, "weight"), "tags": tags(src),
             "song": field(src, "song"), "about": field(src, "about"), "family": field(src, "family"),
             "alias_of": None, "frame": "frame = function" in src, "recipe": "recipe" in src}
        if use:
            e["alias_of"] = use[1] if use[1] != name else None
            e["alias"] = field(use[2], "alias")
            e["song"] = field(use[2], "song") or e["song"]
            t = tags(use[2])
            if t: e["tags"] = t
            if not e["about"]: e["about"] = field(use[2], "about")
        out[name] = e
    for name, e in out.items():
        body = bodies.get(e["alias_of"] or name)
        if body:
            for k in ("kind", "weight", "family"):
                e[k] = e[k] or field(body, k)
            if not e["tags"]: e["tags"] = tags(body)
            if not e["about"]: e["about"] = field(body, "about")
            e["frame"] = e["frame"] or "frame = function" in body
    json.dump(out, open("/tmp/recital-analysis/libmeta.json", "w"), indent=1)
    return out

if __name__ == "__main__":
    out = main()
    for n, e in out.items():
        print(f"{n:22} {str(e['kind']):11} {str(e['weight']):7} {','.join(e['tags']):38} song={e['song'] or '-':22} alias_of={e['alias_of'] or '-'}")
