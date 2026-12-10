"""Compare an original recital dump with a rebuilt one (2048 B/frame, 40 Hz).
Per second: total level (intensity curve), lit channels, and the share of lit
channels both light (overlap). Prints correlation of the intensity curves,
mean overlap while either is lit, and per-10 s rows.
Usage: compare.py original.bin rebuilt.bin [seconds] [offset_s]"""
import sys, math
F = 2048
a = open(sys.argv[1], 'rb').read(); b = open(sys.argv[2], 'rb').read()
secs = int(sys.argv[3]) if len(sys.argv) > 3 else min(len(a), len(b)) // F // 40
off = float(sys.argv[4]) if len(sys.argv) > 4 else 0.0
def sec(buf, s):
    tot = 0; lit = set(); n = 0
    for k in range(40):
        i = int((s + off) * 40) + k if buf is b else s * 40 + k
        fr = buf[i * F:(i + 1) * F]
        if len(fr) < F: break
        tot += sum(fr); n += 1
        lit |= {j for j, x in enumerate(fr) if x > 8}
    return (tot / max(n, 1), lit)
rows = [(sec(a, s), sec(b, s)) for s in range(secs)]
ia = [r[0][0] for r in rows]; ib = [r[1][0] for r in rows]
ma, mb = sum(ia) / len(ia), sum(ib) / len(ib)
cov = sum((x - ma) * (y - mb) for x, y in zip(ia, ib))
corr = cov / math.sqrt(sum((x - ma) ** 2 for x in ia) * sum((y - mb) ** 2 for y in ib) or 1)
ov = [len(x[1] & y[1]) / len(x[1] | y[1]) for x, y in rows if x[1] | y[1]]
dark_agree = sum(1 for x, y in rows if (x[0] > 3000) == (y[0] > 3000)) / len(rows)
print(f'intensity correlation {corr:.2f} · lit-channel overlap {sum(ov)/max(len(ov),1):.2f} · lit/dark agree {dark_agree:.0%} · level ratio {mb/ma if ma else 0:.2f}')
for s in range(0, secs, 10):
    (x, lx), (y, ly) = rows[s]
    print(f'{s:4d}s  orig {x:8.0f} ({len(lx):3d} ch)  rebuilt {y:8.0f} ({len(ly):3d} ch)')
