#!/usr/bin/env python3
"""Parse the recital's Ignition session-text sidecars (read only) into clips.json.

Each song: its designer show item (the unmuted lighting item), its clips
(content, lane, lane target group, role, beats, section), the drum hits
(kick/snare/crash notes) and the regions copied from the Voyager sessions.
"""
import json, re, sys, os, glob, bisect

ROOT = "/run/media/Development/vaults/studio-demo/recital-songs"
SECTIONS = "/tmp/recital-analysis/sections/all.txt"
OUT = "/tmp/recital-analysis/clips.json"

VOYAGER = {
    "Berenstein": "berenstein", "Better Strangers": "better-strangers",
    "DTLA Cinematic Intro": "cinematic-intro", "Drive To LA": "drive-to-la",
    "Figure It Out": "figure-it-out", "Fire": "fire", "For You": "for-you",
    "Heart Isn't Ready": "heart-isnt-ready", "Hey!": "hey",
    "Know Me (Extended)": "know-me", "No One Knows": "no-one-knows",
    "Not Too Much Longer (Live)": "not-too-much-longer",
    "Out Of The Black": "out-of-the-black", "Sad But True": "sad-but-true",
    "Seven Nation Army": "7-nation-army", "She's American": "shes-american",
    "Sleeptalker": "sleeptalker", "WORST PART OF YOU": "worst-part-of-you",
}

# Room group -> generic role.
ROLE = [
    (r"tower lamps|^towers$|tower", "towers"),
    (r"movers|mover", "movers"),
    (r"wall bars|bars", "bars"),
    (r"rockstrips|floor", "floor"),
    (r"tree faces|faces|key", "key"),
    (r"tree colour|wash|tree", "wash"),
    (r"audience|blinder", "audience"),
    (r"back", "back"),
]

def role_of(target, lane_name):
    t = (target or "").lower()
    if t.startswith("union("):
        groups = re.findall(r"group:([^|)]+)", t)
        roles = sorted({role_of("group:" + g, "") for g in groups})
        return "+".join(roles)
    g = t.split("group:", 1)[1] if "group:" in t else ""
    for pat, r in ROLE:
        if g and re.search(pat, g):
            return r
    n = (lane_name or "").lower()
    if "blackout" in n: return "all(blackout)"
    if "flash" in n: return "all(flash)"
    for pat, r in ROLE:
        if re.search(pat, n):
            return r
    if "fixtures:" in t:
        for pat, r in ROLE:
            if re.search(pat, n): return r
    return "all" if not t else "?" + t

VAL = r'("(?:[^"\\]|\\.)*"|[^,}\s]+)'

def unq(v):
    if v.startswith('"'):
        return json.loads(v)
    try:
        return float(v) if re.match(r"^-?[0-9.eE+-]+$", v) else v
    except ValueError:
        return v

def parse_sections():
    out, cur, mode = {}, None, None
    for line in open(SECTIONS):
        if line.startswith("#### "):
            cur = VOYAGER[line[5:].strip().rstrip("/")]
            out[cur] = {"regions": [], "tempo": [], "bpm": None, "sig": "4/4"}
            continue
        if cur is None: continue
        s = out[cur]
        m = re.match(r"tempo \{bpm ([0-9.]+), signature ([0-9/]+)", line)
        if m:
            s["bpm"], s["sig"] = float(m[1]), m[2]; continue
        if line.startswith("regions ("): mode = "r"; continue
        if line.startswith("tempo-changes ("): mode = "t"; continue
        if line.startswith("markers ("): mode = "m"; continue
        if line.startswith(")"): mode = None; continue
        if mode == "r":
            m = re.search(r"start ([0-9.e-]+), end ([0-9.e-]+), name (\"[^\"]*\"|[^,}]+)", line)
            if m: s["regions"].append((float(m[1]), float(m[2]), unq(m[3].strip())))
        elif mode == "t":
            m = re.search(r"at ([0-9.e-]+), bpm ([0-9.]+)", line)
            if m: s["tempo"].append((float(m[1]), float(m[2])))
    return out

class TempoMap:
    """Beats <-> seconds from the base bpm and tempo changes at seconds."""
    def __init__(self, bpm, changes):
        self.segs = [(0.0, 0.0, bpm)]  # (sec, beat, bpm)
        for at, b in sorted(changes):
            s0, b0, bp = self.segs[-1]
            self.segs.append((at, b0 + (at - s0) * bp / 60, b))
    def sec(self, beat):
        seg = self.segs[0]
        for s in self.segs:
            if s[1] <= beat: seg = s
        return seg[0] + (beat - seg[1]) * 60 / seg[2]
    def beat(self, sec):
        seg = self.segs[0]
        for s in self.segs:
            if s[0] <= sec: seg = s
        return seg[1] + (sec - seg[0]) * seg[2] / 60
    def bpm_at(self, beat):
        seg = self.segs[0]
        for s in self.segs:
            if s[1] <= beat: seg = s
        return seg[2]

def section_at(regions, sec):
    for a, b, n in regions:
        if a - 1e-3 <= sec < b - 1e-3:
            return n
    return "(none)"

