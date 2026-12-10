#!/usr/bin/env python3
"""Cross-song numbers per action for the doc."""
import json, collections
A = json.load(open("/tmp/recital-analysis/actions.json")); C = collections.Counter
H = [e | {"song": s} for s, ev in A.items() for e in ev.get("hit", []) if e["kind"] in ("flash", "hit")]
n = len(H)
pct = lambda k: f"{k}/{n} ({k/n:.0%})"
print("hits", n, "songs", len({e['song'] for e in H}))
print(" len", C(e["len"] for e in H).most_common(6))
print(" decay", C(e["fade_out"] for e in H).most_common(8))
print(" colour white", pct(sum(e["colour"] in ("Open White", "White", "Cool White", "Warm White", "Ice") for e in H)))
print(" roles", C(e["role"] for e in H).most_common(6))
print(" on a drum", pct(sum(bool(e["drum"]) for e in H)), "crash", sum(any(p == "crash" for p, _ in e["drum"]) for e in H),
      "snare", sum(any(p == "snare" for p, _ in e["drum"]) for e in H), "kick", sum(any(p == "kick" for p, _ in e["drum"]) for e in H))
print(" level<1", pct(sum((e["level"] or 1) < 1 for e in H)), "min", min(e["level"] or 1 for e in H))
print(" ring (fo>=0.6)", pct(sum(e["ring"] for e in H)), C((e["len"], e["fade_out"]) for e in H if e["ring"]).most_common(4))
secstart = {s: {x["start_beat"] for x in ev["sections"]} for s, ev in A.items()}
print(" at a section start", pct(sum(any(abs(e["beat"] - b) < 0.3 for b in secstart[e["song"]]) for e in H)))
off = sum((e["beat"] % 1) > 0.01 for e in H); print(" off the beat", pct(off))
hf = [e | {"song": s} for s, ev in A.items() for e in ev.get("hit", []) if e["kind"] == "hit fx"]
print("hit fx", C(e["name"] for e in hf).most_common(), C(e["len"] for e in hf).most_common(3))
for k in ("fill", "build", "stop", "ending", "short"):
    E = [e | {"song": s} for s, ev in A.items() for e in ev.get(k, [])]
    print(k, len(E), "songs", len({e['song'] for e in E}))
    print("  names", C(e["name"] for e in E).most_common(14))
    print("  len", C(e["len"] for e in E).most_common(8))
    if k == "stop":
        print("  return flash", sum(bool(e["after"]) for e in E), "black (nothing kept)", sum(not e["lit_kept"] for e in E), "kept lit", sum(bool(e["lit_kept"]) for e in E))
        print("  beat in bar", C(round(e["beat"] % 4 + 1, 2) for e in E).most_common(6))
        print("  fx resume after", sum(bool(e["fx_resume"]) for e in E))
    if k == "ending":
        print("  kinds", C(e["kind"] for e in E).most_common())
        print("  params", [(e["song"], e["name"], e["params"]) for e in E if e["kind"] == "ender fx"][:40:6])
