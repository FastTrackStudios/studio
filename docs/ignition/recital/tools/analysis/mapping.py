#!/usr/bin/env python3
"""Map every section of the Dec 7 show to the default library: look, energy,
focus, triggers (hit/fill/build/stop-groove/stop/ending at bar.beat), and a
coverage class: covered / gap-fix / song-specific. Writes mapping/<song>.json
and coverage.json; prints the coverage table.

Method
- Look: rules over the section's lit roles, its effects' tag families and its
  name (see pick_look).
- Energy: 0.2 + 0.8 x the mean level of towers/bars/floor/wash/movers (absent
  = 0), +0.1 when hits run at >= 1 a bar, capped at 1. Holds have none.
- Focus: from the key (faces) level and the back: dark / silhouette /
  ambient / lead / all.
- Coverage of an effect: its tag family must be in the look's continuous
  family for that role (towers play as back, movers as beams), or it is an
  action (build/fill/ending/hit/stop kind) a trigger fires; else a GAP fix
  (named), or SIGNATURE (stays a song intent cue).
- Each section is mapped twice: against today's library (BEFORE) and with
  the proposed fixes applied (FIXES: extra continuous tag families on
  existing looks, two new looks). covered = today's library plays every
  effect >= 40% of the section; gap-fix = only after the fixes;
  song-specific = a signature effect >= 40% of it or a signature moment.
  Show time = region seconds.
"""
import json, os, collections, glob

P = json.load(open("/tmp/recital-analysis/profiles.json"))
A = json.load(open("/tmp/recital-analysis/actions.json"))
LOOKS_DIR = "/run/media/Development/t3-worktrees/rewrite/ignition-default-actions/features/lighting/ignition/ignition-library/library/looks"
OUT = "/tmp/recital-analysis/mapping"

FAMILY = {
    "pulse": {"pulse", "beat", "quarters", "stomp", "bounce", "pump", "throb", "half-notes", "odd-even", "halftime",
              "staccato", "eighths", "snap", "clap", "downbeat", "centre-out", "tick", "walker", "scatter", "sides", "pairs", "call-response"},
    "drums": {"drums", "snare", "kick", "follow", "crack", "backbeat"},
    "glow": {"glow", "ember", "breathe", "sparkle", "glimmer", "glint", "ambient", "texture", "ripple"},
    "wave": {"wave", "tide", "diagonal", "snake", "sweep"},
    "riff": {"riff", "fall", "march", "climb", "staircase", "sixteenths", "weight", "threes"},
    "chaos": {"chaos", "stutter", "strobe", "lightning", "storm", "radio", "flicker"},
    "fire": {"fire"},
    "bass": {"bass"},
    "beams": {"beams"},
}

def families(tags):
    t = set(tags or [])
    return {f for f, s in FAMILY.items() if t & s}

ROLE_AS = {"towers": {"towers", "back"}, "bars": {"bars", "back"}, "floor": {"floor"}, "wash": {"wash"},
           "movers": {"beams", "movers"}, "key": {"key"}}

def load_looks():
    L = {}
    for f in glob.glob(os.path.join(LOOKS_DIR, "*.json")):
        j = json.load(open(f)); lid = os.path.basename(f)[:-5]
        cont = collections.defaultdict(set)
        for c in j.get("continuous", []):
            fam = families(c.get("tags", []))
            for r in c.get("roles", []):
                cont[r] |= fam
        L[lid] = {"cont": cont, "name": j["name"]}
    return L

BASE = load_looks()

