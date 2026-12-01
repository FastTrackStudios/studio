"""Old Studio's golden vocabulary and buses (golden.json, written by the
extractor in dump/) as Styx: the `groups`, `metadata` and `buses` sections
of golden.styx. The mix rules are written by hand below them."""
import json
import re
import sys

d = json.load(open(sys.argv[1]))
paths = {tuple(p["path"]): p for p in d["paths"]}
BARE = re.compile(r"^[A-Za-z0-9_.+#&'!?%*:;~^$\[\]|-][A-Za-z0-9_.+#&'!?%*:;~^$\[\]|<>-]*$")


def q(s):
    s = str(s)
    if BARE.match(s) and not s.startswith(("<", "-", "//")) and s not in ("true", "false"):
        return s
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def seq(items):
    return "(" + " ".join(q(i) for i in items) + ")"


def snake(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


out = []


def line(depth, text):
    out.append("    " * depth + text)


def group(g, path, depth, field=False, key=""):
    path = path + [g["name"]]
    info = paths.get(tuple(path), {})
    line(depth, key + "@group{")
    d1 = depth + 1
    line(d1, f"name {q(g['name'])}")
    if g["prefix"]:
        line(d1, f"prefix {q(g['prefix'])}")
    if not g["inherit_prefix"]:
        line(d1, "inherit-prefix false")
    if g["blocked_prefixes"]:
        line(d1, f"blocked-prefixes {seq(g['blocked_prefixes'])}")
    if g["patterns"]:
        line(d1, f"patterns {seq(g['patterns'])}")
    if g["negative_patterns"]:
        line(d1, f"exclude {seq(g['negative_patterns'])}")
    if g["priority"]:
        line(d1, f"priority {g['priority']}")
    if g["requires_parent_match"]:
        line(d1, "requires-parent-match true")
    if g["transparent"]:
        line(d1, "transparent true")
    if g["metadata_only"]:
        line(d1, "metadata-only true")
    if g["nest_secondary_mics"]:
        line(d1, "nest-secondary-mics true")
    if not field:
        if info.get("color"):
            line(d1, f"color \"{info['color']}\"")
        if info.get("icon"):
            line(d1, f"icon {q(json.loads(info['icon']).removesuffix('.png'))}")
        if info.get("bus"):
            line(d1, f"bus {q(info['bus'])}")
        if info.get("band"):
            line(d1, f"band {q(info['band'])}")
    if g["metadata_fields"]:
        line(d1, f"uses {seq(g['metadata_fields'])}")
    if g["field_default_values"]:
        pairs = [f"{{field {q(k)}, value {q(v)}}}" for k, v in sorted(g["field_default_values"].items())]
        line(d1, f"defaults ({' '.join(pairs)})")
    if g["field_grouping_strategies"]:
        pairs = [f"{{field {q(k)}, strategy {q(v)}}}" for k, v in sorted(g["field_grouping_strategies"].items())]
        line(d1, f"grouping ({' '.join(pairs)})")
    if g["field_value_descriptors"]:
        line(d1, "descriptors (")
        for field_name, values in sorted(g["field_value_descriptors"].items()):
            line(d1 + 1, "{")
            line(d1 + 2, f"field {q(field_name)}")
            line(d1 + 2, "values (")
            for v in values:
                parts = [f"name {q(v['value'])}"]
                if v["patterns"]:
                    parts.append(f"patterns {seq(v['patterns'])}")
                if v["negative_patterns"]:
                    parts.append(f"exclude {seq(v['negative_patterns'])}")
                line(d1 + 3, "{" + ", ".join(parts) + "}")
            line(d1 + 2, ")")
            line(d1 + 1, "}")
        line(d1, ")")
    if g["tagged_collection"]:
        group(g["tagged_collection"], path, d1, field=True, key="collection ")
    fields = [c for c in g["groups"] if snake(c["name"]) in g["metadata_fields"]]
    children = [c for c in g["groups"] if snake(c["name"]) not in g["metadata_fields"]]
    if fields:
        line(d1, "fields (")
        for c in fields:
            group(c, path, d1 + 1, field=True)
        line(d1, ")")
    if children:
        line(d1, "groups (")
        for c in children:
            group(c, path, d1 + 1)
        line(d1, ")")
    line(depth, "}")


groups = d["config"]["groups"]
assert groups[0]["name"] == "MetadataFields" and groups[0]["metadata_only"]
line(0, "/// The fields a name is read for, wherever it lands (old Studio's")
line(0, "/// metadata-only `MetadataFields` group, `metadata_patterns.rs`).")
line(0, "metadata (")
for c in groups[0]["groups"]:
    group(c, [], 1, field=True)
line(0, ")")
line(0, "")
line(0, "/// The instrument groups, in the order names are tried")
line(0, "/// (`default_config()`, `dynamic-template/src/lib.rs:85`).")
line(0, "groups (")
for g in groups[1:]:
    group(g, [], 1)
line(0, ")")
line(0, "")
line(0, "/// The bus tree (`BUS_TREE`, `dynamic-template/src/buses.rs:215`): each")
line(0, "/// stereo, made only when something feeds it, a folder of its children.")
line(0, "buses (")
for b in d["buses"]:
    parts = [f"name {q(b['name'])}"]
    if b["parent"]:
        parts.append(f"parent {q(b['parent'])}")
    if b["sources"]:
        parts.append("sources (" + " ".join(q("/".join(s)) for s in b["sources"]) + ")")
    if b["aliases"]:
        parts.append(f"aliases {seq(b['aliases'])}")
    if b["color"]:
        parts.append(f"color \"{b['color']}\"")
    assert b["channels"] == 2 and b["materialize"] == "WhenPopulated", b
    line(1, "{" + ", ".join(parts) + "}")
line(0, ")")
print("\n".join(out))
