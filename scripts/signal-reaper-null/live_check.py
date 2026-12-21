"""Check REAPER's recording of live keys over Signal's timeline (run.sh).

    python3 -I live_check.py RECORDED.wav

- The timeline's three transitions arrive exactly a beat apart (48000
  frames at 120 bpm, 48 kHz), whatever the recording's latency: the
  playback version, on its grid.
- The keys play: key 72's attack, and the one live transition, 72 to 74.
  `live.lua` sends them 0.25 s and 0.5 s into the take; its timer and the
  keyboard's queue move each by up to a few tens of milliseconds, so they're
  looked for in windows around their times, counted from the timeline (the
  first arrival is one beat after the take's QN 0).

Exits 1 otherwise. Before the keys were told apart from the item's notes,
REAPER's (unmarked) keys were dropped: three arrivals, no attack.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from null import read  # noqa: E402

RATE = 48000
_, x = read(sys.argv[1])
deepest = max((-v for v in x if v < 0), default=0.0)
arrivals = [i for i in range(1, len(x) - 1) if deepest > 0 and x[i] < -0.5 * deepest and x[i] <= x[i - 1] and x[i] <= x[i + 1]]
attacks = [i for i in range(1, len(x) - 1) if x[i] > 0.2 and x[i] >= x[i - 1] and x[i] >= x[i + 1]]
print(f'arrivals at {arrivals}, attacks at {attacks}')


def beat_apart(a):
    return any(abs(abs(b - a) - RATE) <= 1 for b in arrivals)


grid = [a for a in arrivals if beat_apart(a)]
ok = len(grid) == 3 and all(abs(grid[k + 1] - grid[k] - RATE) <= 1 for k in range(2))
print(('ok' if ok else 'NOT OK') + f': the timeline\'s arrivals a beat apart: {grid}')
if ok:
    zero = grid[0] - RATE
    key = [f for f in attacks if zero + 0.15 * RATE <= f <= zero + 0.45 * RATE]
    live = [a for a in arrivals if a not in grid]
    in_place = [a for a in live if zero + 0.45 * RATE <= a <= zero + 0.75 * RATE]
    print(('ok' if key else 'NOT OK') + f': key 72\'s attack {[(f - zero) / RATE for f in key]} s')
    print(('ok' if len(live) == 1 and in_place else 'NOT OK') + f': one live transition, 72 to 74: {[(a - zero) / RATE for a in live]} s')
    ok = bool(key) and len(live) == 1 and bool(in_place)
sys.exit(0 if ok else 1)
