"""Compare two renders of the same stretch: A (the reference) and B.

    uv run --with numpy python3 -I docs/session/coco-mix/compare.py A.wav B.wav [--a-from S] [--b-from S] [--seconds S]

Both 32-bit float WAVs at one rate. `--a-from`/`--b-from` say where in each
file the stretch begins (REAPER's render of 30.5–958.71 s begins at 30.5 s of
the song, so `--a-at 30.5` for the windows' times; a whole-song render
from Session begins at 0, so `--b-from 30.5`). Prints the level of each,
B−A by octave band, the lag between them, the gain that fits B to A best,
and the residual (B−A against A) over the whole and per 10 s, worst first.
"""

import argparse
import struct

import numpy as np


def read(path):
    data = open(path, "rb").read()
    at, fmt, body = 12, None, None
    while at < len(data):
        tag, size = data[at:at + 4], struct.unpack("<I", data[at + 4:at + 8])[0]
        if tag == b"fmt ":
            fmt = struct.unpack("<HHIIHH", data[at + 8:at + 24])
        elif tag == b"data":
            body = data[at + 8:at + 8 + size]
        at += 8 + size + (size & 1)
    format_tag, channels, rate, _, _, bits = fmt
    assert format_tag in (3, 0xFFFE) and bits == 32, f"{path}: not 32-bit float"
    return np.frombuffer(body, dtype="<f4").reshape(-1, channels).astype(np.float64), rate


def db(x):
    return 20 * np.log10(max(x, 1e-12))


def rms(x):
    return float(np.sqrt(np.mean(x * x)))


def lag_of(a, b, rate, most=0.05):
    """Samples B is late on A, from the cross-correlation of their mono sums."""
    n = 1 << int(np.ceil(np.log2(len(a) * 2)))
    spectrum = np.fft.rfft(a, n) * np.conj(np.fft.rfft(b, n))
    correlation = np.fft.irfft(spectrum, n)
    reach = int(most * rate)
    candidates = np.concatenate([correlation[-reach:], correlation[:reach + 1]])
    # The peak at k: a[n + k] is b[n], so B is late by −k.
    return reach - int(np.argmax(candidates))


def bands(a, b, rate):
    fa, fb = np.abs(np.fft.rfft(a)) ** 2, np.abs(np.fft.rfft(b)) ** 2
    freq = np.fft.rfftfreq(len(a), 1 / rate)
    out = []
    for centre in [63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]:
        inside = (freq >= centre / np.sqrt(2)) & (freq < centre * np.sqrt(2))
        out.append((centre, 10 * np.log10(fb[inside].sum() / max(fa[inside].sum(), 1e-30))))
    return out


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("a")
    parser.add_argument("b")
    parser.add_argument("--a-from", type=float, default=0.0)
    parser.add_argument("--b-from", type=float, default=0.0)
    parser.add_argument("--seconds", type=float, default=None)
    parser.add_argument("--a-at", type=float, default=0.0, help="the song's time at A's first sample, for the windows' times")
    parser.add_argument("--reach", type=float, default=0.05, help="the most lag looked for, seconds (a render of a stretch is late by the graph's latency)")
    args = parser.parse_args()
    a, rate = read(args.a)
    b, rate_b = read(args.b)
    assert rate == rate_b, (rate, rate_b)
    a = a[int(args.a_from * rate):]
    b = b[int(args.b_from * rate):]
    frames = min(len(a), len(b))
    if args.seconds:
        frames = min(frames, int(args.seconds * rate))
    a, b = a[:frames], b[:frames]
    mono_a, mono_b = a.mean(axis=1), b.mean(axis=1)
    probe = slice(0, min(frames, 60 * rate))
    lag = lag_of(mono_a[probe], mono_b[probe], rate, args.reach)
    if lag > 0:
        b, a = b[lag:], a[: len(a) - lag]
    elif lag < 0:
        a, b = a[-lag:], b[: len(b) + lag]
    gain = float(np.sum(a * b) / max(np.sum(b * b), 1e-30))
    print(f"{frames / rate:.1f} s at {rate} Hz; B is {lag} samples late on A (lined up)")
    print(f"level A {db(rms(a)):.2f} dBFS, B {db(rms(b)):.2f} dBFS: B−A {db(rms(b)) - db(rms(a)):+.2f} dB; best gain for B {db(gain):+.2f} dB")
    print("bands B−A: " + "  ".join(f"{c} Hz {d:+.1f}" for c, d in bands(a.mean(axis=1), b.mean(axis=1), rate)))
    residual = db(rms(b - a)) - db(rms(a))
    fitted = db(rms(gain * b - a)) - db(rms(a))
    print(f"residual (B−A against A): {residual:.1f} dB; with the best gain {fitted:.1f} dB")
    window = 10 * rate
    rows = []
    for start in range(0, len(a) - window + 1, window):
        wa, wb = a[start:start + window], b[start:start + window]
        if rms(wa) > 1e-6:
            rows.append((db(rms(wb - wa)) - db(rms(wa)), start / rate, db(rms(wb)) - db(rms(wa))))
    rows.sort(reverse=True)
    print("worst 10 s (residual, at the song's time, level B−A):")
    for residual_db, at, level in rows[:8]:
        print(f"  {residual_db:6.1f} dB at {at + args.a_from + args.a_at:7.1f} s  level {level:+.2f} dB")


if __name__ == "__main__":
    main()
