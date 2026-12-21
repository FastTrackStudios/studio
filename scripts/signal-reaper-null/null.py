"""Null WAV renders against each other: each file's format, the lag that
lines their first sounds up, and how many samples match exactly.

    python3 -I null.py NAME=PATH NAME=PATH ... [--exact A=B ...]

With --exact, exits 1 unless each named pair nulls exactly at its lag.
"""
import struct, sys, math

def read(path):
    data = open(path, 'rb').read()
    assert data[:4] == b'RIFF' and data[8:12] == b'WAVE', path
    pos, fmt, frames = 12, None, None
    while pos < len(data):
        cid, size = data[pos:pos+4], struct.unpack('<I', data[pos+4:pos+8])[0]
        body = data[pos+8:pos+8+size]
        if cid == b'fmt ':
            tag, ch, rate, _, _, bits = struct.unpack('<HHIIHH', body[:16])
            if tag == 0xFFFE:
                tag = struct.unpack('<H', body[24:26])[0]
            fmt = (tag, ch, rate, bits)
        elif cid == b'data':
            tag, ch, rate, bits = fmt
            if tag == 3 and bits == 32:
                vals = struct.unpack(f'<{len(body)//4}f', body)
            elif tag == 1 and bits == 32:
                vals = [v / 2**31 for v in struct.unpack(f'<{len(body)//4}i', body)]
            elif tag == 1 and bits == 24:
                vals = [int.from_bytes(body[i:i+3], 'little', signed=True) / 2**23 for i in range(0, len(body), 3)]
            else:
                raise SystemExit(f'{path}: format {fmt}')
            left = list(vals[0::ch])
            return fmt, left
        pos += 8 + size + (size & 1)
    raise SystemExit(path + ': no data')

def offset(a, b):
    """The lag of b against a: their first sounds lined up (a render that
    differs elsewhere would only fit better misaligned)."""
    def onset(x):
        peak = max(abs(v) for v in x) or 1.0
        return next(i for i, v in enumerate(x) if abs(v) > peak * 1e-3)
    return onset(b) - onset(a)

def db(x):
    return -math.inf if x == 0 else 20 * math.log10(x)

def compare(name_a, a, name_b, b):
    lag = offset(a, b)
    lo, hi = max(0, -lag), min(len(a), len(b) - lag)
    pairs = [(a[i], b[i + lag]) for i in range(lo, hi)]
    diff = [x - y for x, y in pairs]
    exact = sum(1 for x, y in pairs if x == y)
    peak = max(abs(x) for x, _ in pairs) or 1.0
    worst = max(range(len(diff)), key=lambda k: abs(diff[k]))
    rms = math.sqrt(sum(d * d for d in diff) / len(diff))
    sig = math.sqrt(sum(x * x for x, _ in pairs) / len(pairs))
    first = next((k + lo for k, d in enumerate(diff) if d != 0.0), None)
    print(f'{name_a} vs {name_b}: lag {lag}, {len(pairs)} frames, {exact} exact ({100*exact/len(pairs):.3f}%), '
          f'first difference at frame {first}, max |diff| {abs(diff[worst]):.3e} ({db(abs(diff[worst])/peak):.1f} dB re peak), '
          f'residual {db(rms/sig) if sig else 0:.1f} dB re signal rms')
    return exact == len(pairs)

if __name__ == '__main__':
    args = sys.argv[1:]
    exact = [a.split('=', 1) for a in args[args.index('--exact') + 1:]] if '--exact' in args else []
    files = dict(arg.split('=', 1) for arg in (args[:args.index('--exact')] if '--exact' in args else args))
    loaded = {}
    for name, path in files.items():
        fmt, left = read(path)
        loaded[name] = left
        print(f'{name}: format tag {fmt[0]} {fmt[3]}-bit, {fmt[1]} ch, {fmt[2]} Hz, {len(left)} frames, peak {max(abs(v) for v in left):.4e}')
    names = list(loaded)
    results = {}
    for i, a in enumerate(names):
        for b in names[i+1:]:
            results[(a, b)] = results[(b, a)] = compare(a, loaded[a], b, loaded[b])
    failed = [f'{a}={b}' for a, b in exact if not results[(a, b)]]
    for pair in failed:
        print(f'NOT EXACT: {pair}')
    sys.exit(1 if failed else 0)