# The proposed library changes, as continuous families added per look role.
FIXES = {
    "F1 kick floor in every look that lights the floor": [
        ("driving-chorus", "floor", "drums"), ("payoff-wash", "floor", "drums"), ("riff-hammer", "floor", "drums"),
        ("peak-chaos", "floor", "drums"), ("dramatic-silhouette", "floor", "drums"), ("open-space", "floor", "drums"),
        ("groove-drive", "floor", "pulse")],
    "F2 snare on the towers in the big looks": [
        ("driving-chorus", "towers", "drums"), ("payoff-wash", "towers", "drums"), ("peak-chaos", "towers", "drums"),
        ("riff-hammer", "towers", "drums"), ("open-space", "towers", "drums")],
    "F3 bass swell on the bars": [
        ("dramatic-silhouette", "bars", "bass"), ("dramatic-silhouette", "bars", "glow"), ("riff-hammer", "bars", "bass"),
        ("riff-hammer", "bars", "glow"), ("open-space", "bars", "bass"), ("open-space", "bars", "glow"),
        ("riff-hammer", "towers", "bass"), ("riff-hammer", "bars", "pulse"), ("dramatic-silhouette", "floor", "bass"),
        ("dramatic-silhouette", "floor", "glow"), ("open-space", "floor", "glow"), ("open-space", "floor", "bass"),
        ("peak-chaos", "bars", "bass"), ("peak-chaos", "bars", "glow"), ("peak-chaos", "floor", "glow")],
    "F4 glint/sparkle on the towers": [
        ("driving-chorus", "towers", "glow"), ("payoff-wash", "towers", "glow"), ("open-space", "towers", "glow"),
        ("groove-drive", "towers", "glow"), ("dramatic-silhouette", "towers", "glow"), ("peak-chaos", "towers", "glow"),
        ("driving-chorus", "bars", "glow"), ("ember-fade", "towers", "pulse")],
    "F5 pulse on the back in silhouette and payoff": [
        ("dramatic-silhouette", "back", "pulse"), ("payoff-wash", "towers", "pulse"), ("peak-chaos", "towers", "pulse"),
        ("open-space", "towers", "pulse"), ("dramatic-silhouette", "bars", "pulse"), ("dramatic-silhouette", "floor", "pulse")],
    "F6 beams drifting in silhouette, riff, hang, ember": [
        ("dramatic-silhouette", "beams", "beams"), ("riff-hammer", "beams", "beams"), ("cinematic-hang", "beams", "beams"),
        ("ember-fade", "beams", "beams")],
    "F7 bar tick in Groove Drive (its roles say it; its continuous lacks it)": [
        ("groove-drive", "bars", "pulse"), ("groove-drive", "bars", "glow"), ("groove-drive", "towers", "pulse")],
    "F8 lightning on the back in Dramatic Silhouette (its include names it)": [
        ("dramatic-silhouette", "back", "chaos"), ("open-space", "towers", "chaos")],
    "F10 Payoff Wash keeps the chorus's floor and tower pulses": [
        ("payoff-wash", "floor", "pulse"), ("payoff-wash", "floor", "glow"), ("payoff-wash", "towers", "pulse"),
        ("open-space", "bars", "drums")],
    "F9 riff climbs in hang/groove (tower climb under verses)": [
        ("cinematic-hang", "towers", "riff"), ("groove-drive", "towers", "riff")],
}
NEW_LOOKS = {
    "tide": {"back": {"wave"}, "towers": {"wave", "glow"}, "bars": {"glow", "wave", "pulse"}, "floor": {"drums", "wave", "glow"},
             "beams": {"beams"}, "movers": {"beams"}, "wash": {"wave"}},
    "firelight": {"back": {"fire"}, "towers": {"fire", "glow"}, "bars": {"glow", "fire"}, "floor": {"drums", "glow", "fire"},
                  "beams": {"beams"}, "movers": {"beams"}},
}
GAP_FIX_OF = {}

def fixed_looks():
    L = {k: {"cont": {r: set(v) for r, v in lk["cont"].items()}, "name": lk["name"]} for k, lk in BASE.items()}
    for fid, adds in FIXES.items():
        for look, role, fam in adds:
            L[look]["cont"].setdefault(role, set()).add(fam)
            GAP_FIX_OF.setdefault((look, role, fam), fid)
    for k, cont in NEW_LOOKS.items():
        L[k] = {"cont": cont, "name": k}
    return L

AFTER = fixed_looks()

SIGNATURE = {
    "hey verse hits": "Hey!'s verse figure on the towers (chart hits)",
    "hey tag fall": "Hey!'s tag figure",
    "figure call": "Figure It Out's call and response between the sides",
    "dtla radio": "DTLA's radio transmissions",
    "dtla chord swell": "DTLA's chord blooms",
    "sleeptalker three": "Sleeptalker's outro in threes",
    "sleeptalker swing": "Sleeptalker's outro in threes",
    "drive synth walker": "Drive To LA's synth walker tag",
    "drive bridge pulse": "Drive To LA's bridge claps",
    "drive clap pulse": "Drive To LA's break claps",
}
SIGNATURE_SECTIONS = {
    ("out-of-the-black", "Hits"): "OOTB's stab section: white stabs on every crash/snare out of black",
    ("out-of-the-black", "SWELL"): "OOTB's swell into the last red slam",
    ("no-one-knows", "Turnaround"): "No One Knows' riff figure: tower hits by chart, velocity-scaled",
    ("cinematic-intro", "Chords"): "DTLA's chord blooms and radio break-ups",
    ("cinematic-intro", "Hits"): "DTLA's track hits",
    ("hey", "Tag"): "Hey!'s tag figure",
    ("worst-part-of-you", "PreChorus 2"): "WPOY's strobe hits by chart (30 in 8 bars)",
}

