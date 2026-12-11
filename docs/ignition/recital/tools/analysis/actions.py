#!/usr/bin/env python3
"""Classify every song's clips into the six live actions and print a catalog.

hit    : a short (<= 1 beat) preset on a hit/flash lane, or a one-shot hit effect
fill   : a short (<= 8 beats) effect ending on/near a section boundary, not a build
build  : a ramp/riser effect, or anything fading in, ending at a section start
stop   : a Blackout-lane clip (level 0) inside the song
groove : a stop where the look stays lit (no blackout) while effects halt; or a
         long-decay flash (fade_out >= 0.6 beats) that rings: the freeze/ring
ending : clips in the last section(s) (Outro/END) and the six-lane enders
Writes actions.json and prints a per-song catalog.
"""
import json, collections, bisect, sys

D = json.load(open("/tmp/recital-analysis/clips.json"))
HIT_LANES = {"Flash", "Hits", "Tower hits", "Back hit", "Wall hits", "Mover hits", "Tree hits", "Floor hit", "Strobe"}
BUILD_WORDS = ("build", "rise", "riser", "jitter", "eighths", "tempo chase", "tilt down", "charge", "climb")
ENDERS = ("ring out", "dying", "fade", "blinding")
HIT_FX = ("explode", "tilt drop", "verse hits", "radio", "fill", "strobe", "tag fall")

def bb(beat):
    return f"{int(beat // 4) + 1}.{beat % 4 + 1:g}"

def nearest(sec_starts, beat):
    i = bisect.bisect_left(sec_starts, beat)
    cands = [sec_starts[j] for j in (i - 1, i) if 0 <= j < len(sec_starts)]
    return min(cands, key=lambda x: abs(x - beat)) if cands else None

def drum_at(drums, beat, tol=0.12):
    out = []
    for piece, hits in drums.items():
        for b, v in hits:
            if abs(b - beat) <= tol:
                out.append((piece, v))
    return out

def classify(song):
    sec_starts = sorted(s["start_beat"] for s in song["sections"])
    last = song["sections"][-1]["start_beat"] if song["sections"] else 1e9
    endnames = [s for s in song["sections"] if s["name"].upper() in ("END", "OUTRO") or s["name"].lower().startswith("outro")]
    end_from = min([s["start_beat"] for s in endnames], default=last)
    ev = collections.defaultdict(list)
    for c in song["clips"]:
        name = (c["name"] or "").lower()
        st, ln, en = c["start"], c["length"], c["end"]
        nb = nearest(sec_starts, en)
        ends_on_boundary = nb is not None and abs(nb - en) <= 0.6
        lane = c["lane"] or ""
        base = {"at": bb(st), "beat": st, "len": round(ln, 2), "name": c["name"], "role": c["role"],
                "lane": lane, "section": c["section"], "level": c["level"], "colour": c["colour"],
                "fade_in": c["fade_in"], "fade_out": c["fade_out"], "params": c["params"]}
        if c["content"] == "preset" and lane == "Blackout":
            ev["stop" if st < end_from - 0.01 else "ending"].append(base | {"kind": "blackout"})
            continue
        if c["content"] == "preset" and lane in HIT_LANES and ln <= 1.5:
            d = drum_at(song["drums"], st)
            ring = (c["fade_out"] or 0) >= 0.6
            e = base | {"kind": "flash" if lane == "Flash" else "hit", "drum": d, "ring": ring}
            ev["hit"].append(e)
            if ring: ev["groove"].append(e | {"kind": "ringing flash"})
            continue
        if c["content"] == "preset" and lane in HIT_LANES:
            ev["hit-long"].append(base | {"kind": "long hit-lane"})
            continue
        if c["content"] == "preset" and (c["fade_in"] or 0) >= 4:
            ev["fades"].append(base | {"kind": "slow fade-in"})
            continue
        if c["content"] != "effect" or name == "shutter open":
            continue
        if any(w in name for w in ENDERS) and st >= end_from - 32:
            ev["ending"].append(base | {"kind": "ender fx"})
        elif any(w in name for w in BUILD_WORDS) and ends_on_boundary:
            ev["build"].append(base | {"kind": "build fx"})
        elif ln <= 4 and any(w in name for w in HIT_FX):
            ev["hit"].append(base | {"kind": "hit fx", "drum": drum_at(song["drums"], st), "ring": False})
        elif ln <= 8.01 and ends_on_boundary:
            ev["fill"].append(base | {"kind": "fill fx"})
        elif ln <= 8.01:
            ev["short"].append(base | {"kind": "short fx"})
        if st >= end_from and not any(w in name for w in ENDERS):
            ev["ending"].append(base | {"kind": "outro fx"})
    # ending: the last clips on hit lanes after end_from too
    for e in ev["hit"]:
        if e["beat"] >= end_from:
            ev["ending"].append(e | {"kind": "final " + e["kind"]})
    # stop context: what is on stage just before/after each blackout
    clips = song["clips"]
    for e in ev["stop"]:
        b0, b1 = e["beat"], e["beat"] + e["len"]
        e["before"] = sorted({c["name"] for c in clips if abs(c["end"] - b0) <= 0.6 and c["lane"] in HIT_LANES})
        e["after"] = sorted({c["name"] + "@" + (c["lane"] or "") for c in clips if abs(c["start"] - b1) <= 0.3 and c["lane"] in HIT_LANES})
        e["fx_resume"] = sorted({c["name"] for c in clips if c["content"] == "effect" and abs(c["start"] - b1) <= 0.6})
        e["lit_kept"] = sorted({c["lane"] for c in clips if c["content"] == "preset" and c["start"] < b0 and c["end"] > b1 and c["lane"] not in ("Tower masters",)})
    return ev, end_from

def main():
    out = {}
    for s in D:
        ev, end_from = classify(s)
        out[s["song"]] = {"end_from": end_from, "sections": s["sections"], **ev}
        if len(sys.argv) > 1 and s["song"] not in sys.argv[1:]:
            continue
        print(f"===== {s['song']} ({s['bpm']} bpm) ending from {bb(end_from)}")
        print("  sections:", ", ".join(f"{x['name']}@{x['bar']}" for x in s["sections"]))
        for k in ("hit", "fill", "build", "stop", "groove", "ending", "short", "hit-long"):
            for e in ev.get(k, []):
                extra = ""
                if "drum" in e: extra += f" drum={e['drum']}"
                if k == "stop": extra += f" before={e['before']} after={e['after']} resume={e['fx_resume']} kept={e['lit_kept']}"
                print(f"  {k:7} {e['at']:>8} {e['kind']:14} {str(e['name'])[:22]:22} {e['role']:22} len={e['len']:<5} lvl={e['level']} col={e['colour']} fi={e['fade_in']} fo={e['fade_out']} [{e['section']}] {e['params'] or ''}{extra}")
    json.dump(out, open("/tmp/recital-analysis/actions.json", "w"), indent=1, default=str)

if __name__ == "__main__":
    main()