def parse_song(song, sect):
    path = os.path.join(ROOT, song, "Ignition", "Recital 2026.ignition")
    lines = open(path).read().split("\n")
    tracks, items = {}, []
    for ln in lines:
        m = re.match(r"\s+\{id (\d+), name (\"[^\"]*\"|[^,}]+)(?:, parent (\d+))?", ln)
        if m and "kind" not in ln:
            tracks[m[1]] = {"name": unq(m[2]), "parent": m[3]}
            continue
        m = re.match(r"\s+\{id (\d+), track (\d+), kind (\w+), at ([0-9.e-]+), length ([0-9.e-]+)(.*?), data \{(.*)\}\}\s*$", ln)
        if m:
            data = {k: unq(v) for k, v in re.findall(r"([A-Za-z_][\w.:]*) " + VAL, m[7])}
            items.append({"id": m[1], "track": m[2], "kind": m[3], "at": float(m[4]),
                          "length": float(m[5]), "mute": "mute true" in m[6], "data": data})
    tm = TempoMap(sect["bpm"], sect["tempo"])
    regions = sect["regions"]
    # drum hits
    drums = {}
    for it in items:
        if it["kind"] != "midi": continue
        tname = tracks.get(it["track"], {}).get("name", "")
        ppq = 960  # length 560640 ticks over 584 beats -> 960 ppq
        notes = [tuple(int(x) for x in v.split()) for k, v in it["data"].items() if k.startswith("note:")]
        drums[tname.lower()] = sorted((n[0] / ppq, n[3] / 127) for n in notes)
    # the designer show: unmuted lighting items (OOTB also has muted per-track history)
    clips = []
    for it in items:
        if it["kind"] != "lighting" or it["mute"]: continue
        d = it["data"]
        lanes = {}
        for k, v in d.items():
            m = re.match(r"lane\.(\d+)\.(\w+)$", k)
            if m: lanes.setdefault(m[1], {})[m[2]] = v
        byclip = {}
        for k, v in d.items():
            m = re.match(r"clip\.(\d+)\.(.+)$", k)
            if m: byclip.setdefault(int(m[1]), {})[m[2]] = v
        item_beat0 = tm.beat(it["at"])
        for n, c in sorted(byclip.items()):
            lane = lanes.get(str(int(c.get("lane", 0))), {})
            start = item_beat0 + c.get("start", 0)
            length = c.get("length", 0)
            sec = tm.sec(start)
            params = {k[6:]: v for k, v in c.items() if k.startswith("param.")}
            fx = [v for k, v in c.items() if k.startswith("fx.") and k.endswith(".name")]
            bpm = tm.bpm_at(start)
            beats_per_bar = int(sect["sig"].split("/")[0])
            clips.append({
                "song": song, "n": n, "name": c.get("name"), "content": c.get("content"),
                "preset": c.get("preset"), "colour": c.get("colour"), "position": c.get("position"),
                "level": c.get("level"), "intensity": c.get("intensity"),
                "fade_in": c.get("fade_in"), "fade_out": c.get("fade_out"),
                "blend": c.get("blend"), "priority": c.get("priority"), "looped": c.get("looped"),
                "loop_beats": c.get("loop_beats"), "speed": c.get("speed"), "phase": c.get("phase"),
                "muted": c.get("muted"), "entry": c.get("entry"),
                "lane": lane.get("name"), "target": lane.get("target"), "role": role_of(c.get("target") or lane.get("target"), lane.get("name")),
                "start": round(start, 3), "length": length, "end": round(start + length, 3),
                "sec": round(sec, 3), "bar": int(start // beats_per_bar) + 1, "beat": round(start % beats_per_bar + 1, 2),
                "bpm": bpm, "section": section_at(regions, sec + 1e-3),
                "params": params, "fx": fx,
                "other": {k: v for k, v in c.items() if k not in (
                    "name content preset colour position level intensity fade_in fade_out blend priority looped "
                    "loop_beats speed phase muted entry lane start length offset").split() and not k.startswith(("param.", "fx."))},
            })
    # section starts in beats for context
    secs = [{"name": n, "start_beat": round(tm.beat(a), 2), "end_beat": round(tm.beat(b), 2),
             "bar": int(tm.beat(a) // 4) + 1, "start_sec": round(a, 3), "end_sec": round(b, 3)} for a, b, n in regions]
    hits = {k: [(round(b, 3), round(v, 2)) for b, v in vs] for k, vs in drums.items()}
    return {"song": song, "bpm": sect["bpm"], "sig": sect["sig"], "sections": secs, "drums": hits, "clips": clips}

def main():
    sect = parse_sections()
    songs = sorted(d for d in os.listdir(ROOT) if os.path.isdir(os.path.join(ROOT, d)) and not d.startswith("."))
    out = [parse_song(s, sect[s]) for s in songs]
    json.dump(out, open(OUT, "w"), indent=1)
    for s in out:
        print(f"{s['song']:22} clips={len(s['clips']):4} sections={len(s['sections']):3} drums={ {k: len(v) for k, v in s['drums'].items()} }")

if __name__ == "__main__":
    main()