def bb(beat):
    return f"{int(beat // 4) + 1}.{beat % 4 + 1:g}"

def mean_back(lv):
    rs = ["towers", "bars", "floor", "wash", "movers"]
    return sum(lv.get(r, 0) for r in rs) / len(rs)

def focus_of(lv):
    key = lv.get("key", 0); back = max(lv.get("towers", 0), lv.get("bars", 0), lv.get("movers", 0))
    if key < 0.2:
        return "silhouette" if back >= 0.3 else "dark"
    if key < 0.5: return "ambient"
    if mean_back(lv) < 0.45: return "lead"
    return "all"

def fams(x, skip_movers=False):
    out = set()
    for n, f in x["fx"].items():
        if f["share"] >= 0.4 and f["kind"] in ("continuous", "move", None):
            if skip_movers and set(f["roles"]) <= {"movers"}: continue
            out |= families(f["tags"])
    return out

def pick_look(x, is_last_chorus, after):
    n = x["name"].lower(); lv = x["levels"]; F = fams(x, skip_movers=True); m = mean_back(lv); key = lv.get("key", 0)
    if x["black"] >= 0.6 or (not lv and not x["fx"]): return "black-out"
    if "fire" in F and after: return "firelight"
    if "chaos" in F and m >= 0.5: return "peak-chaos"
    riff_roles = {r for f in x["fx"].values() if f["share"] >= 0.4 and "riff" in families(f["tags"]) for r in f["roles"]}
    if "riff" in F and "wave" not in F and (not n.startswith(("chorus",)) or len(riff_roles) >= 2): return "riff-hammer"
    if any(w in n for w in ("turnaround", "turn around", "tag", "hits")) and m >= 0.5: return "riff-hammer"
    if any(w in n for w in ("down", "outro", "end")) and m < 0.55: return "ember-fade"
    if "wave" in F and after and not ("drums" in F and "pulse" in F): return "tide"
    if n.startswith(("chorus", "double chorus", "refrain", "hook", "band in")) or (m >= 0.8 and key >= 0.7):
        return "payoff-wash" if is_last_chorus and m >= 0.85 else "driving-chorus"
    if any(w in n for w in ("bridge", "breakdown", "interlude")) and lv.get("movers", 0) >= 0.6 and key < 0.6 and m < 0.8:
        return "open-space"
    if "drums" in F or "pulse" in F or "bass" in F:
        return "groove-drive" if key >= 0.45 else "dramatic-silhouette"
    if key < 0.25 and max(lv.get("towers", 0), lv.get("bars", 0)) >= 0.4: return "dramatic-silhouette"
    if "glow" in F and key < 0.6: return "cinematic-hang"
    if m >= 0.8: return "driving-chorus"
    if x["bars"] <= 2.5: return "still-picture"
    if key >= 0.5: return "intimate-verse"
    return "cinematic-hang"

def plays(looks, look, f):
    """Does `look` (in that library) play an effect like f on f's roles?"""
    if f["kind"] in ("build", "fill", "ending", "hit", "stop", "transition"): return True, None
    fam = families(f["tags"])
    if not fam: return True, None
    lk = looks.get(look)
    if not lk: return False, None
    for r in f["roles"]:
        for rr in ROLE_AS.get(r, {r}):
            hit = fam & lk["cont"].get(rr, set())
            if hit: return True, (rr, sorted(hit)[0])
        if r == "movers" and "beams" in fam and any("beams" in v for v in lk["cont"].values()): return True, None
    return False, None

