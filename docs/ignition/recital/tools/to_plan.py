"""A song's coverage mapping (docs/ignition/recital/mapping/<song>.json) as an
Ignition plan (plans/ format): sections by bars, each a library look, energy,
focus and its triggers; only signature sections keep song effects pinned.
Usage: to_plan.py mapping.json preset out.plan.json"""
import json, sys
m = json.load(open(sys.argv[1])); preset = sys.argv[2]
LOOKS = __import__('os').path.join(__import__('os').path.dirname(__file__), '../../../../features/lighting/ignition/ignition-library/library/looks/')
def look_levels(look, e):
    """The look's role levels at energy e: between its steps, straight; below the first, faded."""
    st = look['steps']
    roles = {r for s in st for r in s['levels']}
    def at(s, r): return s['levels'].get(r, 0.0)
    if e <= st[0]['at']:
        k = e / st[0]['at'] if st[0]['at'] else 1
        return {r: at(st[0], r) * k for r in roles}
    for a, b in zip(st, st[1:]):
        if a['at'] <= e <= b['at']:
            t = (e - a['at']) / (b['at'] - a['at'])
            return {r: at(a, r) + (at(b, r) - at(a, r)) * t for r in roles}
    return {r: at(st[-1], r) for r in roles}
def fit_energy(look_id, shown, fallback):
    """The energy at which the look's mean level over the roles is the show's."""
    try: look = json.load(open(LOOKS + look_id + '.json'))
    except OSError: return fallback
    if look.get('kind') != 'look' or not shown: return fallback
    AS = {'towers': 'back', 'movers': 'beams'}
    played = {}
    for r, v in shown.items():
        k = AS.get(r, r); played[k] = max(played.get(k, 0), v)
    lit = set(look_levels(look, 1.0))
    common = [r for r in played if r in lit]
    if not common: return fallback
    want = sum(played[r] for r in common) / len(common)
    def mean(e):
        lv = look_levels(look, e)
        return sum(lv.get(r, 0) for r in common) / len(common)
    best = min((abs(mean(e / 100) - want), e / 100) for e in range(5, 101))
    return round(best[1], 2)
secs = m['sections']; bpb = 4
def beats(at):
    p = [float(x) for x in at.split('.')]
    bar, beat = p[0], (p[1] if len(p) > 1 else 1)
    if len(p) > 2: beat += p[2] / 100 if p[2] >= 1 else p[2]
    return (bar - 1) * bpb + (beat - 1)
def at_of(b):
    bar = int(b // bpb) + 1; beat = b - (bar - 1) * bpb + 1
    whole = int(beat); frac = round(beat - whole, 2)
    return f'{bar}.{whole}' + (f'.{int(frac*100):02d}'.rstrip('0') if frac else '')
out = []
for n, s in enumerate(secs):
    end = secs[n + 1]['bars'][0] - 1 if n + 1 < len(secs) else s['bars'][1]
    sec = {'bars': [s['bars'][0], max(end, s['bars'][0])], 'look': s['look']}
    # A stop's stretch (black-out with the stop's hits in it): the stage
    # settled low under the look before it (the generic Stop's settle), not black.
    if s['look'] == 'black-out' and s['triggers'] and n > 0 and secs[n - 1]['look'] != 'black-out':
        sec['look'] = out[-1]['look']; sec['energy'] = 0.25
        if out[-1].get('focus'): sec['focus'] = out[-1]['focus']
    if s.get('energy') is not None and 'energy' not in sec:
        sec['energy'] = fit_energy(s['look'], (s.get('show') or {}).get('levels', {}), round(s['energy'], 2))
    if s.get('focus'): sec['focus'] = s['focus']
    timed = []
    signature = s['class'] == 'song-specific'
    for t in s['triggers']:
        a = {'at': t['at'], 'action': t['action']}
        if t.get('length_beats') and t['action'] in ('fill', 'build', 'stop', 'stop-groove', 'ending'):
            a['length_beats'] = t['length_beats']
        if t.get('fx_tags'):
            a['fx'] = {'tags': t['fx_tags']}
        elif signature and t.get('fx') and t['fx'] != 'blackout':
            a['fx'] = {'name': t['fx']}
        timed.append(a)
        if t['action'] == 'stop' and t.get('release_hit') and t.get('length_beats'):
            timed.append({'at': at_of(beats(t['at']) + t['length_beats']), 'action': 'hit', 'strength': 'hard'})
    if timed: sec['timed'] = timed
    out.append(sec)
plan = {'song': m['song'], 'about': f"{m['song']} rebuilt from the factory library: looks, generic actions, energy and focus only (docs/ignition/recital-actions.md, Proof); signature sections keep their own effects", 'preset': preset, 'sections': out}
open(sys.argv[3], 'w').write(json.dumps(plan, indent=2, ensure_ascii=False) + '\n')
print(sys.argv[3], len(out), 'sections', sum(len(s.get('timed', [])) for s in out), 'timed')
