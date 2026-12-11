#!/usr/bin/env python3
"""Markdown tables for recital-actions.md: per song actions, coverage, per-song looks."""
import json, collections, glob, os
A = json.load(open("/tmp/recital-analysis/actions.json")); D = json.load(open("/tmp/recital-analysis/clips.json"))
COV = json.load(open("/tmp/recital-analysis/coverage.json")); C = collections.Counter
TITLE = {"7-nation-army": "Seven Nation Army", "berenstein": "Berenstein", "better-strangers": "Better Strangers",
         "cinematic-intro": "DTLA Cinematic Intro", "drive-to-la": "Drive To LA", "figure-it-out": "Figure It Out",
         "fire": "Fire", "for-you": "For You", "heart-isnt-ready": "Heart Isn't Ready", "hey": "Hey!", "know-me": "Know Me",
         "no-one-knows": "No One Knows", "not-too-much-longer": "Not Too Much Longer", "out-of-the-black": "Out Of The Black",
         "sad-but-true": "Sad But True", "shes-american": "She's American", "sleeptalker": "Sleeptalker",
         "worst-part-of-you": "WORST PART OF YOU"}
ROLEW = {"all(flash)": "all", "bars+movers+towers": "back+beams", "towers": "towers", "bars": "bars", "movers": "beams", "wash": "wash"}
def fmt(c, n=3): return ", ".join(f"{k} ×{v}" if v > 1 else str(k) for k, v in c.most_common(n))
print("| Song | bpm | Hit | Fill | Build | Stop | Stop Groove / ring | Ending |")
print("|---|---|---|---|---|---|---|---|")
for s in D:
    song = s["song"]; ev = A[song]
    H = [e for e in ev.get("hit", []) if e["kind"] in ("flash", "hit")]
    hx = [e for e in ev.get("hit", []) if e["kind"] == "hit fx"]
    dec = C(e["fade_out"] for e in H).most_common(1)[0][0] if H else "-"
    roles = C(ROLEW.get(e["role"], e["role"]) for e in H)
    cols = C(e["colour"] for e in H)
    vel = sum((e["level"] or 1) < 1 for e in H)
    hit = f"{len(H)}: {fmt(roles, 2)}; {fmt(cols, 2)}; ½ beat, decay {dec}" + (f"; {vel} below full" if vel else "") + (f"; fx {fmt(C(e['name'] for e in hx), 2)}" if hx else "")
    fills = ev.get("fill", []); fill = fmt(C(f"`{e['name']}` {e['len']:g}b" for e in fills), 2) or "-"
    builds = ev.get("build", []); build = fmt(C(f"`{e['name']}` {e['len']:g}b" for e in builds if True), 2) or "-"
    stops = ev.get("stop", []); stop = (f"{len(stops)} × black: " + fmt(C(f"{e['len']:g}b" for e in stops), 3) + (f"; {sum(bool(e['after']) for e in stops)} back on a flash" if stops else "")) if stops else "-"
    ring = [e for e in ev.get("groove", [])]
    grv = f"{len(ring)} ringing downbeat flashes (1b, decay {C(e['fade_out'] for e in ring).most_common(1)[0][0]})" if ring else "-"
    m = json.load(open(f"/tmp/recital-analysis/mapping/{song}.json"))
    en = [t for x in m["sections"] for t in x["triggers"] if t["action"] == "ending"]
    endtxt = "segue (none)" if not en else ("`" + str(en[0].get("fx")) + "`" + (f" {en[0].get('ring_beats', en[0].get('length_beats')):g}b" if en[0].get('ring_beats', en[0].get('length_beats')) else "") + (" after a white crash" if en[0].get("crash") else ""))
    print(f"| {TITLE[song]} | {s['bpm']:g} | {hit} | {fill} | {build} | {stop} | {grv} | {endtxt} |")
print()
print("| Song | Minutes | Covered today | Covered after the fixes | Song-specific | What stays song-specific |")
print("|---|---|---|---|---|---|")
for song, v in COV["songs"].items():
    m = json.load(open(f"/tmp/recital-analysis/mapping/{song}.json"))
    sig = sorted({x["signature"] for x in m["sections"] if x["signature"]})
    print(f"| {TITLE[song]} | {v['sec']/60:.1f} | {v.get('covered',0):.0%} | {v.get('covered',0)+v.get('gap-fix',0):.0%} | {v.get('song-specific',0):.0%} | {'; '.join(sig) or '-'} |")
T = COV
print(f"| **All 18** | **{T['total_sec']/60:.1f}** | **{T.get('covered',0):.0%}** | **{T.get('covered',0)+T.get('gap-fix',0):.0%}** | **{T.get('song-specific',0):.0%}** | |")
print()
print("| Song | Sections → look (energy, focus) |")
print("|---|---|")
for song in COV["songs"]:
    m = json.load(open(f"/tmp/recital-analysis/mapping/{song}.json"))
    parts = []
    for x in m["sections"]:
        mark = "" if x["class"] == "covered" else (" ‡" if x["class"] == "song-specific" else " †")
        e = f"{x['energy']:g}" if x["energy"] is not None else "–"
        parts.append(f"{x['section']} {x['look']} {e} {x['focus'] or ''}{mark}".strip())
    print(f"| {TITLE[song]} | " + "; ".join(parts) + " |")