def triggers(song, x):
    ev = A[song]; a, b = x["start_beat"], x["end_beat"]; out = []
    inside = lambda e: a - 0.01 <= e["beat"] < b - 0.01
    for e in ev.get("hit", []):
        if inside(e) and e["kind"] in ("flash", "hit", "hit fx"):
            t = {"at": e["at"], "_b": e["beat"], "action": "hit", "role": e["role"], "decay_beats": e["fade_out"],
                 "follows": [p for p, _ in e["drum"]]}
            if e["kind"] == "hit fx": t["fx"] = e["name"]
            if e.get("ring"): t["ring"] = True
            out.append(t)
    for k in ("fill", "build"):
        seen = set()
        for e in ev.get(k, []):
            if inside(e) and e["at"] not in seen and not (e["name"] == "ootb fan" and abs(e["beat"] - a) < 0.6):
                seen.add(e["at"]); out.append({"at": e["at"], "_b": e["beat"], "action": k, "length_beats": e["len"], "fx": e["name"]})
    for e in ev.get("stop", []):
        if inside(e):  # every Blackout-lane clip blacks the whole rig: a Stop (settle 0) for its beats
            out.append({"at": e["at"], "_b": e["beat"], "action": "stop", "length_beats": e["len"], "settle": 0,
                        "release_hit": bool(e.get("after"))})
    n = x["name"].lower()
    live_fx = [f for f in x["fx"].values() if f["share"] >= 0.4 and f["kind"] in ("continuous", "move")]
    if any(w in n for w in ("break", "keys only")) and x["black"] < 0.6 and not live_fx and x["levels"]:
        out.append({"at": bb(a), "_b": a, "action": "stop-groove", "length_beats": round(b - a, 2),
                    "settle": round(max(x["levels"].values()), 2)})
    for e in ev.get("fill", []) + ev.get("short", []):
        if inside(e) and e["name"] == "ootb fan" and any(abs(e["beat"] - a) < 0.6 for _ in [0]):
            out.append({"at": e["at"], "_b": e["beat"], "action": "hit", "role": "movers", "fx": "ootb fan", "length_beats": e["len"],
                        "note": "the beam fan opening a chorus"})
    for e in ev.get("ending", []):
        if inside(e) and e["kind"] == "blackout":  # an outro blackout: a Stop unless it is the song's ending
            out.append({"at": e["at"], "_b": e["beat"], "action": "stop", "length_beats": e["len"], "settle": 0, "_end": "blackout"})
        if inside(e) and e["kind"] == "ender fx" and not any(t.get("_end") == "fx" and t["at"] == e["at"] for t in out):
            out.append({"at": e["at"], "_b": e["beat"], "action": "ending", "fx": e["name"], "ring_beats": e["params"].get("beats", e["len"]),
                        "_end": "fx"})
        if inside(e) and e["kind"] == "final flash":
            for t in out:
                if t["action"] == "hit" and t["at"] == e["at"]: t["_end"] = "crash"
    out.sort(key=lambda t: t["_b"])
    for t in out: t.pop("_b")
    return out

def pick_ending(mp):
    """One Ending per song: the last ring-out effect, else the last blackout, else the last
    final flash (a crash), else the last section's fade (ember fade-outs). Outro blackouts
    before it stay Stops; a crash right before a blackout ending is the ending's crash."""
    allt = [(s, t) for s in mp["sections"] for t in s["triggers"]]
    fx = [(s, t) for s, t in allt if t.get("_end") == "fx"]
    bo = [(s, t) for s, t in allt if t.get("_end") == "blackout"]
    cr = [(s, t) for s, t in allt if t.get("_end") == "crash"]
    if fx:
        s, t = fx[-1]
        for s2, t2 in fx[:-1]: s2["triggers"].remove(t2)
    elif bo:
        s, t = bo[-1]; t["action"] = "ending"; t["fx"] = "blackout"; t.pop("settle", None)
        if cr: t["crash"] = True
    elif cr:
        s, t = cr[-1]; t["action"] = "ending"; t["crash"] = True; t["fx"] = "flash"; t["ring_beats"] = 0
    else:
        last = mp["sections"][-1]
        if last["look"] == "ember-fade" or last["section"].lower() in ("outro", "end"):
            fos = [e["fade_out"] for e in A[mp["song"]].get("ending", []) if e["kind"] == "outro fx" and e["fade_out"]]
            fos += [e["fade_out"] for e in A[mp["song"]].get("fades", []) if e["fade_out"] and e["fade_out"] >= 4]
            last["triggers"].append({"at": f"{last['bars'][0]}.1", "action": "ending", "fx": "ring out",
                                     "ring_beats": max(fos) if fos else 8, "note": "the last look fades out (clip fade-outs)"})
        else:
            mp["note"] = "no ending: segues into the next song"
    for s, t in allt: t.pop("_end", None)

