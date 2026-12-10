#!/usr/bin/env python3
"""Profile each song section of the Dec 7 show: role levels, colours, effects
(with library tags), hit density, blackout share. Writes profiles.json."""
import json, collections

D = json.load(open("/tmp/recital-analysis/clips.json"))
META = json.load(open("/tmp/recital-analysis/libmeta.json"))
HIT_LANES = {"Flash", "Hits", "Tower hits", "Back hit", "Wall hits", "Mover hits", "Tree hits", "Floor hit", "Strobe"}

def overlap(a0, a1, b0, b1):
    return max(0.0, min(a1, b1) - max(a0, b0))

def meta(name):
    m = META.get((name or "").lower())
    if not m: return {"kind": None, "weight": None, "tags": [], "song": None, "alias_of": None}
    return m

def profile(song):
    secs = song["sections"]
    out = []
    end_all = max([c["end"] for c in song["clips"]] + [0])
    for i, s in enumerate(secs):
        a, b = s["start_beat"], s["end_beat"]
        if b <= a: continue
        L = b - a
        lv = collections.defaultdict(float); cols = collections.defaultdict(collections.Counter)
        fx = {}; hits = 0; flashes = 0; black = 0.0
        for c in song["clips"]:
            o = overlap(a, b, c["start"], c["end"])
            if o <= 0: continue
            lane = c["lane"] or ""
            if lane == "Blackout":
                black += o; continue
            if c["content"] == "preset" and lane in HIT_LANES:
                if c["length"] <= 1.5: hits += 1; flashes += lane == "Flash"
                continue
            if c["content"] == "preset" and lane not in ("Tower masters", "Mover shutter"):
                lv[c["role"]] = max(lv[c["role"]], (c["level"] or 0) * min(1, o / L * 1.5))
                if c["colour"]: cols[c["role"]][c["colour"]] += o
            if c["content"] == "effect" and (c["name"] or "") != "shutter open":
                n = c["name"]
                f = fx.setdefault(n, {"roles": set(), "share": 0.0, "len": c["length"], "params": c["params"]})
                f["roles"].add(c["role"]); f["share"] = max(f["share"], o / L)
        bars = L / 4
        out.append({
            "name": s["name"], "bar": s["bar"], "start_sec": s["start_sec"], "end_sec": s["end_sec"], "start_beat": a, "end_beat": b, "bars": round(bars, 2),
            "levels": {k: round(v, 2) for k, v in sorted(lv.items())},
            "colours": {k: [x for x, _ in v.most_common(2)] for k, v in cols.items()},
            "fx": {n: {"roles": sorted(f["roles"]), "share": round(f["share"], 2), "len": f["len"], "params": f["params"],
                       **{k: meta(n)[k] for k in ("kind", "weight", "tags", "song", "alias_of")}} for n, f in fx.items()},
            "hits": hits, "flashes": flashes, "hits_per_bar": round(hits / bars, 2) if bars else 0,
            "black": round(black / L, 2),
        })
    return out

def main():
    P = {s["song"]: {"bpm": s["bpm"], "sections": profile(s)} for s in D}
    json.dump(P, open("/tmp/recital-analysis/profiles.json", "w"), indent=1, default=list)
    for song, p in P.items():
        print("=====", song, p["bpm"])
        for x in p["sections"]:
            fx = ", ".join(f"{n}[{'/'.join(v['roles'])}:{v['share']}]" for n, v in sorted(x["fx"].items(), key=lambda kv: -kv[1]["share"]))
            print(f"  {x['bar']:>4} {x['name'][:16]:16} {x['bars']:>5}b blk={x['black']:<4} hpb={x['hits_per_bar']:<5} lv={x['levels']} col={ {k: v[0] for k, v in x['colours'].items()} }\n        fx: {fx}")

if __name__ == "__main__":
    main()