def classify(song, x, before, after):
    if (song, x["name"]) in SIGNATURE_SECTIONS:
        return "song-specific", SIGNATURE_SECTIONS[(song, x["name"])], []
    sig, need, fixes = [], False, set()
    for n, f in x["fx"].items():
        if f["share"] < 0.4: continue
        if n in SIGNATURE: sig.append(SIGNATURE[n]); continue
        ok, _ = plays(BASE, before, f)
        if ok and before == after: continue
        if ok and before != after:
            pass
        ok2, why = plays(AFTER, after, f)
        if not ok:
            need = True
            if not ok2: fixes.add(f"UNCOVERED {n} on {f['roles']} in {after}")
            elif after in NEW_LOOKS: fixes.add(f"new look {after}")
            elif why: fixes.add(GAP_FIX_OF.get((after, why[0], why[1]), "?"))
    if before != after: need = True; fixes.add(f"new look {after}")
    if sig: return "song-specific", "; ".join(sorted(set(sig))), sorted(fixes)
    if any(f.startswith("UNCOVERED") for f in fixes): return "uncovered", None, sorted(fixes)
    if need: return "gap-fix", None, sorted(fixes)
    return "covered", None, []

def main():
    os.makedirs(OUT, exist_ok=True)
    tot = collections.Counter(); rows = []; fixtime = collections.Counter(); sigtime = collections.Counter()
    for song, p in P.items():
        secs = p["sections"]
        chorus_idx = [i for i, x in enumerate(secs) if x["name"].lower().startswith(("chorus", "double chorus"))]
        last_chorus = chorus_idx[-1] if chorus_idx else -1
        mp = {"song": song, "bpm": p["bpm"], "method": "see /tmp/recital-analysis/mapping.py docstring", "sections": []}
        per = collections.Counter()
        for i, x in enumerate(secs):
            before = pick_look(x, i == last_chorus, after=False)
            after = pick_look(x, i == last_chorus, after=True)
            en = None if after == "black-out" else min(1.0, round((0.2 + 0.8 * mean_back(x["levels"]) + (0.1 if x["hits_per_bar"] >= 1 else 0)) * 20) / 20)
            fo = None if after == "black-out" else focus_of(x["levels"])
            cls, why, fixes = classify(song, x, before, after)
            dur = x["end_sec"] - x["start_sec"]
            per[cls] += dur
            for fx_ in fixes: fixtime[fx_] += dur
            if why: sigtime[why] += dur
            mp["sections"].append({
                "section": x["name"], "bars": [x["bar"], x["bar"] + int(round(x["bars"]))], "start_sec": x["start_sec"], "end_sec": x["end_sec"],
                "look": after, "look_today": before, "energy": en, "focus": fo,
                "triggers": triggers(song, x), "class": cls, "signature": why, "gap_fixes": fixes,
                "show": {"levels": x["levels"], "fx": {n: f["share"] for n, f in x["fx"].items()}, "hits_per_bar": x["hits_per_bar"], "black": x["black"]},
            })
        pick_ending(mp)
        total = sum(per.values())
        mp["coverage"] = {k: round(v / total, 3) for k, v in per.items()} | {"seconds": round(total, 1)}
        json.dump(mp, open(os.path.join(OUT, song + ".json"), "w"), indent=1)
        tot.update(per); rows.append((song, total, per))
    T = sum(tot.values())
    print(f"{'song':22} {'min':>5} {'covered':>8} {'gap-fix':>8} {'specific':>8} {'uncov':>6}")
    for song, total, per in rows:
        print(f"{song:22} {total/60:5.1f} {per['covered']/total:8.0%} {per['gap-fix']/total:8.0%} {per['song-specific']/total:8.0%} {per['uncovered']/total:6.0%}")
    print(f"{'ALL':22} {T/60:5.1f} {tot['covered']/T:8.0%} {tot['gap-fix']/T:8.0%} {tot['song-specific']/T:8.0%} {tot['uncovered']/T:6.0%}")
    for k, v in fixtime.most_common(): print(f"  fix {v/60:5.1f}m {k}")
    for k, v in sigtime.most_common(): print(f"  sig {v/60:5.1f}m {k}")
    json.dump({"total_sec": T, **{k: v / T for k, v in tot.items()},
               "fixes_sec": dict(fixtime), "signatures_sec": dict(sigtime),
               "songs": {s: {k: v / t for k, v in per.items()} | {"sec": t} for s, t, per in rows}},
              open("/tmp/recital-analysis/coverage.json", "w"), indent=1)

if __name__ == "__main__":
    main()
